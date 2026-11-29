//! Before dispatch, only the absence of the Installer mutex proves idle.
use super::{FlagCancelObserver, SoftwareExecutionError};
use crate::process::CancelObserver;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(600);
const INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MsiWaitProgress {
    Waiting(Duration),
    Finished,
}

pub(super) trait InstallerWait: Send + Sync {
    fn now(&self) -> Instant;
    fn sleep(&self, duration: Duration);
    fn busy(&self) -> Result<bool, ()>;
}

pub(super) struct NativeInstaller;
impl InstallerWait for NativeInstaller {
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
    #[cfg(windows)]
    fn busy(&self) -> Result<bool, ()> {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, GetLastError},
            System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE},
        };
        // SAFETY: the static UTF-16 name is terminated. We neither create nor
        // acquire the mutex, and close each successful observation immediately.
        unsafe {
            let handle = OpenMutexW(
                SYNCHRONIZATION_SYNCHRONIZE,
                0,
                windows_sys::w!("Global\\_MSIExecute"),
            );
            if handle.is_null() {
                return if GetLastError() == ERROR_FILE_NOT_FOUND {
                    Ok(false)
                } else {
                    Err(())
                };
            }
            CloseHandle(handle);
        }
        Ok(true)
    }
    #[cfg(not(windows))]
    fn busy(&self) -> Result<bool, ()> {
        Err(())
    }
}

/// Returns whether the reviewed authority must be refreshed after waiting.
/// The caller handles a requested cancellation through the usual pre-start path.
pub(super) fn wait(
    installer: &dyn InstallerWait,
    cancel: Option<&FlagCancelObserver>,
    progress: &mut impl FnMut(MsiWaitProgress),
) -> Result<bool, SoftwareExecutionError> {
    let start = installer.now();
    let deadline = start + LIMIT;
    let mut waited = false;
    let result = loop {
        if cancel.is_some_and(CancelObserver::is_cancel_requested) {
            break Ok(false);
        }
        if installer.now() >= deadline {
            break Err(SoftwareExecutionError::MsiWaitTimedOut);
        }
        let busy = installer.busy();
        let observed = installer.now();
        if observed >= deadline {
            break Err(SoftwareExecutionError::MsiWaitTimedOut);
        }
        match busy {
            Ok(false) => break Ok(waited),
            Err(()) => break Err(SoftwareExecutionError::MsiWaitUnavailable),
            Ok(true) => {
                waited = true;
                progress(MsiWaitProgress::Waiting(observed.duration_since(start)));
                if !cancel.is_some_and(CancelObserver::is_cancel_requested) {
                    installer
                        .sleep(INTERVAL.min(deadline.saturating_duration_since(installer.now())));
                }
            }
        }
    };
    if waited {
        progress(MsiWaitProgress::Finished);
    }
    result
}
