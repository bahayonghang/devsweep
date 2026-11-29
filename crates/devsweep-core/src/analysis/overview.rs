//! Read-only logical size observations. No action, selection, or digest leaves this module.
use crate::{
    ai::{AiProvider, default_home_from_env},
    execution::resolve_home_dir,
    filesystem::{
        PathSafety, SystemPathReparseProbe, capture_path_identity, inspect_entry_no_follow,
        path_is_within, paths_equal,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverviewLocation {
    Home,
    AppData,
    OldDownloads,
    UserTemp,
    RecycleBin,
    WslDisk,
    HyperVDisk,
    AiHome,
    PackageCache,
}

impl OverviewLocation {
    pub fn label(
        self,
        language: crate::presentation_settings::PresentationLanguageTag,
    ) -> &'static str {
        let (en, zh) = match self {
            Self::Home => ("Home excluding AppData", "主目录（不含 AppData）"),
            Self::AppData => ("AppData", "AppData"),
            Self::OldDownloads => ("Downloads unchanged for 90 days", "90 天未修改的下载"),
            Self::UserTemp => ("User temporary directory", "用户临时目录"),
            Self::RecycleBin => ("Recycle Bin", "回收站"),
            Self::WslDisk => ("WSL virtual disk", "WSL 虚拟磁盘"),
            Self::HyperVDisk => ("Hyper-V virtual disks", "Hyper-V 虚拟磁盘"),
            Self::AiHome => ("AI tool home", "AI 工具主目录"),
            Self::PackageCache => ("Package cache", "包管理器缓存"),
        };
        match language {
            crate::presentation_settings::PresentationLanguageTag::En => en,
            crate::presentation_settings::PresentationLanguageTag::ZhCn => zh,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum OverviewSize {
    Measured { bytes: u64 },
    LowerBound { bytes: u64 },
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverviewMode {
    Analyze,
    Clean,
    Status,
}

impl OverviewMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Analyze => "analyze",
            Self::Clean => "clean",
            Self::Status => "status",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalyzeOverviewRowV1 {
    pub location: OverviewLocation,
    pub path: Option<PathBuf>,
    /// Additional disjoint locations when Windows redirects part of AppData.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_paths: Vec<PathBuf>,
    pub size: OverviewSize,
    /// Review destination only. No path or selection crosses into Clean.
    pub mode: OverviewMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_id: Option<String>,
    pub included_in: Option<OverviewLocation>,
    pub additive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalyzeOverviewV1 {
    pub version: u32,
    pub rows: Vec<AnalyzeOverviewRowV1>,
}

#[derive(Clone, Copy)]
enum Filter<'a> {
    All,
    Except(&'a [PathBuf]),
    Old(SystemTime),
    VerifiedArchives(u64),
    Vhd,
}

/// Logical file lengths bounded by object identity, enumeration count and elapsed time.
/// A failed read has no numeric value. An exhausted budget produces a lower bound.
fn measure(root: &Path, filter: Filter<'_>) -> Option<OverviewSize> {
    let info = |p: &Path| inspect_entry_no_follow(p, &SystemPathReparseProbe);
    match info(root) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => return Some(OverviewSize::Unknown),
        Ok(entry) if entry.safety != PathSafety::Safe => return Some(OverviewSize::Unknown),
        Ok(_) => {}
    }
    if root.ancestors().skip(1).any(|parent| {
        !info(parent).is_ok_and(|entry| entry.is_dir && entry.safety == PathSafety::Safe)
    }) {
        return Some(OverviewSize::Unknown);
    }
    if let Filter::VerifiedArchives(bytes) = filter {
        return Some(OverviewSize::Measured { bytes });
    }
    let mut bytes = 0u64;
    let mut count = 0usize;
    let mut incomplete = matches!(filter, Filter::Old(_));
    let mut seen = HashSet::new();
    let mut pending = vec![root.to_owned()];
    let started = Instant::now();
    let result = (|| -> io::Result<()> {
        while let Some(path) = pending.pop() {
            if started.elapsed() >= Duration::from_secs(2) {
                incomplete = true;
                break;
            }
            let entry = info(&path)?;
            if entry.safety != PathSafety::Safe || !(entry.is_file || entry.is_dir) {
                incomplete = true;
                continue;
            }
            if !seen.insert(capture_path_identity(&path)?.value) {
                continue;
            }
            if entry.is_file {
                if let Filter::Old(cutoff) = filter {
                    let modified = entry
                        .modified
                        .ok_or_else(|| io::Error::other("mtime unavailable"))?;
                    if modified > cutoff {
                        continue;
                    }
                }
                if !matches!(filter, Filter::Vhd) || is_disk(&path) {
                    bytes = bytes.saturating_add(entry.len);
                }
            } else if entry.is_dir {
                for child in fs::read_dir(&path)? {
                    count += 1;
                    if count > 50_000 || started.elapsed() >= Duration::from_secs(2) {
                        incomplete = true;
                        return Ok(());
                    }
                    let child = child?.path();
                    if matches!(filter, Filter::Except(excluded) if excluded.iter().any(|p|
                        p.file_name().zip(child.file_name()).is_some_and(|(a,b)| a.eq_ignore_ascii_case(b))
                        && paths_equal(p, &child)))
                    {
                        continue;
                    }
                    if path == root
                        && let Filter::Old(cutoff) = filter
                    {
                        let child_info = info(&child)?;
                        if child_info.safety != PathSafety::Safe {
                            continue;
                        }
                        let modified = child_info
                            .modified
                            .ok_or_else(|| io::Error::other("mtime unavailable"))?;
                        if modified > cutoff {
                            continue;
                        }
                    }
                    pending.push(child);
                }
            }
        }
        Ok(())
    })();
    Some(match result {
        Err(_) => OverviewSize::Unknown,
        Ok(()) if incomplete => OverviewSize::LowerBound { bytes },
        Ok(()) => OverviewSize::Measured { bytes },
    })
}

fn is_disk(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("vhd") || s.eq_ignore_ascii_case("vhdx"))
}

#[cfg(windows)]
fn recycle_size() -> OverviewSize {
    use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    // Null queries all volumes for the calling user. This API only reports size/count.
    let status = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
    if status >= 0 && info.i64Size >= 0 {
        OverviewSize::Measured {
            bytes: info.i64Size as u64,
        }
    } else {
        OverviewSize::Unknown
    }
}

fn safe_dir(path: &Path) -> bool {
    inspect_entry_no_follow(path, &SystemPathReparseProbe)
        .is_ok_and(|entry| entry.is_dir && entry.safety == PathSafety::Safe)
}

fn containing_location(
    path: &Path,
    home: Option<&Path>,
    appdata: &[PathBuf],
) -> Option<OverviewLocation> {
    if appdata.iter().any(|p| path_is_within(p, path)) {
        Some(OverviewLocation::AppData)
    } else if home.is_some_and(|p| path_is_within(p, path)) {
        Some(OverviewLocation::Home)
    } else {
        None
    }
}

fn old_downloads_row(
    home: Option<&Path>,
    appdata: &[PathBuf],
    cutoff: SystemTime,
) -> Option<AnalyzeOverviewRowV1> {
    let (path, size) = match crate::scan::downloads::overview_folder(home) {
        Ok(Some(path)) => {
            let size = measure(&path, Filter::Old(cutoff))?;
            (Some(path), size)
        }
        Ok(None) => return None,
        Err(_) => (None, OverviewSize::Unknown),
    };
    let included_in = path
        .as_deref()
        .and_then(|p| containing_location(p, home, appdata));
    Some(AnalyzeOverviewRowV1 {
        location: OverviewLocation::OldDownloads,
        path,
        additional_paths: Vec::new(),
        size,
        mode: OverviewMode::Analyze,
        rule_id: None,
        included_in,
        additive: false,
    })
}

/// Observes current-user locations. An unreadable location stays visible as unknown.
pub fn analyze_overview() -> AnalyzeOverviewV1 {
    use OverviewLocation::*;
    let home = resolve_home_dir().filter(|p| p.is_absolute());
    let local = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let roaming = env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let mut appdata_roots = Vec::<PathBuf>::new();
    for path in home
        .iter()
        .map(|p| p.join("AppData"))
        .chain(local.iter().cloned())
        .chain(roaming.iter().cloned())
    {
        if !appdata_roots
            .iter()
            .any(|parent| path_is_within(parent, &path))
        {
            appdata_roots.retain(|p| !path_is_within(&path, p));
            appdata_roots.push(path);
        }
    }
    let mut rows = Vec::new();
    let measured = appdata_roots
        .iter()
        .filter_map(|root| measure(root, Filter::All).map(|size| (root, size)))
        .collect::<Vec<_>>();
    if let Some((first, _)) = measured.first() {
        let mut total = 0u64;
        let mut lower = false;
        let mut unknown = false;
        for (_, size) in &measured {
            match size {
                OverviewSize::Measured { bytes } => total = total.saturating_add(*bytes),
                OverviewSize::LowerBound { bytes } => {
                    lower = true;
                    total = total.saturating_add(*bytes);
                }
                OverviewSize::Unknown => unknown = true,
            }
        }
        let size = if unknown {
            OverviewSize::Unknown
        } else if lower {
            OverviewSize::LowerBound { bytes: total }
        } else {
            OverviewSize::Measured { bytes: total }
        };
        rows.push(AnalyzeOverviewRowV1 {
            location: AppData,
            path: Some((*first).clone()),
            additional_paths: measured.iter().skip(1).map(|(p, _)| (*p).clone()).collect(),
            size,
            mode: OverviewMode::Analyze,
            rule_id: None,
            included_in: None,
            additive: true,
        });
    }
    let cutoff = SystemTime::now() - Duration::from_secs(90 * 86400);
    if let Some(downloads) = old_downloads_row(home.as_deref(), &appdata_roots, cutoff) {
        rows.push(downloads);
    }
    let mut add = |location, path: PathBuf, filter, mode: OverviewMode, rule: Option<&str>| {
        let Some(size) = measure(&path, filter) else {
            return;
        };
        let included_in = if location == Home {
            None
        } else {
            containing_location(&path, home.as_deref(), &appdata_roots)
        };
        let row = AnalyzeOverviewRowV1 {
            location,
            path: Some(path),
            additional_paths: Vec::new(),
            size,
            mode,
            rule_id: rule.map(str::to_owned),
            included_in,
            additive: location == Home,
        };
        if location == Home {
            rows.insert(0, row);
        } else {
            rows.push(row);
        }
    };
    if let Some(home) = &home {
        add(
            Home,
            home.clone(),
            Filter::Except(&appdata_roots),
            OverviewMode::Analyze,
            None,
        );
        let disk_root = home.join("Documents/Hyper-V/Virtual Hard Disks");
        add(
            HyperVDisk,
            disk_root,
            Filter::Vhd,
            OverviewMode::Analyze,
            None,
        );
    }
    add(
        UserTemp,
        env::temp_dir(),
        Filter::All,
        OverviewMode::Clean,
        None,
    );
    if let Some(local) = local {
        for (directory, suffix) in [("Packages", "LocalState/ext4.vhdx"), ("wsl", "ext4.vhdx")] {
            let parent = local.join(directory);
            if !safe_dir(&parent) {
                continue;
            }
            if let Ok(children) = fs::read_dir(&parent) {
                let mut disks = children
                    .take(4096)
                    .filter_map(Result::ok)
                    .map(|child| child.path())
                    .filter(|p| safe_dir(p))
                    .map(|p| p.join(suffix))
                    .collect::<Vec<_>>();
                disks.sort();
                for disk in disks {
                    let parent = disk.parent().expect("disk child");
                    if safe_dir(parent) {
                        add(WslDisk, disk, Filter::All, OverviewMode::Analyze, None);
                    }
                }
            }
        }
    }
    for provider in AiProvider::ALL {
        if let Some(path) = default_home_from_env(provider).filter(|p| p.is_absolute()) {
            add(AiHome, path, Filter::All, OverviewMode::Clean, None);
        }
    }
    for footprint in crate::scan::provider_footprints(None) {
        let rule = Some(footprint.rule_id);
        if let Some((root, bytes)) = footprint.archive_total {
            add(
                PackageCache,
                root,
                Filter::VerifiedArchives(bytes),
                OverviewMode::Clean,
                rule,
            );
        } else {
            for path in footprint.paths {
                add(PackageCache, path, Filter::All, OverviewMode::Clean, rule);
            }
        }
    }
    #[cfg(windows)]
    rows.push(AnalyzeOverviewRowV1 {
        location: RecycleBin,
        path: None,
        additional_paths: Vec::new(),
        size: recycle_size(),
        mode: OverviewMode::Status,
        rule_id: None,
        included_in: None,
        additive: false,
    });
    AnalyzeOverviewV1 { version: 1, rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn special_files_leave_the_regular_file_total_as_a_lower_bound() {
        let temp = tempfile::tempdir().unwrap();
        let _listener = std::os::unix::net::UnixListener::bind(temp.path().join("socket")).unwrap();
        fs::write(temp.path().join("regular"), b"abc").unwrap();
        assert_eq!(
            measure(temp.path(), Filter::All),
            Some(OverviewSize::LowerBound { bytes: 3 })
        );
    }

    #[cfg(windows)]
    #[test]
    fn old_downloads_measure_the_redirected_folder_only_by_mtime() {
        use crate::scan::downloads::set_fixture_folder;
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                set_fixture_folder(None);
            }
        }
        let temp = tempfile::TempDir::new().unwrap();
        let home = temp.path().join("profile");
        let decoy = home.join("Downloads");
        let actual = temp.path().join("redirected");
        fs::create_dir_all(&decoy).unwrap();
        fs::create_dir_all(&actual).unwrap();
        let cutoff = SystemTime::now() - Duration::from_secs(90 * 86400);
        for (path, data) in [
            (decoy.join("old"), &b"decoy"[..]),
            (actual.join("archive.any"), &b"old"[..]),
        ] {
            fs::write(&path, data).unwrap();
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(cutoff - Duration::from_secs(1))
                .unwrap();
        }
        fs::write(actual.join("today.msi"), b"recent").unwrap();
        let _reset = Reset;
        set_fixture_folder(Some(actual.clone()));
        let observe = || old_downloads_row(Some(&home), &[], cutoff);
        let row = observe().unwrap();
        assert_eq!(row.path.as_deref(), Some(actual.as_path()));
        assert_eq!(row.size, OverviewSize::LowerBound { bytes: 3 });
        assert_eq!(row.included_in, None);
        assert_eq!(row.mode, OverviewMode::Analyze);
        assert_eq!(row.rule_id, None);
        set_fixture_folder(Some(temp.path().join("missing")));
        assert!(observe().is_none());
        set_fixture_folder(Some(PathBuf::from("invalid-relative-registration")));
        let unknown = observe().unwrap();
        assert_eq!(unknown.size, OverviewSize::Unknown);
        assert!(unknown.path.is_none());
    }

    #[test]
    fn recently_modified_files_do_not_inflate_the_old_download_lower_bound() {
        let temp = tempfile::TempDir::new().unwrap();
        let directory = temp.path().join("archive");
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("new.msi"), b"recent").unwrap();
        let cutoff = SystemTime::now() - Duration::from_secs(90 * 86_400);
        #[cfg(not(windows))]
        let archive = fs::File::open(&directory);
        #[cfg(windows)]
        let archive = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .access_mode(windows_sys::Win32::Storage::FileSystem::FILE_WRITE_ATTRIBUTES)
                .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS)
                .open(&directory)
        };
        archive
            .unwrap()
            .set_modified(cutoff - Duration::from_secs(60))
            .unwrap();
        let old = temp.path().join("old.msi");
        fs::write(&old, b"old").unwrap();
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(cutoff - Duration::from_secs(60))
            .unwrap();
        assert_eq!(
            measure(temp.path(), Filter::Old(cutoff)),
            Some(OverviewSize::LowerBound { bytes: 3 })
        );
    }

    #[test]
    fn missing_is_omitted_and_invalid_measurement_is_unknown() {
        let root = tempfile::TempDir::new().unwrap();
        assert_eq!(measure(&root.path().join("absent"), Filter::All), None);
        assert_eq!(
            measure(&root.path().join("bad\0entry"), Filter::All),
            Some(OverviewSize::Unknown)
        );
    }
}
