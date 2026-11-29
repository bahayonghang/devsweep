use std::ptr;
use windows_sys::Win32::Security::{Cryptography::*, WinTrust::*};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};

pub(crate) fn version_field(path: &[u16], field: &str) -> Option<String> {
    // SAFETY: the Windows version API owns offsets into this bounded buffer;
    // translations are pairs of WORDs, and value lengths are in WCHARs.
    unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut());
        if size == 0 || size > 1024 * 1024 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let query = |key: &str| {
            let key: Vec<_> = key.encode_utf16().chain([0]).collect();
            let mut value = ptr::null_mut();
            let mut len = 0;
            (VerQueryValueW(data.as_ptr().cast(), key.as_ptr(), &mut value, &mut len) != 0
                && !value.is_null())
            .then_some((value, len as usize))
        };
        let (translations, len) = query(r"\VarFileInfo\Translation")?;
        if len < 4 {
            return None;
        }
        let lang = ptr::read_unaligned(translations.cast::<u16>());
        let page = ptr::read_unaligned(translations.cast::<u16>().add(1));
        let (value, len) = query(&format!(r"\StringFileInfo\{lang:04x}{page:04x}\{field}"))?;
        if !(2..128).contains(&len) {
            return None;
        }
        let chars = std::slice::from_raw_parts(value.cast::<u16>(), len);
        String::from_utf16(chars.strip_suffix(&[0])?).ok()
    }
}

pub(crate) fn signed_by(path: &[u16], organization: &str) -> bool {
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        ..Default::default()
    };
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL
            | WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT
            | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: file path and both structures remain live through verify and close.
    let status = unsafe { WinVerifyTrustEx(ptr::null_mut(), &mut policy, &mut trust) };
    let valid = status == 0 && signer_matches(trust.hWVTStateData, organization);
    trust.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe { WinVerifyTrustEx(ptr::null_mut(), &mut policy, &mut trust) };
    valid
}

fn signer_matches(state: windows_sys::Win32::Foundation::HANDLE, organization: &str) -> bool {
    // SAFETY: the Authenticode state is retained by our caller until return;
    // select the verified primary signer, never the timestamp countersigner.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return false;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        if signer.is_null() {
            return false;
        }
        let Some(cert) = WTHelperGetProvCertFromChain(signer, 0).as_ref() else {
            return false;
        };
        if cert.pCert.is_null() {
            return false;
        }
        let mut name = [0u16; 128];
        let n = CertGetNameStringW(
            cert.pCert,
            CERT_NAME_ATTR_TYPE,
            0,
            szOID_ORGANIZATION_NAME.cast(),
            name.as_mut_ptr(),
            name.len() as u32,
        );
        (2..name.len() as u32).contains(&n)
            && String::from_utf16_lossy(&name[..n as usize - 1]) == organization
    }
}
