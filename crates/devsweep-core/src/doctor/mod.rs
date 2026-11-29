//! Observations only. No provider process, Restart Manager session, store lock or write probe.
use std::{
    io,
    path::{Path, PathBuf},
};

use crate::{
    execution::UserProtectionList,
    filesystem::{PathSafety, SystemPathReparseProbe, inspect_entry_no_follow},
    history::history_store_paths,
    presentation_settings::PresentationLanguageTag,
    scan_preferences,
};
use serde::Serialize;

mod local;
use local::LocalFiles;
mod presentation;
mod tools;
#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Available,
    Failed,
    Unsupported,
}

#[derive(Debug, Clone, Serialize)]
pub struct DoctorCheck {
    pub id: String,
    pub status: CheckStatus,
    pub reason: &'static str,
    pub next_step: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// None when metadata could not establish existence either way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
}

impl DoctorCheck {
    fn new(id: &str, status: CheckStatus, reason: &'static str, next_step: &'static str) -> Self {
        Self {
            id: id.to_owned(),
            status,
            reason,
            next_step,
            value: None,
            exists: None,
        }
    }
    fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

/// Observe the active frontend language and fixed local stores. Missing paths never get created.
pub fn diagnose(language: PresentationLanguageTag) -> DoctorReport {
    use CheckStatus::*;
    let files = LocalFiles::new();
    let mut checks = vec![
        DoctorCheck::new("build.version", Available, "version_observed", "none")
            .value(env!("CARGO_PKG_VERSION")),
        match option_env!("DEVSWEEP_BUILD_COMMIT") {
            Some(commit) => {
                DoctorCheck::new("build.commit", Available, "commit_observed", "none").value(commit)
            }
            None => DoctorCheck::new(
                "build.commit",
                Unsupported,
                "commit_unknown",
                "check_build_source",
            ),
        },
        DoctorCheck::new("language", Available, "language_resolved", "none")
            .value(language.as_str()),
    ];
    let paths = history_store_paths().ok();
    for (id, path, directory) in [
        (
            "audit.directory",
            paths
                .as_ref()
                .and_then(|p| p.clean.parent().map(Path::to_owned)),
            true,
        ),
        (
            "audit.clean",
            paths.as_ref().map(|p| p.clean.clone()),
            false,
        ),
        (
            "audit.software",
            paths.as_ref().map(|p| p.software.clone()),
            false,
        ),
        (
            "audit.software_support",
            paths
                .as_ref()
                .map(|p| p.software.with_file_name("software-support.jsonl")),
            false,
        ),
        (
            "audit.optimize",
            paths.as_ref().map(|p| p.optimize.clone()),
            false,
        ),
        (
            "audit.status",
            paths.as_ref().map(|p| p.status.clone()),
            false,
        ),
    ] {
        checks.push(store_check(&files, id, path, directory, |path| {
            audit_permission(path, directory)
        }));
    }
    checks.push(store_check(
        &files,
        "settings.protections",
        UserProtectionList::config_path().ok(),
        false,
        |path| read_settings(path, UserProtectionList::validate_document),
    ));
    checks.push(store_check(
        &files,
        "settings.scan_roots",
        scan_preferences::scan_roots_path().ok(),
        false,
        |path| {
            read_settings(path, |p, bytes| {
                scan_preferences::decode_document(p, bytes).is_ok()
            })
        },
    ));
    checks.extend(tools::check_tools(&files));
    #[cfg(windows)]
    checks.push(if windows::restart_manager_available() {
        DoctorCheck::new("restart_manager", Available, "api_present", "none")
    } else {
        DoctorCheck::new("restart_manager", Failed, "api_missing", "check_windows")
    });
    #[cfg(not(windows))]
    checks.push(DoctorCheck::new(
        "restart_manager",
        Unsupported,
        "platform_unsupported",
        "use_windows",
    ));
    DoctorReport { checks }
}

fn read_settings(
    path: &Path,
    valid: impl FnOnce(&Path, &[u8]) -> bool,
) -> Result<(&'static str, &'static str), &'static str> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(1024 * 1024 + 1).read_to_end(&mut bytes))
        .map_err(|e| io_reason(&e))?;
    if bytes.len() > 1024 * 1024 {
        return Err("store_too_large");
    }
    if valid(path, &bytes) {
        Ok(("store_readable", "none"))
    } else {
        Err("store_invalid")
    }
}

fn store_check(
    files: &LocalFiles,
    id: &str,
    path: Option<PathBuf>,
    directory: bool,
    read: impl FnOnce(&Path) -> Result<(&'static str, &'static str), &'static str>,
) -> DoctorCheck {
    use CheckStatus::*;
    let Some(path) = path else {
        return DoctorCheck::new(id, Unsupported, "path_unavailable", "check_location");
    };
    let observed = match local_entry(files, &path) {
        Ok(entry) if entry.is_dir == directory && (directory || entry.is_file) => {
            if !directory && id.starts_with("settings.") && entry.len > 1024 * 1024 {
                Err("store_too_large")
            } else {
                read(&path)
            }
        }
        Ok(_) => Err("wrong_path_type"),
        Err(reason) => {
            let mut check = match reason {
                "path_missing" => DoctorCheck::new(id, Failed, reason, "check_first_run"),
                "permission_denied" => DoctorCheck::new(id, Failed, reason, "review_permissions"),
                _ => DoctorCheck::new(id, Unsupported, reason, "check_location"),
            };
            if reason == "path_missing" {
                check.exists = Some(false)
            }
            return check;
        }
    };
    let mut check = match observed {
        Ok((reason, next)) => DoctorCheck::new(id, Available, reason, next),
        Err("permission_unknown") => {
            DoctorCheck::new(id, Unsupported, "permission_unknown", "review_permissions")
        }
        Err("permission_denied") => {
            DoctorCheck::new(id, Failed, "permission_denied", "review_permissions")
        }
        Err(reason) => DoctorCheck::new(id, Failed, reason, "review_store"),
    };
    check.exists = Some(true);
    check
}

/// Inspect ancestors from the root, before touching any name below a link.
fn local_entry(
    files: &LocalFiles,
    path: &Path,
) -> Result<crate::filesystem::InspectedEntry, &'static str> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("path_unavailable");
    }
    if !files.allows(path) {
        return Err("path_unavailable");
    }
    for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let entry = inspect_entry_no_follow(ancestor, &SystemPathReparseProbe)
            .map_err(|error| io_reason(&error))?;
        if ancestor == path && entry.safety == PathSafety::Safe {
            return Ok(entry);
        }
        if entry.safety != PathSafety::Safe || !entry.is_dir {
            return Err("path_unavailable");
        }
    }
    Err("path_unavailable")
}

fn io_reason(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "permission_denied",
        io::ErrorKind::NotFound => "path_missing",
        _ => "permission_unknown",
    }
}

fn audit_permission(
    path: &Path,
    directory: bool,
) -> Result<(&'static str, &'static str), &'static str> {
    #[cfg(windows)]
    let allowed = windows::audit_permission(path, directory);
    #[cfg(unix)]
    let allowed = {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| "permission_unknown")?;
        let rights = libc::W_OK | if directory { libc::X_OK } else { 0 };
        // SAFETY: access only queries permissions using this process's real identity.
        match unsafe { libc::access(path.as_ptr(), rights) } {
            0 => Some(true),
            _ if io::Error::last_os_error().kind() == io::ErrorKind::PermissionDenied => {
                Some(false)
            }
            _ => None,
        }
    };
    #[cfg(not(any(windows, unix)))]
    let allowed: Option<bool> = None;
    match allowed {
        Some(true) => Ok(("permission_allowed", "append_unverified")),
        Some(false) => Err("permission_denied"),
        None => Err("permission_unknown"),
    }
}
