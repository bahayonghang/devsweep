//! A console Ctrl+C during the pre-dispatch MSI wait requests the core token.
use devsweep_core::{process::FlagCancelObserver, software::MsiWaitProgress};
use std::sync::{Arc, Mutex};

// SoftwareExecutor serializes removal. Windows invokes a console handler on
// a separate thread; this lock is held only while copying or clearing a token.
static ACTIVE: Mutex<Option<Arc<FlagCancelObserver>>> = Mutex::new(None);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(
        handler: Option<unsafe extern "system" fn(u32) -> i32>,
        add: i32,
    ) -> i32;
}

unsafe extern "system" fn cancel(control: u32) -> i32 {
    if matches!(control, 0 | 1)
        && let Ok(guard) = ACTIVE.lock()
        && let Some(flag) = guard.as_ref()
    {
        flag.request_cancel();
        return 1;
    }
    0
}

#[derive(Default)]
pub(super) struct WaitCancellation {
    pub(super) flag: Arc<FlagCancelObserver>,
    installed: bool,
}

impl WaitCancellation {
    pub(super) fn observe(&mut self, event: MsiWaitProgress) {
        if matches!(event, MsiWaitProgress::Waiting(_)) && !self.installed {
            self.install();
        } else if event == MsiWaitProgress::Finished {
            self.clear();
        }
    }
    pub(super) fn install(&mut self) {
        if self.installed {
            return;
        }
        *ACTIVE.lock().expect("console cancellation token") = Some(Arc::clone(&self.flag));
        // SAFETY: the handler is static and ACTIVE owns its token.
        self.installed = unsafe { SetConsoleCtrlHandler(Some(cancel), 1) != 0 };
        if !self.installed {
            ACTIVE.lock().expect("console cancellation token").take();
        }
    }
    fn clear(&mut self) {
        if self.installed {
            unsafe {
                SetConsoleCtrlHandler(Some(cancel), 0);
            }
            ACTIVE.lock().expect("console cancellation token").take();
            self.installed = false;
        }
    }
}

impl Drop for WaitCancellation {
    fn drop(&mut self) {
        self.clear();
    }
}
