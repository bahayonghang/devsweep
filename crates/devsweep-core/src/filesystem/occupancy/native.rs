use super::{FileOccupancy, FileOwner, UnknownReason};
use std::{os::windows::ffi::OsStrExt, path::Path, ptr};
use windows_sys::Win32::{
    Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS},
    System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
        RmStartSession,
    },
};

const OWNER_CAP: u32 = 32;

struct Session(u32);
impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: this session belongs to this process. Ending it only releases query resources.
        unsafe {
            RmEndSession(self.0);
        }
    }
}

pub(super) fn owners(
    path: &Path,
    identity: &crate::filesystem::PathIdentity,
) -> Result<FileOccupancy, UnknownReason> {
    let mut session = 0;
    let mut key = [0_u16; (CCH_RM_SESSION_KEY as usize) + 1];
    // SAFETY: session and key are valid outputs of the required sizes.
    if unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) } != ERROR_SUCCESS {
        return Err(UnknownReason::QueryFailed);
    }
    let session = Session(session);
    let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(UnknownReason::QueryFailed);
    }
    wide.push(0);
    let name = wide.as_ptr();
    // SAFETY: one NUL-terminated filename lives through the call. No other resources are registered.
    if unsafe { RmRegisterResources(session.0, 1, &name, 0, ptr::null(), 0, ptr::null()) }
        != ERROR_SUCCESS
    {
        return Err(UnknownReason::QueryFailed);
    }
    let owners = collect_owners(|rows| {
        let mut needed = 0;
        let mut count = rows.len() as u32;
        let mut reasons = 0;
        let buffer = if rows.is_empty() {
            ptr::null_mut()
        } else {
            rows.as_mut_ptr()
        };
        // SAFETY: buffer is writable for count rows or null for the initial sizing call.
        let status = unsafe { RmGetList(session.0, &mut needed, &mut count, buffer, &mut reasons) };
        ListResult {
            status,
            needed,
            count,
            reasons,
        }
    })?;
    match verify_owner_ids(path, identity, &owners) {
        Ok(()) if owners.is_empty() => Ok(FileOccupancy::Idle),
        Ok(()) => Ok(FileOccupancy::Occupied(owners)),
        Err(UnknownReason::IdentityChanged) => Err(UnknownReason::IdentityChanged),
        Err(reason) => Ok(FileOccupancy::Unknown {
            reason,
            observed_owners: owners,
        }),
    }
}

#[derive(Clone, Copy)]
struct ListResult {
    status: u32,
    needed: u32,
    count: u32,
    reasons: u32,
}

fn collect_owners(
    mut get_list: impl FnMut(&mut [RM_PROCESS_INFO]) -> ListResult,
) -> Result<Vec<FileOwner>, UnknownReason> {
    let size = get_list(&mut []);
    match size.status {
        ERROR_SUCCESS if size.needed == 0 && size.count == 0 && size.reasons == 0 => {
            return Ok(vec![]);
        }
        ERROR_MORE_DATA | ERROR_SUCCESS => {}
        _ => return Err(UnknownReason::QueryFailed),
    }
    if size.needed == 0 || size.needed > OWNER_CAP {
        return Err(UnknownReason::IncompleteList);
    }
    let mut infos = vec![RM_PROCESS_INFO::default(); size.needed as usize];
    let list = get_list(&mut infos);
    match list.status {
        ERROR_MORE_DATA => return Err(UnknownReason::IncompleteList),
        ERROR_SUCCESS => {}
        _ => return Err(UnknownReason::FinalListFailed),
    }
    if list.count as usize > infos.len()
        || list.needed > list.count
        || (list.count == 0 && list.reasons != 0)
    {
        return Err(UnknownReason::IncompleteList);
    }
    infos.iter().take(list.count as usize).map(owner).collect()
}

fn owner(info: &RM_PROCESS_INFO) -> Result<FileOwner, UnknownReason> {
    let time = info.Process.ProcessStartTime;
    let creation_time_filetime =
        u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    let end = info
        .strAppName
        .iter()
        .position(|&unit| unit == 0)
        .ok_or(UnknownReason::IncompleteList)?;
    if info.Process.dwProcessId == 0 || creation_time_filetime == 0 || end == 0 {
        return Err(UnknownReason::IncompleteList);
    }
    Ok(FileOwner {
        pid: info.Process.dwProcessId,
        creation_time_filetime,
        name: String::from_utf16_lossy(&info.strAppName[..end]),
    })
}

// Restart Manager can omit a data mapping after its file and section handles
// close. This attributes-only query also sees processes retaining just a view.
// Microsoft reserves this information class. A filesystem or Windows version
// that cannot supply it cannot establish idle.
fn verify_owner_ids(
    path: &Path,
    identity: &crate::filesystem::PathIdentity,
    owners: &[FileOwner],
) -> Result<(), UnknownReason> {
    use std::{
        fs::OpenOptions,
        mem::size_of_val,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::{
        Wdk::Storage::FileSystem::{FileProcessIdsUsingFileInformation, NtQueryInformationFile},
        Win32::{
            Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES},
            System::IO::IO_STATUS_BLOCK,
        },
    };

    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| UnknownReason::OwnerIdentityUnverified)?;
    let opened = crate::filesystem::identity::windows_handle_identity(&file)
        .map_err(|_| UnknownReason::OwnerIdentityUnverified)?;
    if &opened != identity {
        return Err(UnknownReason::IdentityChanged);
    }

    // The native structure has a u32 count followed by an aligned, variable
    // length array of ULONG_PTRs. Reserve one header word plus OWNER_CAP PIDs.
    let mut buffer = [0usize; 1 + OWNER_CAP as usize];
    let mut io = IO_STATUS_BLOCK::default();
    // SAFETY: the synchronous handle is live. Both output buffers have the
    // native alignment and remain valid for the given byte length.
    let status = unsafe {
        NtQueryInformationFile(
            file.as_raw_handle(),
            &mut io,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            FileProcessIdsUsingFileInformation,
        )
    };
    verify_pid_list(status, io.Information, &buffer, owners)
}

fn verify_pid_list(
    status: i32,
    written: usize,
    buffer: &[usize; 1 + OWNER_CAP as usize],
    owners: &[FileOwner],
) -> Result<(), UnknownReason> {
    use windows_sys::{
        Wdk::System::SystemServices::FILE_PROCESS_IDS_USING_FILE_INFORMATION,
        Win32::Foundation::{STATUS_BUFFER_OVERFLOW, STATUS_BUFFER_TOO_SMALL, STATUS_SUCCESS},
    };
    match status {
        STATUS_SUCCESS => {}
        STATUS_BUFFER_OVERFLOW | STATUS_BUFFER_TOO_SMALL => {
            return Err(UnknownReason::IncompletePidList);
        }
        _ => return Err(UnknownReason::OwnerIdentityUnverified),
    }
    const HEADER: usize =
        std::mem::offset_of!(FILE_PROCESS_IDS_USING_FILE_INFORMATION, ProcessIdList);
    const {
        assert!(HEADER == size_of::<usize>());
    }
    let count = buffer[0] as u32 as usize;
    if count > OWNER_CAP as usize || written != HEADER + count * size_of::<usize>() {
        return Err(UnknownReason::IncompletePidList);
    }
    let ids = &buffer[1..1 + count];
    if ids
        .iter()
        .any(|&pid| !owners.iter().any(|owner| owner.pid as usize == pid))
        || owners
            .iter()
            .any(|owner| !ids.contains(&(owner.pid as usize)))
    {
        return Err(UnknownReason::OwnerIdentityUnverified);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;

    #[test]
    fn failed_incomplete_and_over_budget_owner_lists_never_prove_idle() {
        let size = ListResult {
            status: ERROR_MORE_DATA,
            needed: 1,
            count: 0,
            reasons: 0,
        };
        let complete = ListResult {
            status: ERROR_SUCCESS,
            needed: 0,
            count: 0,
            reasons: 0,
        };
        for (first, second, expected) in [
            (
                size,
                ListResult {
                    status: ERROR_ACCESS_DENIED,
                    ..complete
                },
                UnknownReason::FinalListFailed,
            ),
            (
                size,
                ListResult {
                    status: ERROR_MORE_DATA,
                    needed: 2,
                    ..complete
                },
                UnknownReason::IncompleteList,
            ),
            (
                size,
                ListResult {
                    needed: 1,
                    ..complete
                },
                UnknownReason::IncompleteList,
            ),
            (
                size,
                ListResult {
                    count: 1,
                    needed: 1,
                    ..complete
                },
                UnknownReason::IncompleteList,
            ), // invalid process row
            (
                size,
                ListResult {
                    reasons: 1,
                    ..complete
                },
                UnknownReason::IncompleteList,
            ),
            (
                ListResult {
                    needed: OWNER_CAP + 1,
                    ..size
                },
                complete,
                UnknownReason::IncompleteList,
            ),
        ] {
            assert_eq!(
                collect_owners(|buffer| if buffer.is_empty() { first } else { second }),
                Err(expected)
            );
        }
    }

    #[test]
    fn pid_verification_requires_a_complete_supported_response() {
        use windows_sys::Win32::Foundation::{STATUS_INVALID_INFO_CLASS, STATUS_SUCCESS};
        let mut buffer = [0; 1 + OWNER_CAP as usize];
        let header = size_of::<usize>();
        assert_eq!(
            verify_pid_list(STATUS_INVALID_INFO_CLASS, 0, &buffer, &[]),
            Err(UnknownReason::OwnerIdentityUnverified)
        );
        assert_eq!(
            verify_pid_list(STATUS_SUCCESS, header - 1, &buffer, &[]),
            Err(UnknownReason::IncompletePidList)
        );
        buffer[0] = 1;
        assert_eq!(
            verify_pid_list(STATUS_SUCCESS, header, &buffer, &[]),
            Err(UnknownReason::IncompletePidList)
        );
        buffer[0] = OWNER_CAP as usize + 1;
        assert_eq!(
            verify_pid_list(STATUS_SUCCESS, size_of_val(&buffer), &buffer, &[]),
            Err(UnknownReason::IncompletePidList)
        );
    }

    #[test]
    fn replacing_file_during_query_invalidates_the_result() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("current");
        std::fs::write(&file, b"a").unwrap();
        let result = super::super::query_bound_path(&file, |path, _| {
            std::fs::rename(path, temp.path().join("old")).unwrap();
            std::fs::write(path, b"b").unwrap();
            Ok(FileOccupancy::Idle)
        });
        assert_eq!(result, Err(UnknownReason::IdentityChanged));
    }
}
