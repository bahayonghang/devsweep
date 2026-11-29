//! Steam's registry locations identify the client. Its bounded local libraryfolders.vdf
//! is evidence for additional library roots, irrespective of their names or drives.
use super::Reason;
use crate::filesystem::{
    PathSafety, SystemPathReparseProbe, inspect_entry_no_follow, normalize_absolute_path,
};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

const VDF_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
pub(super) enum Clients {
    Registered,
    #[cfg(test)]
    Fixture(Vec<PathBuf>),
}

impl Clients {
    pub(super) fn libraries(&self) -> Result<Vec<PathBuf>, Reason> {
        let clients = match self {
            Self::Registered => registered_clients()?,
            #[cfg(test)]
            Self::Fixture(paths) => paths.clone(),
        };
        let mut roots = clients.clone();
        for client in clients {
            let manifest = client.join("steamapps").join("libraryfolders.vdf");
            if !local_absolute(&manifest) || plain_ancestors(&manifest).is_err() {
                return Err(Reason::SteamRegistrationUnavailable);
            }
            let invalid = |_| Reason::SteamRegistrationUnavailable;
            let leaf =
                inspect_entry_no_follow(&manifest, &SystemPathReparseProbe).map_err(invalid)?;
            if !leaf.is_file || leaf.safety != PathSafety::Safe || leaf.len > VDF_BYTES {
                return Err(Reason::SteamRegistrationUnavailable);
            }
            let mut content = String::new();
            fs::File::open(manifest)
                .map_err(invalid)?
                .take(VDF_BYTES + 1)
                .read_to_string(&mut content)
                .map_err(invalid)?;
            if content.len() as u64 > VDF_BYTES {
                return Err(Reason::SteamRegistrationUnavailable);
            }
            roots.extend(library_roots(&content).ok_or(Reason::SteamRegistrationUnavailable)?);
        }
        Ok(roots)
    }
}

#[cfg(windows)]
fn registered_clients() -> Result<Vec<PathBuf>, Reason> {
    use crate::software::{RegistryHive, RegistryView, arp::native_registry::*};
    let mut paths = Vec::new();
    for (hive, value) in [
        (RegistryHive::CurrentUser, "SteamPath"),
        (RegistryHive::LocalMachine, "InstallPath"),
    ] {
        for view in [RegistryView::Registry32, RegistryView::Registry64] {
            let key = RegKey::open(predefined_hive(hive), r"Software\Valve\Steam", view)
                .map_err(|_| Reason::SteamRegistrationUnavailable)?;
            if let Some(key) = key
                && let Some(value) = key
                    .string(value)
                    .map_err(|_| Reason::SteamRegistrationUnavailable)?
            {
                let path = PathBuf::from(value);
                if !local_absolute(&path) {
                    return Err(Reason::SteamRegistrationUnavailable);
                }
                if !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
    }
    Ok(paths)
}

#[cfg(not(windows))]
fn registered_clients() -> Result<Vec<PathBuf>, Reason> {
    Ok(Vec::new())
}

// Compare registration strings without probing external/disconnected libraries.
pub(super) fn contains_root(directory: &Path, library: &Path) -> bool {
    let (Ok(directory), Ok(library)) = (
        normalize_absolute_path(directory),
        normalize_absolute_path(library),
    ) else {
        return false;
    };
    #[cfg(windows)]
    let (directory, library) = (directory.to_lowercase(), library.to_lowercase());
    Path::new(&library).starts_with(&directory)
}

pub(super) fn disk_path(path: &Path) -> bool {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub(super) fn local_absolute(path: &Path) -> bool {
    if !disk_path(path) {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return false;
        };
        let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
            return false;
        };
        let root = [u16::from(letter), 58, 92, 0];
        // SAFETY: root is a terminated drive root; removable and fixed disks are local.
        matches!(
            unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) },
            2 | 3
        )
    }
    #[cfg(not(windows))]
    {
        true
    }
}

pub(super) fn plain_ancestors(path: &Path) -> Result<(), Reason> {
    let mut parents: Vec<_> = path.ancestors().skip(1).collect();
    while let Some(parent) = parents.pop() {
        let entry = inspect_entry_no_follow(parent, &SystemPathReparseProbe).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Reason::NotPresent
            } else {
                Reason::EnumerationUnavailable
            }
        })?;
        if !entry.is_dir || entry.safety != PathSafety::Safe {
            return Err(Reason::UnsafePath);
        }
    }
    Ok(())
}

// Read only quoted KeyValues pairs, balanced objects and // comments. Consume
// the entire document so a partial registration cannot silently omit a library.
fn library_roots(input: &str) -> Option<Vec<PathBuf>> {
    let mut input = input.trim_start_matches('\u{feff}').trim_start();
    if !quoted(&mut input)?.eq_ignore_ascii_case("libraryfolders") {
        return None;
    }
    input = input.trim_start().strip_prefix('{')?;
    let mut roots = Vec::new();
    let mut sections: Vec<String> = Vec::new();
    let mut section_path = false;
    loop {
        input = input.trim_start();
        if let Some(comment) = input.strip_prefix("//") {
            input = comment.split_once('\n')?.1;
        } else if let Some(rest) = input.strip_prefix('}') {
            input = rest;
            if sections.is_empty() {
                return (input.trim().is_empty() && !roots.is_empty()).then_some(roots);
            }
            if sections.len() == 1 && !section_path {
                return None;
            }
            sections.pop();
        } else {
            let key = quoted(&mut input)?;
            input = input.trim_start();
            if let Some(rest) = input.strip_prefix('{') {
                if sections.len() == 16 {
                    return None;
                }
                if sections.is_empty() {
                    if !numeric(&key) {
                        return None;
                    }
                    section_path = false;
                }
                sections.push(key);
                input = rest;
            } else {
                let value = quoted(&mut input)?;
                if (sections.is_empty() && numeric(&key))
                    || (sections.len() == 1 && key.eq_ignore_ascii_case("path"))
                {
                    if sections.len() == 1 {
                        if section_path {
                            return None;
                        }
                        section_path = true;
                    }
                    let path = PathBuf::from(value);
                    if !disk_path(&path) {
                        return None;
                    }
                    roots.push(path);
                }
            }
        }
    }
}

fn numeric(key: &str) -> bool {
    !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit())
}

fn quoted(input: &mut &str) -> Option<String> {
    let mut chars = input.strip_prefix('"')?.chars();
    let mut value = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                *input = chars.as_str();
                return Some(value);
            }
            '\\' => match chars.next()? {
                escaped @ ('\\' | '"') => value.push(escaped),
                _ => return None,
            },
            ch if ch.is_control() => return None,
            ch => value.push(ch),
        }
    }
    None
}

#[cfg(all(windows, test))]
#[test]
fn libraries_on_other_drives_and_volume_roots_use_component_boundaries() {
    // Literal registration; no read of any of the test drive letters.
    let content = r#""libraryfolders" { "0" { "path" "H:\\Client" } "1" { "path" "Q:\\My Library" } "2" { "path" "R:\\" } }"#;
    let roots = library_roots(content).unwrap();
    for (path, protected) in [
        (r"h:\client", true),
        (r"Q:\MY LIBRARY", true),
        (r"Q:\My", false),
        (r"Q:\My Library backup", false),
        (r"R:\", true),
        (r"R:\Unrelated", false),
    ] {
        assert_eq!(
            roots
                .iter()
                .any(|registered| contains_root(Path::new(path), registered)),
            protected,
            "{path}"
        );
    }
}
