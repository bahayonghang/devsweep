//! Shared read-only physical-file binding for Software host commands.

#[cfg(all(windows, test))]
use crate::filesystem::local_disk_root;
use crate::{
    digest_encoding::hex_digest,
    filesystem::{PathIdentity, PathReparseProbe, SystemPathReparseProbe, capture_path_identity},
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek},
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub(super) struct BoundFile {
    pub path: PathBuf,
    pub digest: String,
    _held: Vec<File>,
}

impl BoundFile {
    pub(super) fn open(path: &Path) -> Result<Self, ()> {
        Self::open_with_probe(path, &SystemPathReparseProbe)
    }

    fn open_with_probe(path: &Path, probe: &dyn PathReparseProbe) -> Result<Self, ()> {
        let (path, held) = crate::filesystem::hold_local_path(path, probe)?;
        Self::fingerprint(path, held)
    }

    #[cfg(windows)]
    pub(super) fn read_bounded(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
        let (_path, held) =
            crate::filesystem::hold_local_path(path, &SystemPathReparseProbe).ok()?;
        let file = held.last()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > max_bytes {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(max_bytes + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 == metadata.len()).then_some(bytes)
    }

    fn fingerprint(path: PathBuf, mut held: Vec<File>) -> Result<Self, ()> {
        #[cfg(windows)]
        let mut file = held.last().ok_or(())?.try_clone().map_err(|_| ())?;
        #[cfg(not(windows))]
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .open(&path)
            .map_err(|_| ())?;
        let metadata = file.metadata().map_err(|_| ())?;
        if !metadata.is_file() || metadata.len() > 512 * 1024 * 1024 {
            return Err(());
        }
        let identity: PathIdentity = capture_path_identity(&path).map_err(|_| ())?;
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{
                BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
            };
            let mut opened = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
            // SAFETY: the retained read-only handle is live and opened is writable.
            if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, opened.as_mut_ptr()) }
                == 0
            {
                return Err(());
            }
            let opened = unsafe { opened.assume_init() };
            let index = (u64::from(opened.nFileIndexHigh) << 32) | u64::from(opened.nFileIndexLow);
            if identity.value != format!("{:x}:{index:x}", opened.dwVolumeSerialNumber) {
                return Err(());
            }
        }
        let mut hash = Sha256::new();
        let mut bytes = [0; 64 * 1024];
        file.rewind().map_err(|_| ())?;
        loop {
            let count = file.read(&mut bytes).map_err(|_| ())?;
            if count == 0 {
                break;
            }
            hash.update(&bytes[..count]);
        }
        let digest = digest(&(
            "devsweep.software.file.v1",
            &path,
            identity,
            hex_digest(hash.finalize()),
        ))?;
        held.push(file);
        Ok(Self {
            path,
            digest,
            _held: held,
        })
    }
}

#[cfg(test)]
#[test]
fn reparse_introduced_before_names_are_retained_is_refused() {
    use crate::filesystem::ReparseProbeResult;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ChangedPath {
        path: PathBuf,
        probes: AtomicUsize,
    }
    impl PathReparseProbe for ChangedPath {
        fn probe(&self, path: &Path) -> ReparseProbeResult {
            if path == self.path && self.probes.fetch_add(1, Ordering::SeqCst) > 0 {
                ReparseProbeResult::ReparsePoint { tag: 0xA000_0003 }
            } else {
                ReparseProbeResult::NotReparsePoint
            }
        }
    }
    let directory = crate::test_support::tempdir().unwrap();
    let path = directory.path().join("tool.exe");
    std::fs::write(&path, b"isolated tool").unwrap();
    for changed in [&path, directory.path()] {
        let probe = ChangedPath {
            path: changed.to_path_buf(),
            probes: AtomicUsize::new(0),
        };
        assert!(BoundFile::open_with_probe(&path, &probe).is_err());
    }
    assert!(BoundFile::open(&path).is_ok());
}

#[cfg(all(test, windows))]
#[test]
fn bounded_reads_use_the_verified_leaf_and_its_physical_length() {
    let dir = crate::test_support::tempdir().unwrap();
    let manifest = dir.path().join("AppxManifest.xml");
    let bytes = b"<Package/>";
    std::fs::write(&manifest, bytes).unwrap();
    assert_eq!(
        BoundFile::read_bounded(&manifest, bytes.len() as u64).as_deref(),
        Some(bytes.as_slice())
    );
    assert!(BoundFile::read_bounded(&manifest, bytes.len() as u64 - 1).is_none());
}

#[cfg(all(test, windows))]
#[test]
fn disk_root_policy_rejects_unc_devices_and_relative_names_without_probing_them() {
    for value in [
        r"\\server\share\tool.exe",
        r"\\?\UNC\server\share\tool.exe",
        r"\\.\NUL",
        "tool.exe",
    ] {
        assert!(local_disk_root(Path::new(value)).is_none());
    }
    assert_eq!(
        local_disk_root(Path::new(r"C:\Apps\tool.exe")),
        Some([67, 58, 92, 0])
    );
    assert_eq!(
        local_disk_root(Path::new(r"\\?\C:\Apps\tool.exe")),
        Some([67, 58, 92, 0])
    );
}

pub(super) fn digest(value: &impl serde::Serialize) -> Result<String, ()> {
    let bytes = serde_json::to_vec(value).map_err(|_| ())?;
    Ok(format!("sha256:{}", hex_digest(Sha256::digest(bytes))))
}
