//! The review edits one path, never a stale copy of the entire protection file.
use super::*;
use devsweep_core::execution::{
    ProtectionError, UserProtectionList, canonical_protection_identity,
};

#[derive(Clone)]
pub struct Change {
    path: String,
    add: bool,
}

impl Change {
    pub(super) fn write(self) -> Result<Vec<String>, ProtectionError> {
        let mut store = UserProtectionList::load()?;
        let path = Path::new(&self.path);
        if self.add {
            store.add(path)?;
        } else {
            store.remove(path)?;
        }
        Ok(store
            .list()
            .iter()
            .map(|p| p.display().to_string())
            .collect())
    }
}

#[derive(Default)]
pub(super) struct Protection {
    pub(super) generation: Option<u64>,
    change: Option<Change>,
    error: Option<&'static str>,
}

impl Session {
    pub(crate) fn protection_pending(&self) -> bool {
        self.protection.generation.is_some()
    }

    pub fn protection_session_only(&self) -> bool {
        self.protection.error.is_some()
    }

    pub(crate) fn protection_message(&self) -> Option<String> {
        use crate::copy::pick;
        let edit = self.protection.change.as_ref()?;
        let locale = self.locale();
        let action = if edit.add {
            crate::copy::clean_protect_action(locale)
        } else {
            crate::copy::clean_unprotect_action(locale)
        };
        let state = match self.protection.error {
            None => pick(locale, "Saving protection…", "正在保存保护…"),
            Some("unknown_after_dispatch" | "protection_audit_unknown") => pick(
                locale,
                "Result unknown. Check the store and audit before reopening.",
                "结果未知，请核对保护列表和审计后重新打开。",
            ),
            Some(_) if edit.add => crate::copy::clean_protection_session_only(locale),
            Some(_) => pick(
                locale,
                "Could not remove protection. The path remains protected.",
                "未能解除保护，路径仍受保护。",
            ),
        };
        Some(format!(
            "{state} {} · {action}: {}",
            self.protection.error.unwrap_or_default(),
            edit.path
        ))
    }

    pub(crate) fn can_retry_protection(&self) -> bool {
        matches!(self.protection.error, Some(code) if !matches!(code, "protection_audit_unknown" | "unknown_after_dispatch"))
            && self.shell.operation_id().is_none()
            && self.files.is_some()
            && !self.protection_blocked
    }

    pub(crate) fn retry_protection(&mut self) -> bool {
        if !self.can_retry_protection() {
            return false;
        }
        self.start_protection();
        true
    }

    pub(crate) fn clean_can_edit_row_protection(&self, id: &str) -> bool {
        self.clean_can_edit_protection()
            && !self.isolated_clean_scene()
            && self.shell.surface() == Surface::Mode
            && self.shell.mode() == Mode::Clean
            && self.clean.phase() == CleanPhase::Found
            && self.clean.row(id).is_some_and(|row| row.path.is_some())
            && self.clean.inherited_protection(id).is_none()
    }

    pub fn clean_toggle_row_protection(&mut self, id: &str) -> bool {
        if !self.clean_can_edit_row_protection(id) {
            return false;
        }
        let Some(path) = self.clean.row(id).and_then(|row| row.path.clone()) else {
            return false;
        };
        let add = !self.clean.is_protected(id);
        if !add {
            // A covered child cannot unprotect its parent.
            let identity = canonical_protection_identity(Path::new(&path));
            if !self
                .shell
                .protections()
                .iter()
                .any(|entry| canonical_protection_identity(Path::new(entry)) == identity)
            {
                return false;
            }
        }
        self.protection.change = Some(Change { path, add });
        self.start_protection();
        add
    }

    fn start_protection(&mut self) {
        let change = self
            .protection
            .change
            .as_ref()
            .expect("explicit change")
            .clone();
        // Restrict immediately. Never relax eligibility until a durable receipt.
        let mut paths = self.shell.protections().to_vec();
        if change.add && !paths.contains(&change.path) {
            paths.push(change.path.clone());
        }
        self.apply_protections(paths);
        if self.protection_blocked
            || self.files.is_none()
            || self.files != PreferenceFiles::from_env().ok()
        {
            self.protection.error = Some("protection_store_unavailable");
            return;
        }
        self.protection.error = None;
        let generation = self.next_generation();
        self.protection.generation = Some(generation);
        self.jobs
            .push(BackgroundJob::Protect { generation, change });
    }

    pub(super) fn finish_protection(
        &mut self,
        generation: u64,
        result: Result<Vec<String>, &'static str>,
    ) -> bool {
        if self.protection.generation != Some(generation) {
            return false;
        }
        self.protection.generation = None;
        match result {
            Ok(paths) => {
                self.protection = Protection::default();
                self.apply_protections(paths);
                if self.shell.surface() == Surface::History {
                    self.refresh_history_from_store();
                }
            }
            Err(error) => self.protection.error = Some(error),
        }
        true
    }

    fn apply_protections(&mut self, paths: Vec<String>) {
        self.shell.replace_protections(paths.clone());
        self.clean.set_protected_paths(paths);
        self.refresh_clean_row_ids();
    }
}
