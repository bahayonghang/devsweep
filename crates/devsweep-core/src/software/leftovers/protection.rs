//! Closed content rules shared by discovery, plan binding and the last check before a move.
use std::{fs, path::Path};

use crate::filesystem::{PathSafety, SystemPathReparseProbe, inspect_entry_no_follow};
use crate::software::SoftwareSupportErrorCode;
use serde::{Deserialize, Serialize};

pub(super) const ENTRY_BUDGET: usize = 4096;
const SAVE_DIRECTORIES: &[&str] = &["savegames", "saves", "saved games"];
const DISK_EXTENSIONS: &[&str] = &["vhd", "vhdx", "vmdk", "vdi"];

/// Stable reason for keeping a directory out of leftover removal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftoverRefusalReason {
    SavedGames,
    VirtualDisk,
    WslVirtualDisk,
    SteamLibrary,
    SteamRegistrationUnavailable,
    EnumerationUnavailable,
    EntryBudgetExhausted,
    Protected,
    UnsafePath,
    NotPresent,
}

impl LeftoverRefusalReason {
    /// Locale-independent spelling used by the review surfaces.
    pub fn code(self) -> &'static str {
        match self {
            Self::SavedGames => "saved_games",
            Self::VirtualDisk => "virtual_disk",
            Self::WslVirtualDisk => "wsl_virtual_disk",
            Self::SteamLibrary => "steam_library",
            Self::SteamRegistrationUnavailable => "steam_registration_unavailable",
            Self::EnumerationUnavailable => "enumeration_unavailable",
            Self::EntryBudgetExhausted => "entry_budget_exhausted",
            Self::Protected => "protected",
            Self::UnsafePath => "unsafe_path",
            Self::NotPresent => "not_present",
        }
    }

    pub(super) fn support_code(self) -> SoftwareSupportErrorCode {
        match self {
            Self::NotPresent => SoftwareSupportErrorCode::NotPresent,
            Self::UnsafePath | Self::EnumerationUnavailable | Self::EntryBudgetExhausted => {
                SoftwareSupportErrorCode::UnsafePath
            }
            _ => SoftwareSupportErrorCode::Protected,
        }
    }
}

type Reason = LeftoverRefusalReason;

pub(super) fn check_directory(root: &Path, mut budget: usize) -> Result<(), Reason> {
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        let entries = fs::read_dir(&directory).map_err(|_| Reason::EnumerationUnavailable)?;
        for entry in entries {
            budget = budget.checked_sub(1).ok_or(Reason::EntryBudgetExhausted)?;
            let path = entry.map_err(|_| Reason::EnumerationUnavailable)?.path();
            let entry = inspect_entry_no_follow(&path, &SystemPathReparseProbe)
                .map_err(|_| Reason::EnumerationUnavailable)?;
            if entry.safety != PathSafety::Safe {
                return Err(Reason::EnumerationUnavailable);
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or(Reason::EnumerationUnavailable)?;
            if entry.is_dir {
                if SAVE_DIRECTORIES
                    .iter()
                    .any(|leaf| name.eq_ignore_ascii_case(leaf))
                {
                    return Err(Reason::SavedGames);
                }
                if directory == root {
                    if name.eq_ignore_ascii_case("steamapps") {
                        return Err(Reason::SteamLibrary);
                    }
                    directories.push(path);
                }
            } else if entry.is_file {
                if name.eq_ignore_ascii_case("ext4.vhdx") {
                    return Err(Reason::WslVirtualDisk);
                }
                if path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        DISK_EXTENSIONS
                            .iter()
                            .any(|known| ext.eq_ignore_ascii_case(known))
                    })
                {
                    return Err(Reason::VirtualDisk);
                }
            } else {
                return Err(Reason::EnumerationUnavailable);
            }
        }
    }
    Ok(())
}
