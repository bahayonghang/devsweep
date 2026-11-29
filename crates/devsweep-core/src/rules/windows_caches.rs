//! Closed, read-only Windows cache discovery and live eligibility checks.
//! Default application layouts only; a matching directory name is not authority.
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use crate::{
    filesystem::{
        PathSafety, SystemPathReparseProbe, inspect_entry_no_follow, path_is_within, paths_equal,
    },
    model::ScanCoverageStatus,
};

use super::definitions::cache_profiles::{
    AppData, CacheLayout, CommunicationProduct, OwnerProof, Retention, WindowsCacheProfile,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnerState {
    Idle,
    Busy,
    Unknown,
}

#[derive(Debug)]
pub(crate) struct WindowsCacheUnavailable {
    pub path: PathBuf,
    pub status: ScanCoverageStatus,
    pub detail: String,
}

#[derive(Debug, Default)]
pub(crate) struct WindowsCacheDiscovery {
    /// Recognized exact children, including unavailable observations. Never roots.
    /// Unproven UserTemp ownership stays coverage-only and is not a candidate.
    pub candidates: Vec<PathBuf>,
    /// Path-specific refusals, or root/provider failures without a candidate.
    pub unavailable: Vec<WindowsCacheUnavailable>,
}

#[derive(Debug, Clone, Copy)]
struct Failure(ScanCoverageStatus, &'static str);
type Check<T> = Result<T, Failure>;
const CHILD_LIMIT: usize = 4096;
const PROFILE_LIMIT: usize = 128;
const METADATA_LIMIT: u64 = 1024 * 1024;

struct Budget {
    entries: usize,
    started: Instant,
}
impl Budget {
    fn new() -> Self {
        Self {
            entries: 0,
            started: Instant::now(),
        }
    }
    fn spend(&mut self) -> Check<()> {
        self.entries += 1;
        if self.entries > 50_000 || self.started.elapsed() > Duration::from_secs(2) {
            return Err(Failure(
                ScanCoverageStatus::BudgetLimited,
                "cache verification budget exhausted",
            ));
        }
        Ok(())
    }
}

struct Roots {
    communication_registration: fn(&Roots, CommunicationProduct) -> Check<String>,
    local: Option<PathBuf>,
    local_low: Option<PathBuf>,
    roaming: Option<PathBuf>,
    program_files: Vec<PathBuf>,
    temp_override: Option<PathBuf>,
    editor_override: bool,
}
impl Roots {
    fn current() -> Self {
        Self {
            communication_registration,
            local: env::var_os("LOCALAPPDATA").map(PathBuf::from),
            local_low: env::var_os("USERPROFILE")
                .map(|p| PathBuf::from(p).join("AppData/LocalLow")),
            roaming: env::var_os("APPDATA").map(PathBuf::from),
            program_files: ["ProgramFiles", "ProgramFiles(x86)"]
                .iter()
                .filter_map(env::var_os)
                .map(PathBuf::from)
                .collect(),
            temp_override: env::var_os("TEMP")
                .or_else(|| env::var_os("TMP"))
                .map(PathBuf::from),
            editor_override: ["VSCODE_APPDATA", "VSCODE_PORTABLE", "VSCODE_DEV"]
                .iter()
                .any(|name| env::var_os(name).is_some()),
        }
    }
    fn app_data(&self, location: AppData) -> Check<&Path> {
        let base = match location {
            AppData::Local => &self.local,
            AppData::LocalLow => &self.local_low,
            AppData::Roaming => &self.roaming,
        };
        base.as_deref()
            .filter(|path| path.is_absolute())
            .ok_or(Failure(
                ScanCoverageStatus::OwnershipUnknown,
                "current-user application-data root unavailable",
            ))
    }
    fn local_chromium_root(&self, family: &WindowsCacheProfile) -> Check<Option<PathBuf>> {
        if matches!(
            (family.base, family.layout),
            (AppData::Roaming, CacheLayout::Chromium { .. })
        ) {
            return Ok(Some(self.app_data(AppData::Local)?.join(family.relative)));
        }
        Ok(None)
    }
    fn root(&self, family: &WindowsCacheProfile) -> Check<PathBuf> {
        let path = self.app_data(family.base)?.join(family.relative);
        if matches!(
            family.layout,
            CacheLayout::Launcher { .. }
                | CacheLayout::ShaderLeaf
                | CacheLayout::JetBrainsVersions { .. }
        ) && self.program_files.iter().any(|p| path_is_within(p, &path))
        {
            return Err(Failure(
                ScanCoverageStatus::Protected,
                "installation directories are outside current-user caches",
            ));
        }
        if matches!(family.layout, CacheLayout::TempEntries)
            && self
                .temp_override
                .as_ref()
                .is_some_and(|temp| !paths_equal(temp, &path))
        {
            return Err(Failure(
                ScanCoverageStatus::Unsupported,
                "custom temporary root is not supported; default current-user Temp only",
            ));
        }
        Ok(path)
    }
}

fn current_activity(proof: OwnerProof) -> OwnerState {
    match proof {
        OwnerProof::Processes {
            names, ambiguous, ..
        } => process_activity(names, ambiguous),
        OwnerProof::TempEntry { .. }
        | OwnerProof::FileOccupancy
        | OwnerProof::Unattributed { .. } => OwnerState::Unknown,
    }
}

/// Observe only families whose real configured footprint intersects this Analyze scope.
pub(crate) fn analyze_cache_footprints(scope: &Path) -> Vec<(PathBuf, &'static str)> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let roots = Roots::current();
    let mut footprints = Vec::new();
    for profile in super::WINDOWS_CACHE_RULES {
        let Ok(root) = roots.root(profile) else {
            continue;
        };
        let intersects = |path: &Path| path_is_within(path, scope) || path_is_within(scope, path);
        if !intersects(&root)
            && !roots
                .local_chromium_root(profile)
                .ok()
                .flatten()
                .as_deref()
                .is_some_and(intersects)
        {
            continue;
        }
        // Analyze only needs proof that the registered leaf belongs to Clean.
        // Reading the profile metadata does not authorize an action on the cache.
        if profile.has_registered_profile_cache() {
            if let Ok(paths) = resolve(
                &roots,
                profile,
                &root,
                &mut Budget::new(),
                &mut WindowsCacheDiscovery::default(),
            ) {
                footprints.extend(
                    paths
                        .into_iter()
                        .filter(|path| {
                            intersects(path)
                                && cache_location_entry(path, profile, &SystemPathReparseProbe)
                                    .is_ok()
                        })
                        .map(|path| (path, profile.id)),
                );
            }
            continue;
        }
        let only =
            if path_is_within(&root, scope) && matches!(profile.layout, CacheLayout::TempEntries) {
                scope
                    .ancestors()
                    .find(|p| p.parent().is_some_and(|parent| paths_equal(parent, &root)))
            } else {
                None
            };
        let result = discover(&roots, profile, current_activity(profile.owner), only);
        for path in result.candidates {
            // A fresh or busy temporary directory is not a verified stale cache.
            if matches!(profile.layout, CacheLayout::TempEntries)
                && result
                    .unavailable
                    .iter()
                    .any(|problem| paths_equal(&problem.path, &path))
            {
                continue;
            }
            footprints.push((path, profile.id));
        }
    }
    footprints
}

fn communication_registration(roots: &Roots, product: CommunicationProduct) -> Check<String> {
    // The isolated unit-test process supplies a package catalogue independently of its cache tree.
    #[cfg(all(test, windows))]
    if env::var("DEVSWEEP_COMMUNICATION_PIPELINE_FIXTURE").as_deref() == Ok("catalogue") {
        let entry = roots
            .app_data(AppData::Local)?
            .join("test-catalogue")
            .join(product.name());
        return (read_metadata(&entry)? == b"registered")
            .then(|| "fixture-registration".into())
            .ok_or(Failure(
                ScanCoverageStatus::OwnershipUnknown,
                "unverified test installation",
            ));
    }
    let unavailable = Failure(
        ScanCoverageStatus::OwnershipUnknown,
        "no matching installation registration for this default communication profile",
    );
    #[cfg(not(windows))]
    {
        let _ = (roots, product);
        Err(unavailable)
    }
    #[cfg(windows)]
    {
        use CommunicationProduct::{Discord, Slack, Teams, Vesktop, Zoom};
        if product == Teams {
            use windows::Win32::UI::Shell::{CSIDL_LOCAL_APPDATA, SHGetFolderPathW};
            let mut buffer = [0u16; 260];
            // SAFETY: caller-owned MAX_PATH buffer, current user, read-only folder lookup.
            unsafe { SHGetFolderPathW(None, CSIDL_LOCAL_APPDATA as i32, None, 0, &mut buffer) }
                .map_err(|_| unavailable)?;
            let length = buffer.iter().position(|c| *c == 0).ok_or(unavailable)?;
            let local =
                PathBuf::from(String::from_utf16(&buffer[..length]).map_err(|_| unavailable)?);
            if !paths_equal(&local, roots.app_data(AppData::Local)?) {
                return Err(unavailable);
            }
            return crate::software::registered_teams_package().ok_or(unavailable);
        }
        let (names, publishers): (&[&str], &[&str]) = match product {
            Discord => (
                &["Discord"],
                &["Discord Inc.", "Discord Inc. (Squirrel)", "Discord Inc"],
            ),
            Slack => (
                &["Slack"],
                &[
                    "Slack Technologies Inc.",
                    "Slack Technologies, Inc.",
                    "Slack Technologies, LLC",
                ],
            ),
            Zoom => (
                &["Zoom", "Zoom Workplace"],
                &[
                    "Zoom Video Communications, Inc.",
                    "Zoom Communications, Inc.",
                ],
            ),
            Vesktop => (&["Vesktop"], &["Vendicated", "Vencord"]),
            Teams => unreachable!(),
        };
        let (install, version) =
            crate::software::registered_cache_install(names, publishers).ok_or(unavailable)?;
        let exe = match product {
            Discord | Slack => {
                let base = roots.app_data(AppData::Local)?.join(product.name());
                let current = base.join(format!("app-{version}"));
                if !paths_equal(&install, &base) && !paths_equal(&install, &current) {
                    return Err(unavailable);
                }
                current.join(if product == Discord {
                    "Discord.exe"
                } else {
                    "slack.exe"
                })
            }
            Vesktop => {
                let base = roots.app_data(AppData::Local)?.join("Programs/vesktop");
                if !paths_equal(&install, &base) || env::var_os("VENCORD_USER_DATA_DIR").is_some() {
                    return Err(unavailable);
                }
                let uninstaller = base.join("Uninstall Vesktop.exe");
                safe_ancestors(&uninstaller)?;
                if !safe_entry(&uninstaller)?.is_file {
                    return Err(unavailable);
                }
                base.join("Vesktop.exe")
            }
            Zoom => {
                let user = roots.app_data(AppData::Roaming)?.join("Zoom");
                let base = std::iter::once(user)
                    .chain(roots.program_files.iter().map(|p| p.join("Zoom")))
                    .find(|base| {
                        paths_equal(&install, base) || paths_equal(&install, &base.join("bin"))
                    })
                    .ok_or(unavailable)?;
                base.join("bin/Zoom.exe")
            }
            Teams => unreachable!(),
        };
        safe_ancestors(&exe)?;
        if !safe_entry(&exe)?.is_file {
            return Err(unavailable);
        }
        let identity = crate::filesystem::capture_path_identity(&exe).map_err(|_| unavailable)?;
        serde_json::to_string(&(install, version, identity)).map_err(|_| unavailable)
    }
}

pub(crate) fn discover_windows_caches(family: &WindowsCacheProfile) -> WindowsCacheDiscovery {
    if !cfg!(windows) {
        return WindowsCacheDiscovery {
            candidates: vec![],
            unavailable: vec![WindowsCacheUnavailable {
                path: PathBuf::new(),
                status: ScanCoverageStatus::Unsupported,
                detail: "Windows current-user caches are unsupported on this platform".into(),
            }],
        };
    }
    discover(
        &Roots::current(),
        family,
        current_activity(family.owner),
        None,
    )
}

/// The registry and live execution guard both call this; scan facts are not authority.
pub(crate) fn validate_windows_cache(
    family: &WindowsCacheProfile,
    path: &Path,
) -> anyhow::Result<()> {
    if !cfg!(windows) {
        anyhow::bail!("Windows cache cleanup is unsupported on this platform")
    }
    if matches!(family.layout, CacheLayout::JetBrainsVersions { .. }) {
        safe_ancestors(path).map_err(|error| anyhow::anyhow!(error.1))?;
    }
    let outcome = discover(
        &Roots::current(),
        family,
        current_activity(family.owner),
        Some(path),
    );
    if let Some(issue) = outcome
        .unavailable
        .iter()
        .find(|issue| issue.path.as_os_str().is_empty() || path_is_within(&issue.path, path))
    {
        anyhow::bail!("{}", issue.detail)
    }
    if !outcome
        .candidates
        .iter()
        .any(|candidate| paths_equal(candidate, path))
    {
        anyhow::bail!("path is not a recognized current-user cache child; rescan required")
    }
    Ok(())
}

/// The selected profile's registration is part of its live confirmation. A
/// change in a different profile does not invalidate this one.
pub(crate) fn stable_browser_registration(
    family: &WindowsCacheProfile,
    path: &Path,
) -> anyhow::Result<Option<String>> {
    if let CacheLayout::Communication { product, .. } = family.layout {
        let roots = Roots::current();
        return (roots.communication_registration)(&roots, product)
            .map(Some)
            .map_err(|e| anyhow::anyhow!(e.1));
    }
    if !matches!(
        family.layout,
        CacheLayout::Chromium {
            stable_product: Some(_),
            ..
        }
    ) {
        return Ok(None);
    }
    let name = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow::anyhow!("browser profile name unavailable"))?;
    let root = Roots::current()
        .root(family)
        .map_err(|failure| anyhow::anyhow!(failure.1))?;
    let metadata =
        json_metadata(&root.join("Local State")).map_err(|failure| anyhow::anyhow!(failure.1))?;
    let registration = metadata
        .pointer("/profile/info_cache")
        .and_then(|profiles| profiles.get(name))
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("browser profile registration unavailable"))?;
    use sha2::{Digest, Sha256};
    Ok(Some(crate::digest_encoding::hex_digest(Sha256::digest(
        serde_json::to_vec(registration)?,
    ))))
}

/// Reconstruct only the closed footprint. Dynamic activity remains a preview/live
/// refusal so one running application cannot invalidate unrelated plan targets.
pub(crate) fn validate_windows_cache_location(
    family: &WindowsCacheProfile,
    path: &Path,
) -> anyhow::Result<()> {
    if !cfg!(windows) {
        anyhow::bail!("Windows cache cleanup is unsupported on this platform")
    }
    if matches!(family.layout, CacheLayout::JetBrainsVersions { .. }) {
        safe_ancestors(path).map_err(|error| anyhow::anyhow!(error.1))?;
    }
    if let OwnerProof::Unattributed { reason } = family.owner {
        anyhow::bail!("{}", reason.en)
    }
    let roots = Roots::current();
    let root = roots
        .root(family)
        .map_err(|error| anyhow::anyhow!(error.1))?;
    let mut evidence = WindowsCacheDiscovery::default();
    let paths = resolve(&roots, family, &root, &mut Budget::new(), &mut evidence)
        .map_err(|error| anyhow::anyhow!(error.1))?;
    if !paths.iter().any(|candidate| paths_equal(candidate, path)) {
        anyhow::bail!("path is not a recognized current-user cache child; rescan required")
    }
    if let Some(issue) = evidence
        .unavailable
        .iter()
        .find(|issue| path_is_within(&issue.path, path))
    {
        anyhow::bail!("{}", issue.detail)
    }
    cache_location_entry(path, family, &SystemPathReparseProbe)
        .map_err(|error| anyhow::anyhow!(error.1))
}

fn discover(
    roots: &Roots,
    family: &WindowsCacheProfile,
    owner: OwnerState,
    only: Option<&Path>,
) -> WindowsCacheDiscovery {
    let mut result = WindowsCacheDiscovery::default();
    let mut budget = Budget::new();
    let root = match roots.root(family) {
        Ok(path) => path,
        Err(error) => {
            issue(&mut result, PathBuf::new(), error);
            return result;
        }
    };
    // These channels share executable names with other installations. With
    // no idle proof, report coverage without reading any profile or cache.
    let owner_check = match (family.owner, owner) {
        (OwnerProof::TempEntry { .. } | OwnerProof::FileOccupancy, _) | (_, OwnerState::Idle) => {
            Ok(())
        }
        (_, OwnerState::Busy) => Err(Failure(
            ScanCoverageStatus::Busy,
            "application is running; close it and rescan",
        )),
        (_, OwnerState::Unknown) => Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "application activity could not be verified; close the application and rescan",
        )),
    };
    if matches!(
        family.owner,
        OwnerProof::Processes {
            coverage_only_when_unavailable: true,
            ..
        }
    ) && let Err(error) = owner_check
    {
        issue(
            &mut result,
            root.clone(),
            directory(&root).err().unwrap_or(error),
        );
        return result;
    }
    let resolved = resolve(roots, family, &root, &mut budget, &mut result);
    let paths = match resolved {
        Ok(paths) => paths,
        Err(error) => {
            issue(&mut result, root, error);
            return result;
        }
    };
    for path in paths {
        if only.is_some_and(|selected| !paths_equal(selected, &path)) {
            continue;
        }
        // A root which cannot be reconstructed must remain coverage-only.
        // Otherwise one unsafe observation would invalidate healthy plan rows.
        if let Err(error) = cache_location_entry(&path, family, &SystemPathReparseProbe) {
            issue(&mut result, path, error);
            continue;
        }
        let checked = owner_check.and_then(|()| {
            if family.uses_file_occupancy() {
                // Each leaf gets its own budget. Check the live holders last.
                verify_tree(&path, family, cache_clock(), &mut Budget::new()).map_err(|error| {
                    match error {
                        Failure(
                            ScanCoverageStatus::BudgetLimited | ScanCoverageStatus::Failed,
                            detail,
                        ) => Failure(ScanCoverageStatus::OwnershipUnknown, detail),
                        other => other,
                    }
                })?;
                require_idle_shader(&path)
            } else {
                verify_tree(&path, family, cache_clock(), &mut budget)
            }
        });
        if let Err(error) = checked {
            // Unproven UserTemp ownership is coverage-only; it is not a cleanup candidate.
            if !matches!(family.owner, OwnerProof::TempEntry { .. })
                || error.0 != ScanCoverageStatus::OwnershipUnknown
            {
                result.candidates.push(path.clone());
            }
            issue(&mut result, path, error);
        } else {
            result.candidates.push(path);
        }
    }
    result
}

fn require_idle_shader(path: &Path) -> Check<()> {
    #[cfg(windows)]
    {
        use crate::filesystem::occupancy::{ProjectOccupancyRefusal, tree};
        tree::require_idle(path).map_err(|refusal| match refusal {
            ProjectOccupancyRefusal::Busy { .. } => {
                Failure(ScanCoverageStatus::Busy, "shader cache is in use")
            }
            ProjectOccupancyRefusal::OwnershipUnknown { .. } => Failure(
                ScanCoverageStatus::OwnershipUnknown,
                "shader cache occupancy could not be verified for the entire directory",
            ),
        })
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(Failure(
            ScanCoverageStatus::Unsupported,
            "shader cache occupancy is unsupported on this platform",
        ))
    }
}

fn issue(result: &mut WindowsCacheDiscovery, path: PathBuf, error: Failure) {
    result.unavailable.push(WindowsCacheUnavailable {
        path,
        status: error.0,
        detail: error.1.into(),
    });
}

fn safe_entry(path: &Path) -> Check<crate::filesystem::InspectedEntry> {
    safe_entry_with_probe(path, &SystemPathReparseProbe)
}

fn cache_location_entry(
    path: &Path,
    family: &WindowsCacheProfile,
    probe: &dyn crate::filesystem::PathReparseProbe,
) -> Check<()> {
    let entry = safe_entry_with_probe(path, probe)?;
    if !matches!(family.owner, OwnerProof::TempEntry { .. }) && !entry.is_dir {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "application cache child is not a directory",
        ));
    }
    Ok(())
}

fn safe_entry_with_probe(
    path: &Path,
    probe: &dyn crate::filesystem::PathReparseProbe,
) -> Check<crate::filesystem::InspectedEntry> {
    // The shared no-follow probe also rejects cloud/offline reparse tags.
    let entry = inspect_entry_no_follow(path, probe).map_err(|error| {
        Failure(
            if error.kind() == std::io::ErrorKind::NotFound {
                ScanCoverageStatus::Absent
            } else {
                ScanCoverageStatus::Failed
            },
            "cache path is absent or unreadable",
        )
    })?;
    if !matches!(entry.safety, PathSafety::Safe) {
        return Err(Failure(
            ScanCoverageStatus::Protected,
            "cache path contains a link, cloud placeholder or unverifiable reparse point",
        ));
    }
    if !entry.is_dir && !entry.is_file {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "cache entry is not a regular file or directory",
        ));
    }
    Ok(entry)
}

fn safe_ancestors(path: &Path) -> Check<()> {
    if !path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        })
    {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "cache root must be an absolute normalized path",
        ));
    }
    for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        safe_entry(ancestor)?;
    }
    Ok(())
}

fn directory(path: &Path) -> Check<()> {
    safe_ancestors(path)?;
    if !safe_entry(path)?.is_dir {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "expected application directory is not a directory",
        ));
    }
    Ok(())
}

fn read_metadata(path: &Path) -> Check<Vec<u8>> {
    safe_ancestors(path)?;
    let entry = safe_entry(path)?;
    if !entry.is_file || entry.len > METADATA_LIMIT {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "application metadata is not a bounded regular file",
        ));
    }
    let mut bytes = Vec::new();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ);
    }
    options
        .open(path)
        .and_then(|file| file.take(METADATA_LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| {
            Failure(
                ScanCoverageStatus::Failed,
                "application metadata could not be read",
            )
        })?;
    if bytes.len() as u64 > METADATA_LIMIT {
        return Err(Failure(
            ScanCoverageStatus::BudgetLimited,
            "application metadata exceeded its read budget",
        ));
    }
    Ok(bytes)
}

fn json_metadata(path: &Path) -> Check<serde_json::Value> {
    serde_json::from_slice(&read_metadata(path)?).map_err(|_| {
        Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "application metadata is invalid",
        )
    })
}

fn leaf(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && !value.ends_with(['.', ' '])
        && !value.contains(['/', '\\', ':', '\0'])
}

fn children(path: &Path, limit: usize, budget: &mut Budget) -> Check<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(path).map_err(|_| {
        Failure(
            ScanCoverageStatus::Failed,
            "cache directory enumeration failed",
        )
    })? {
        budget.spend()?;
        if paths.len() == limit {
            return Err(Failure(
                ScanCoverageStatus::BudgetLimited,
                "cache directory enumeration exceeded its entry budget",
            ));
        }
        paths.push(
            entry
                .map_err(|_| {
                    Failure(
                        ScanCoverageStatus::Failed,
                        "cache directory entry could not be read",
                    )
                })?
                .path(),
        );
    }
    paths.sort();
    Ok(paths)
}

fn cache_children(
    root: &Path,
    names: &[&str],
    retained: &Retention,
    paths: &mut Vec<PathBuf>,
) -> Check<()> {
    for name in names {
        if retained
            .siblings
            .iter()
            .any(|keep| keep.eq_ignore_ascii_case(name))
        {
            continue;
        }
        let path = root.join(name);
        match fs::symlink_metadata(&path) {
            Ok(_) => paths.push(path), // Keep unsafe/busy observations; verification refuses them.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => {
                return Err(Failure(
                    ScanCoverageStatus::Failed,
                    "cache child existence could not be determined",
                ));
            }
        }
    }
    Ok(())
}

/// Default product selectors introduced with the 2020.1 user-directory layout.
fn jetbrains_version(name: &str) -> bool {
    let Some(year_start) = name.find(|c: char| c.is_ascii_digit()) else {
        return false;
    };
    let (product, version) = name.split_at(year_start);
    if ![
        "IntelliJIdea",
        "IdeaIC",
        "PyCharm",
        "PyCharmCE",
        "WebStorm",
        "PhpStorm",
        "RubyMine",
        "CLion",
        "Rider",
        "DataGrip",
        "GoLand",
        "RustRover",
        "DataSpell",
        "Aqua",
        "MPS",
        "Writerside",
        "JetBrainsGateway",
        "JetBrainsClient",
    ]
    .contains(&product)
    {
        return false;
    }
    let mut parts = version.split('.');
    let year = parts.next().unwrap_or_default();
    year.len() == 4
        && year.parse::<u16>().is_ok_and(|year| year >= 2020)
        && matches!(parts.next(), Some("1" | "2" | "3"))
        && parts.next().is_none_or(|patch| {
            !patch.is_empty() && patch.len() <= 2 && patch.bytes().all(|b| b.is_ascii_digit())
        })
        && parts.next().is_none()
}

fn resolve(
    roots: &Roots,
    family: &WindowsCacheProfile,
    root: &Path,
    budget: &mut Budget,
    result: &mut WindowsCacheDiscovery,
) -> Check<Vec<PathBuf>> {
    directory(root)?;
    let mut paths = Vec::new();
    match family.layout {
        CacheLayout::Communication { product, leaves } => {
            (roots.communication_registration)(roots, product)?;
            if !json_metadata(&root.join("Preferences"))?.is_object() {
                return Err(Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "invalid communication profile preferences",
                ));
            }
            cache_children(root, leaves, &family.retained, &mut paths)?;
        }
        CacheLayout::JetBrainsVersions { leaves } => {
            for product in children(root, PROFILE_LIMIT, budget)? {
                if !product
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(jetbrains_version)
                {
                    continue;
                }
                match directory(&product) {
                    Ok(()) => cache_children(&product, leaves, &family.retained, &mut paths)?,
                    Err(error) => issue(result, product, error),
                }
            }
        }
        CacheLayout::ShaderLeaf => paths.push(root.to_owned()),
        CacheLayout::Launcher { profiles, leaves } => {
            for name in profiles {
                let profile = root.join(name);
                for web in [&profile, &profile.join("Default")] {
                    match directory(web) {
                        Ok(()) => cache_children(web, leaves, &family.retained, &mut paths)?,
                        Err(Failure(ScanCoverageStatus::Absent, _)) => (),
                        Err(error) => issue(result, web.clone(), error),
                    }
                }
            }
        }
        CacheLayout::Chromium {
            stable_product,
            require_object,
            leaves,
        } => {
            let metadata = json_metadata(&root.join("Local State"))?;
            let profiles = metadata
                .pointer("/profile/info_cache")
                .and_then(serde_json::Value::as_object)
                .ok_or(Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "registered Chromium profiles are unavailable",
                ))?;
            if profiles.len() > PROFILE_LIMIT {
                return Err(Failure(
                    ScanCoverageStatus::BudgetLimited,
                    "registered profile budget exhausted",
                ));
            }
            for (name, registration) in profiles {
                budget.spend()?;
                if !leaf(name) {
                    return Err(Failure(
                        ScanCoverageStatus::OwnershipUnknown,
                        "invalid registered profile path",
                    ));
                }
                let profile = root.join(name);
                let checked = (|| {
                    if stable_product.is_some()
                        && name != "Default"
                        && !name.strip_prefix("Profile ").is_some_and(|number| {
                            !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit())
                        })
                    {
                        return Err(Failure(
                            ScanCoverageStatus::OwnershipUnknown,
                            "unrecognized stable browser profile directory",
                        ));
                    }
                    if require_object && !registration.is_object() {
                        return Err(Failure(
                            ScanCoverageStatus::OwnershipUnknown,
                            "registered Chromium profile metadata is invalid",
                        ));
                    }
                    directory(&profile)?;
                    if !json_metadata(&profile.join("Preferences"))?.is_object() {
                        return Err(Failure(
                            ScanCoverageStatus::OwnershipUnknown,
                            "profile preferences are invalid",
                        ));
                    }
                    cache_children(&profile, leaves, &family.retained, &mut paths)?;
                    if let Some(local_root) = roots.local_chromium_root(family)? {
                        let local_profile = local_root.join(name);
                        match directory(&local_profile) {
                            Ok(()) => cache_children(
                                &local_profile,
                                &["Cache"],
                                &family.retained,
                                &mut paths,
                            )?,
                            Err(Failure(ScanCoverageStatus::Absent, _)) => (),
                            Err(error) => issue(result, local_profile, error),
                        }
                    }
                    Ok(())
                })();
                if let Err(error) = checked {
                    issue(result, profile, error);
                }
            }
        }
        CacheLayout::Firefox { leaves } => {
            let roaming = roots
                .roaming
                .as_ref()
                .ok_or(Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "Firefox roaming profile root unavailable",
                ))?
                .join(family.relative);
            let bytes = read_metadata(&roaming.join("profiles.ini"))?;
            let text = std::str::from_utf8(&bytes).map_err(|_| {
                Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "Firefox profile registry encoding unsupported",
                )
            })?;
            let profiles = firefox_profiles(text)?;
            for (section, failure) in profiles.unavailable {
                result.unavailable.push(WindowsCacheUnavailable {
                    path: roaming.join("profiles.ini"),
                    status: failure.0,
                    detail: format!("Firefox {section}: {}", failure.1),
                });
            }
            for name in profiles.names {
                budget.spend()?;
                let profile = root.join("Profiles").join(&name);
                let checked = (|| {
                    directory(&roaming.join("Profiles").join(&name))?;
                    directory(&profile)?;
                    cache_children(&profile, leaves, &family.retained, &mut paths)
                })();
                if let Err(error) = checked {
                    issue(result, profile, error);
                }
            }
        }
        CacheLayout::Editor {
            installation,
            executable,
            product,
            leaves,
        } => {
            if roots.editor_override {
                return Err(Failure(
                    ScanCoverageStatus::Unsupported,
                    "custom or portable editor user-data layout requires separate verification",
                ));
            }
            directory(&root.join("User"))?;
            if !editor_installed(roots, installation, executable, product) {
                return Err(Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "matching standard editor installation metadata unavailable",
                ));
            }
            cache_children(root, leaves, &family.retained, &mut paths)?;
        }
        CacheLayout::TempEntries => {
            // Also prove the root belongs to the current token before enumerating.
            native_temp_probe(root, false)?;
            paths = children(root, CHILD_LIMIT, budget)?;
        }
        CacheLayout::CoverageOnly(shape) => {
            for path in children(root, CHILD_LIMIT, budget)? {
                if path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| shape.matches(n))
                {
                    budget.spend()?;
                    let refusal = directory(&path).err().unwrap_or(Failure(
                        ScanCoverageStatus::OwnershipUnknown,
                        family.rule_summary,
                    ));
                    issue(result, path, refusal);
                }
            }
        }
    }
    Ok(paths)
}

#[derive(Default)]
struct FirefoxProfiles {
    names: Vec<String>,
    unavailable: Vec<(String, Failure)>,
}

#[derive(Default)]
struct FirefoxProfile {
    section: String,
    path: Option<String>,
    relative: Option<String>,
    ambiguous: bool,
}

fn firefox_profiles(text: &str) -> Check<FirefoxProfiles> {
    let mut sections: Vec<FirefoxProfile> = Vec::new();
    let mut profile = None;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with([';', '#']) {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "invalid Firefox registry section",
                ));
            }
            let name = &line[1..line.len() - 1];
            profile = if name.strip_prefix("Profile").is_some_and(|suffix| {
                !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
            }) {
                if sections.len() == PROFILE_LIMIT {
                    return Err(Failure(
                        ScanCoverageStatus::BudgetLimited,
                        "Firefox registered profile budget exhausted",
                    ));
                }
                if sections.iter().any(|section| section.section == name) {
                    return Err(Failure(
                        ScanCoverageStatus::OwnershipUnknown,
                        "duplicate Firefox registry section",
                    ));
                }
                sections.push(FirefoxProfile {
                    section: name.to_owned(),
                    ..Default::default()
                });
                Some(sections.len() - 1)
            } else {
                None
            };
        } else if let Some(index) = profile {
            let (key, value) = line.split_once('=').ok_or(Failure(
                ScanCoverageStatus::OwnershipUnknown,
                "invalid Firefox profile metadata",
            ))?;
            let slot = match key.trim() {
                "Path" => Some(&mut sections[index].path),
                "IsRelative" => Some(&mut sections[index].relative),
                _ => None,
            };
            if let Some(slot) = slot
                && slot.replace(value.trim().to_owned()).is_some()
            {
                sections[index].ambiguous = true;
            }
        }
    }
    let mut profiles = FirefoxProfiles::default();
    for section in sections {
        let checked = (|| {
            if section.ambiguous {
                return Err(Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "ambiguous Firefox profile metadata",
                ));
            }
            if section.relative.as_deref() != Some("1") {
                return Err(Failure(
                    ScanCoverageStatus::Unsupported,
                    "custom absolute Firefox profiles are not supported",
                ));
            }
            let path = section
                .path
                .ok_or(Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "registered Firefox profile path missing",
                ))?
                .replace('\\', "/");
            let name = path
                .strip_prefix("Profiles/")
                .filter(|name| leaf(name))
                .ok_or(Failure(
                    ScanCoverageStatus::Unsupported,
                    "custom Firefox profile layout is not supported",
                ))?;
            Ok(name.to_owned())
        })();
        match checked {
            Ok(name) => {
                if !profiles
                    .names
                    .iter()
                    .any(|known: &String| known.eq_ignore_ascii_case(&name))
                {
                    profiles.names.push(name);
                }
            }
            Err(error) => profiles.unavailable.push((section.section, error)),
        }
    }
    Ok(profiles)
}

fn editor_installed(roots: &Roots, directory_name: &str, exe: &str, application: &str) -> bool {
    let mut installs: Vec<PathBuf> = roots
        .local
        .iter()
        .map(|root| root.join("Programs").join(directory_name))
        .collect();
    installs.extend(
        roots
            .program_files
            .iter()
            .map(|root| root.join(directory_name)),
    );
    installs.iter().any(|root| {
        directory(root).is_ok()
            && safe_entry(&root.join(exe)).is_ok_and(|entry| entry.is_file)
            && json_metadata(&root.join("resources/app/product.json")).is_ok_and(|json| {
                json.get("applicationName")
                    .and_then(serde_json::Value::as_str)
                    == Some(application)
            })
    })
}

fn retained_name(path: &Path, retained: &Retention) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    retained.names.contains(&name.as_str())
        || retained.product_data.is_some_and(|product| {
            product
                .iter()
                .chain(retained.siblings)
                .any(|protected| protected.eq_ignore_ascii_case(&name))
        })
        || retained
            .prefixes
            .iter()
            .any(|prefix| name.starts_with(prefix))
        || retained
            .suffixes
            .iter()
            .any(|suffix| name.ends_with(suffix))
}

fn verify_tree(
    path: &Path,
    family: &WindowsCacheProfile,
    now: SystemTime,
    budget: &mut Budget,
) -> Check<()> {
    verify_tree_with_probe(path, family, now, budget, &SystemPathReparseProbe)
}

fn verify_tree_with_probe(
    path: &Path,
    family: &WindowsCacheProfile,
    now: SystemTime,
    budget: &mut Budget,
    probe: &dyn crate::filesystem::PathReparseProbe,
) -> Check<()> {
    safe_ancestors(path)?;
    if !matches!(family.owner, OwnerProof::TempEntry { .. }) && !safe_entry(path)?.is_dir {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "application cache child is not a directory",
        ));
    }
    let mut pending = vec![(path.to_path_buf(), 0)];
    while let Some((current, depth)) = pending.pop() {
        budget.spend()?;
        if depth > 64 {
            return Err(Failure(
                ScanCoverageStatus::BudgetLimited,
                "cache verification depth budget exhausted",
            ));
        }
        let entry = safe_entry_with_probe(&current, probe)?;
        if retained_name(&current, &family.retained) {
            return Err(Failure(
                ScanCoverageStatus::Protected,
                "entry contains persistent, repository or secret material",
            ));
        }
        if let OwnerProof::TempEntry { minimum_age } = family.owner {
            if entry
                .modified
                .and_then(|modified| now.duration_since(modified).ok())
                .is_none_or(|age| age < minimum_age)
            {
                return Err(Failure(
                    ScanCoverageStatus::Skipped,
                    "temporary entry or descendant is recent or has unknown age",
                ));
            }
            native_temp_probe(&current, true)?;
        }
        if entry.is_dir {
            pending.extend(
                children(&current, CHILD_LIMIT, budget)?
                    .into_iter()
                    .map(|child| (child, depth + 1)),
            );
        }
    }
    Ok(())
}

/// Closed callers supply executable basenames only; snapshot failure is never idle.
pub(crate) fn owner_state(names: &[&str]) -> OwnerState {
    process_activity(names, &[])
}

fn process_activity(names: &[&str], ambiguous: &[&str]) -> OwnerState {
    #[cfg(test)]
    if let Some(state) = TEST_OWNER_STATE.with(|value| value.get()) {
        return state;
    }
    if names.is_empty()
        || names
            .iter()
            .any(|name| !leaf(name) || !name.to_ascii_lowercase().ends_with(".exe"))
    {
        return OwnerState::Unknown;
    }
    native_owner_state(names, ambiguous)
}

#[cfg(test)]
thread_local! { static TEST_OWNER_STATE: std::cell::Cell<Option<OwnerState>> = const { std::cell::Cell::new(None) }; }

#[cfg(all(test, windows))]
thread_local! {
    static TEST_EXPECTED_OWNER_SID: std::cell::RefCell<Option<Vec<u32>>> =
        const { std::cell::RefCell::new(None) };
}

fn cache_clock() -> SystemTime {
    #[cfg(all(test, windows))]
    if let Some(now) = TEST_CACHE_CLOCK.with(|clock| clock.get()) {
        return now;
    }
    SystemTime::now()
}

#[cfg(all(test, windows))]
thread_local! { static TEST_CACHE_CLOCK: std::cell::Cell<Option<SystemTime>> = const { std::cell::Cell::new(None) }; }

/// Used only by an isolated test subprocess, whose lifetime bounds the override.
#[cfg(all(test, windows))]
pub(crate) fn set_fixture_cache_clock(now: SystemTime) {
    TEST_CACHE_CLOCK.with(|clock| clock.set(Some(now)));
}

/// Test-only observation seam; root, profile, path, content and executor checks remain real.
#[cfg(test)]
pub(crate) fn with_owner_state_for_test<T>(state: OwnerState, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<OwnerState>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_OWNER_STATE.with(|value| value.set(self.0));
        }
    }
    let _restore = Restore(TEST_OWNER_STATE.with(|value| value.replace(Some(state))));
    f()
}

/// Replaces only the expected SID argument to EqualSid. GetKernelObjectSecurity still runs.
#[cfg(all(test, windows))]
fn with_expected_owner_sid_for_test<T>(sid: &[u8], f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Vec<u32>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_EXPECTED_OWNER_SID.with(|value| {
                value.replace(self.0.take());
            });
        }
    }
    let mut words = vec![0u32; sid.len().div_ceil(std::mem::size_of::<u32>())];
    if !sid.is_empty() {
        // SAFETY: `words` covers at least `sid.len()` bytes; the buffers do not overlap.
        unsafe {
            std::ptr::copy_nonoverlapping(sid.as_ptr(), words.as_mut_ptr().cast(), sid.len());
        }
    }
    let _restore = Restore(TEST_EXPECTED_OWNER_SID.with(|value| value.replace(Some(words))));
    f()
}

#[cfg(not(windows))]
fn native_owner_state(_names: &[&str], _ambiguous: &[&str]) -> OwnerState {
    OwnerState::Unknown
}

#[cfg(windows)]
fn native_owner_state(names: &[&str], ambiguous: &[&str]) -> OwnerState {
    use windows_sys::Win32::{
        Foundation::{ERROR_NO_MORE_FILES, GetLastError},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
    };
    // SAFETY: read-only snapshot; Handle owns exactly the returned handle.
    let Some(snapshot) =
        NativeHandle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })
    else {
        return OwnerState::Unknown;
    };
    // SAFETY: sized zeroed PROCESSENTRY32W is the documented API input.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: snapshot and entry remain valid throughout enumeration.
    if unsafe { Process32FirstW(snapshot.0, &mut entry) } == 0 {
        return OwnerState::Unknown;
    }
    let mut state = OwnerState::Idle;
    for _ in 0..32_768 {
        let end = entry
            .szExeFile
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(entry.szExeFile.len());
        let Ok(name) = String::from_utf16(&entry.szExeFile[..end]) else {
            return OwnerState::Unknown;
        };
        if name.is_empty() {
            return OwnerState::Unknown;
        }
        if names
            .iter()
            .any(|expected| name.eq_ignore_ascii_case(expected))
        {
            return OwnerState::Busy;
        }
        if ambiguous
            .iter()
            .any(|expected| name.eq_ignore_ascii_case(expected))
        {
            state = OwnerState::Unknown;
        }
        // SAFETY: snapshot and sized output buffer remain valid; terminal error is checked.
        if unsafe { Process32NextW(snapshot.0, &mut entry) } == 0 {
            // SAFETY: reads this thread's immediately preceding Win32 error.
            return if unsafe { GetLastError() } == ERROR_NO_MORE_FILES {
                state
            } else {
                OwnerState::Unknown
            };
        }
    }
    OwnerState::Unknown
}

#[cfg(windows)]
struct NativeHandle(windows_sys::Win32::Foundation::HANDLE);
#[cfg(windows)]
impl NativeHandle {
    fn new(handle: windows_sys::Win32::Foundation::HANDLE) -> Option<Self> {
        (!handle.is_null() && handle != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE)
            .then_some(Self(handle))
    }
}
#[cfg(windows)]
impl Drop for NativeHandle {
    fn drop(&mut self) {
        // SAFETY: the constructor accepted one owned non-null, non-invalid handle.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(not(windows))]
fn native_temp_probe(_path: &Path, _exclusive: bool) -> Check<()> {
    Err(Failure(
        ScanCoverageStatus::Unsupported,
        "Windows temporary ownership proof unavailable",
    ))
}

#[cfg(windows)]
fn native_temp_probe(path: &Path, exclusive: bool) -> Check<()> {
    use std::{
        os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        },
        ptr,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, GENERIC_READ},
        Security::{
            EqualSid, GetKernelObjectSecurity, GetSecurityDescriptorOwner, GetTokenInformation,
            IsValidSid, OWNER_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let file = fs::OpenOptions::new().read(true).access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES | if exclusive { GENERIC_READ } else { 0 }).share_mode(if exclusive { 0 } else { FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE }).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path).map_err(|error| Failure(if matches!(error.raw_os_error(), Some(code) if code == ERROR_SHARING_VIOLATION as i32 || code == ERROR_LOCK_VIOLATION as i32) { ScanCoverageStatus::Busy } else { ScanCoverageStatus::OwnershipUnknown }, "temporary entry is locked or cannot be inspected exclusively"))?;
    let metadata = file.metadata().map_err(|_| {
        Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "temporary open-handle metadata unavailable",
        )
    })?;
    if metadata.file_attributes()
        & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
        != 0
    {
        return Err(Failure(
            ScanCoverageStatus::Protected,
            "temporary entry became a reparse point",
        ));
    }
    let mut token = ptr::null_mut();
    // SAFETY: valid process pseudo-handle and writable output; read-only token query.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "current-user token unavailable",
        ));
    }
    let token = NativeHandle::new(token).ok_or(Failure(
        ScanCoverageStatus::OwnershipUnknown,
        "current-user token unavailable",
    ))?;
    let mut length = 0;
    // SAFETY: null buffer with zero length asks for required byte count.
    unsafe {
        GetTokenInformation(token.0, TokenUser, ptr::null_mut(), 0, &mut length);
    }
    if length < std::mem::size_of::<TOKEN_USER>() as u32 || length > 65536 {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "current-user SID size unavailable",
        ));
    }
    let mut user = vec![0usize; (length as usize).div_ceil(std::mem::size_of::<usize>())];
    // SAFETY: usize storage is aligned and has at least length bytes.
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            user.as_mut_ptr().cast(),
            length,
            &mut length,
        )
    } == 0
    {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "current-user SID unavailable",
        ));
    }
    let mut security_length = 0;
    // SAFETY: live no-follow file handle, null buffer requests required descriptor size.
    unsafe {
        GetKernelObjectSecurity(
            file.as_raw_handle(),
            OWNER_SECURITY_INFORMATION,
            ptr::null_mut(),
            0,
            &mut security_length,
        );
    }
    if security_length == 0 || security_length > 65536 {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "temporary owner descriptor unavailable",
        ));
    }
    let mut security =
        vec![0usize; (security_length as usize).div_ceil(std::mem::size_of::<usize>())];
    let mut owner = ptr::null_mut();
    let mut defaulted = 0;
    // Exclusive entry proof may substitute a test expected SID. The non-exclusive
    // root probe still uses the process token so a current-user Temp root can be
    // listed. GetKernelObjectSecurity and EqualSid still run in both cases.
    #[cfg(test)]
    let test_expected_sid = if exclusive {
        TEST_EXPECTED_OWNER_SID.with(|value| value.borrow().clone())
    } else {
        None
    };
    // SAFETY: descriptor output is aligned/bounded; returned SID pointers stay within
    // live buffers until comparison. Never dereference an unsuccessful API result.
    let same_owner = unsafe {
        GetKernelObjectSecurity(
            file.as_raw_handle(),
            OWNER_SECURITY_INFORMATION,
            security.as_mut_ptr().cast(),
            security_length,
            &mut security_length,
        ) != 0
            && GetSecurityDescriptorOwner(security.as_mut_ptr().cast(), &mut owner, &mut defaulted)
                != 0
            && !owner.is_null()
            && IsValidSid(owner) != 0
            && {
                let sid = {
                    #[cfg(test)]
                    if let Some(expected) = test_expected_sid.as_ref() {
                        expected.as_ptr().cast::<core::ffi::c_void>().cast_mut()
                    } else {
                        (*(user.as_ptr().cast::<TOKEN_USER>())).User.Sid
                    }
                    #[cfg(not(test))]
                    {
                        (*(user.as_ptr().cast::<TOKEN_USER>())).User.Sid
                    }
                };
                !sid.is_null() && IsValidSid(sid) != 0 && EqualSid(owner, sid) != 0
            }
    };
    if !same_owner {
        return Err(Failure(
            ScanCoverageStatus::OwnershipUnknown,
            "temporary entry is not proven owned by the current user",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::tempdir;
    use tempfile::TempDir;

    fn profile(id: &str) -> &'static WindowsCacheProfile {
        crate::rules::windows_cache_family(id).unwrap()
    }
    #[test]
    fn jetbrains_review_exposes_only_the_cache_and_index_of_each_recognized_version() {
        let (_temporary, roots) = fixture();
        let vendor = roots.local.as_ref().unwrap().join("JetBrains");
        for product in [
            "IntelliJIdea2025.2",
            "PyCharmCE2024.3",
            "IntelliJIdea2025.2.backup",
            "Anything2025.2",
        ] {
            for leaf in [
                "caches",
                "index",
                "LocalHistory",
                "options",
                "plugins",
                "log",
            ] {
                file(&vendor.join(product).join(leaf).join("sentinel"), leaf);
            }
        }
        let family = profile("windows.jetbrains.ide_cache");
        let result = discover(&roots, family, OwnerState::Idle, None);
        let expected: Vec<_> = ["IntelliJIdea2025.2", "PyCharmCE2024.3"]
            .into_iter()
            .flat_map(|product| ["caches", "index"].map(|leaf| vendor.join(product).join(leaf)))
            .collect();
        assert_eq!(result.candidates, expected);
        assert!(result.unavailable.is_empty());
        assert!(!family.selected_by_default);
        for (activity, status) in [
            (OwnerState::Busy, ScanCoverageStatus::Busy),
            (OwnerState::Unknown, ScanCoverageStatus::OwnershipUnknown),
        ] {
            let result = discover(&roots, family, activity, None);
            assert!(result.candidates.is_empty());
            assert_eq!(result.unavailable.len(), 1);
            assert_eq!(result.unavailable[0].status, status);
            assert_eq!(result.unavailable[0].path, vendor);
        }
        for name in [
            "idea64.exe",
            "idea.exe",
            "pycharm.exe",
            "gateway64.exe",
            "jetbrains_client64.exe",
            "rustrover64.exe",
            "fleet.exe",
        ] {
            assert!(owner_names(family).contains(&name), "{name}");
        }
    }

    fn owner_names(profile: &WindowsCacheProfile) -> &[&str] {
        match profile.owner {
            OwnerProof::Processes { names, .. } => names,
            _ => panic!("expected a process-owned profile"),
        }
    }

    #[test]
    fn only_registered_communication_profiles_offer_web_cache_leaves() {
        let (_temp, mut roots) = fixture();
        // The package/installer catalogue is independent of the cache directory.
        roots.communication_registration = |roots, product| {
            let marker = roots
                .app_data(AppData::Local)?
                .join("test-catalogue")
                .join(product.name());
            let bytes = read_metadata(&marker)?;
            (bytes == b"registered")
                .then(|| "reviewed-installation".into())
                .ok_or(Failure(
                    ScanCoverageStatus::OwnershipUnknown,
                    "unverified fixture registration",
                ))
        };
        for (id, subdir) in [
            ("windows.discord.webcache", "discord"),
            ("windows.slack.webcache", "Slack"),
            (
                "windows.teams.webcache",
                "Packages/MSTeams_8wekyb3d8bbwe/LocalCache/Microsoft/MSTeams/EBWebView/WV2Profile_tfw",
            ),
            (
                "windows.zoom.webcache",
                "Zoom/data/WebviewCacheX64/EBWebView/Default",
            ),
            ("windows.vesktop.webcache", "vesktop/sessionData"),
        ] {
            let f = profile(id);
            let base = if id == "windows.teams.webcache" {
                roots.local.as_ref().unwrap()
            } else {
                roots.roaming.as_ref().unwrap()
            };
            let dir = base.join(subdir);
            file(&dir.join("Preferences"), "{}");
            for leaf in [
                "Cache",
                "Code Cache",
                "GPUCache",
                "IndexedDB",
                "Local Storage",
                "Login Data",
                "Chat",
                "Settings",
            ] {
                file(&dir.join(leaf).join("sentinel"), "preserve");
            }
            let no_registration = discover(&roots, f, OwnerState::Idle, None);
            assert!(no_registration.candidates.is_empty());
            assert!(!f.selected_by_default);
            let product = match f.layout {
                CacheLayout::Communication { product, .. } => product,
                _ => panic!("wrong layout"),
            };
            let registration = roots
                .local
                .as_ref()
                .unwrap()
                .join("test-catalogue")
                .join(product.name());
            file(&registration, "registered");
            let expected = ["Cache", "Code Cache", "GPUCache"].map(|leaf| dir.join(leaf));
            let idle = discover(&roots, f, OwnerState::Idle, None);
            assert!(idle.unavailable.is_empty(), "{id}: {:?}", idle.unavailable);
            assert_eq!(idle.candidates.len(), 3);
            for path in &expected {
                assert!(idle.candidates.contains(path));
            }
            for (state, reason) in [
                (OwnerState::Busy, ScanCoverageStatus::Busy),
                (OwnerState::Unknown, ScanCoverageStatus::OwnershipUnknown),
            ] {
                let report = discover(&roots, f, state, None);
                assert!(report.candidates.is_empty());
                assert!(report.unavailable.iter().any(|u| u.status == reason));
            }
            file(&registration, "damaged");
            assert!(
                discover(&roots, f, OwnerState::Idle, None)
                    .candidates
                    .is_empty()
            );
            file(&registration, "registered");
            file(&dir.join("Preferences"), "[]");
            assert!(
                discover(&roots, f, OwnerState::Idle, None)
                    .candidates
                    .is_empty()
            );
        }
        let spotify = roots.roaming.as_ref().unwrap().join("Spotify/Storage");
        file(&spotify.join("offline-track"), "keep");
        file(&spotify.join("Cache/payload"), "keep");
        for family in super::super::definitions::cache_profiles::WINDOWS_CACHE_RULES {
            assert!(
                discover(&roots, family, OwnerState::Idle, None)
                    .candidates
                    .iter()
                    .all(|p| !path_is_within(&spotify, p) && !path_is_within(p, &spotify))
            );
        }
        assert_eq!(fs::read(spotify.join("offline-track")).unwrap(), b"keep");
    }

    fn fixture() -> (TempDir, Roots) {
        let directory = tempdir().unwrap();
        let roots = Roots {
            communication_registration,
            local: Some(directory.path().join("Local")),
            local_low: Some(directory.path().join("LocalLow")),
            roaming: Some(directory.path().join("Roaming")),
            program_files: vec![],
            temp_override: None,
            editor_override: false,
        };
        (directory, roots)
    }
    fn file(path: &Path, contents: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    fn chromium(roots: &Roots, family: &WindowsCacheProfile) -> PathBuf {
        let root = roots.root(family).unwrap();
        file(
            &root.join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{},"Profile 1":{}}}}"#,
        );
        for profile in ["Default", "Profile 1"] {
            file(&root.join(profile).join("Preferences"), "{}");
            for cache in ["Cache", "Code Cache", "GPUCache"] {
                file(&root.join(profile).join(cache).join("payload"), "cached");
            }
            for retained in [
                "Cookies",
                "Login Data",
                "History",
                "IndexedDB/db",
                "Local Storage/db",
                "Service Worker/db",
            ] {
                file(&root.join(profile).join(retained), "keep");
            }
        }
        file(&root.join("Unregistered/Cache/payload"), "keep");
        root
    }

    #[test]
    fn developer_cache_names_are_coverage_only_for_every_process_state() {
        for (id, relative, child, sentinel) in [
            (
                "windows.node_gyp.headers",
                "node-gyp/Cache",
                "22.14.0",
                ".npmrc",
            ),
            (
                "windows.electron.downloads",
                "electron/Cache",
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "settings.json",
            ),
            (
                "windows.tsserver.typings",
                "Microsoft/TypeScript",
                "5.9",
                "tsconfig.json",
            ),
            (
                "windows.pyinstaller.bincache",
                "pyinstaller",
                "bincache01py31264bit",
                "app.spec",
            ),
        ] {
            let (_directory, roots) = fixture();
            let family = profile(id);
            let root = roots.local.as_ref().unwrap().join(relative);
            let cache = root.join(child);
            file(&root.join(sentinel), "keep");
            file(&root.join("unrelated/payload"), "unrelated");
            let unrelated = discover(&roots, family, OwnerState::Idle, None);
            assert!(
                unrelated.candidates.is_empty() && unrelated.unavailable.is_empty(),
                "{id}"
            );
            file(&cache.join("payload"), "cache");
            for activity in [OwnerState::Busy, OwnerState::Unknown, OwnerState::Idle] {
                let found = discover(&roots, family, activity, None);
                assert!(found.candidates.is_empty(), "{id} {activity:?}");
                assert_eq!(found.unavailable.len(), 1, "{id} {activity:?}");
                assert_eq!(
                    found.unavailable[0].status,
                    ScanCoverageStatus::OwnershipUnknown
                );
                assert_eq!(found.unavailable[0].path, cache);
            }
            assert_eq!(fs::read(root.join(sentinel)).unwrap(), b"keep");
            assert_eq!(fs::read(cache.join("payload")).unwrap(), b"cache");
        }
    }

    #[test]
    fn launcher_profiles_preserve_state_and_skip_running_or_unknown_owners() {
        for (id, profiles) in [
            ("windows.steam.webcache", &["htmlcache"][..]),
            (
                "windows.epic.webcache",
                &["webcache", "webcache_4147", "webcache_4430"][..],
            ),
        ] {
            let (_directory, mut roots) = fixture();
            let family = profile(id);
            let root = roots.root(family).unwrap();
            let mut expected = Vec::new();
            for profile_name in profiles {
                let web = root.join(profile_name);
                for name in [
                    "Cookies",
                    "Local Storage/data",
                    "GPUCache/code",
                    "Preferences",
                    "Cache/cached",
                ] {
                    file(&web.join(name), "fixture");
                }
                expected.push(web.join("Cache"));
                file(&web.join("Default/Code Cache/js/blob"), "compiled");
                file(&web.join("Default/Network/Cookies"), "private");
                expected.push(web.join("Default/Code Cache"));
            }
            file(&root.join("webcache_personal/Cache/cached"), "keep");
            for (state, status) in [
                (OwnerState::Busy, ScanCoverageStatus::Busy),
                (OwnerState::Unknown, ScanCoverageStatus::OwnershipUnknown),
            ] {
                let found = discover(&roots, family, state, None);
                assert_eq!(found.candidates, expected);
                assert_eq!(found.unavailable.len(), expected.len());
                assert!(found.unavailable.iter().all(|issue| issue.status == status));
            }
            let found = discover(&roots, family, OwnerState::Idle, None);
            assert_eq!(found.candidates, expected);
            assert!(found.unavailable.is_empty());
            roots.program_files.push(roots.local.clone().unwrap());
            let refused = discover(&roots, family, OwnerState::Idle, None);
            assert!(refused.candidates.is_empty());
            assert_eq!(refused.unavailable[0].status, ScanCoverageStatus::Protected);
        }
    }

    #[test]
    fn registered_chromium_profiles_only_and_persistent_sentinels_survive() {
        for family in [
            profile("windows.chrome.cache"),
            profile("windows.edge.cache"),
        ] {
            let (_directory, roots) = fixture();
            let root = chromium(&roots, family);
            let result = discover(&roots, family, OwnerState::Idle, None);
            assert_eq!(result.candidates.len(), 6);
            assert!(result.unavailable.is_empty(), "{:?}", result.unavailable);
            assert!(!result.candidates.contains(&root));
            assert!(
                !result
                    .candidates
                    .iter()
                    .any(|path| path.starts_with(root.join("Unregistered")))
            );
            assert_eq!(
                fs::read_to_string(root.join("Default/Login Data")).unwrap(),
                "keep"
            );
            assert_eq!(
                fs::read_to_string(root.join("Default/Service Worker/db")).unwrap(),
                "keep"
            );
        }
    }

    #[test]
    fn stable_browser_profiles_require_the_product_registration_and_exact_cache_leaves() {
        for (id, relative, exe, roaming) in [
            (
                "windows.brave.cache",
                "BraveSoftware/Brave-Browser/User Data",
                "brave.exe",
                false,
            ),
            (
                "windows.vivaldi.cache",
                "Vivaldi/User Data",
                "vivaldi.exe",
                false,
            ),
            (
                "windows.opera.cache",
                "Opera Software/Opera Stable",
                "opera.exe",
                true,
            ),
            (
                "windows.opera_gx.cache",
                "Opera Software/Opera GX Stable",
                "opera.exe",
                true,
            ),
        ] {
            let (_temp, roots) = fixture();
            let family = profile(id);
            let cache = roots.local.as_ref().unwrap().join(relative);
            let data = if roaming {
                roots.roaming.as_ref().unwrap().join(relative)
            } else {
                cache.clone()
            };
            assert_eq!(roots.root(family).unwrap(), data);
            assert_eq!(owner_names(family), &[exe]);
            assert!(!family.selected_by_default);
            for root in [&cache, &data, &cache.with_file_name("Portable")] {
                for name in ["Default", "Unregistered"] {
                    for dir in ["Cache", "Code Cache", "GPUCache", "Session Storage"] {
                        file(&root.join(name).join(dir).join("data"), "bytes");
                    }
                }
            }
            file(&data.join("Default/Preferences"), "{}");
            file(
                &data.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":{}}}}"#,
            );
            let idle = discover(&roots, family, OwnerState::Idle, None);
            let mut expected = vec![cache.join("Default/Cache"), data.join("Default/Code Cache")];
            let mut candidates = idle.candidates;
            candidates.sort();
            expected.sort();
            assert_eq!(candidates, expected);
            for (state, status) in [
                (OwnerState::Busy, ScanCoverageStatus::Busy),
                (OwnerState::Unknown, ScanCoverageStatus::OwnershipUnknown),
            ] {
                let refused = discover(&roots, family, state, None);
                assert!(refused.candidates.is_empty());
                assert_eq!(refused.unavailable[0].status, status);
            }
            file(
                &data.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":false}}}"#,
            );
            assert!(
                discover(&roots, family, OwnerState::Idle, None)
                    .candidates
                    .is_empty()
            );
            file(
                &data.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":{}}}}"#,
            );
            let product_file = match id {
                "windows.brave.cache" => "BraveWallet",
                "windows.vivaldi.cache" => "Contacts",
                "windows.opera.cache" => "BookmarksExtras",
                _ => "GX Settings",
            };
            for protected in [
                product_file,
                "Sessions",
                "Session Storage",
                "Secure Preferences",
            ] {
                let nested = cache.join("Default/Cache/inner").join(protected);
                file(&nested, "retained");
                let guarded = discover(&roots, family, OwnerState::Idle, None);
                assert!(
                    guarded
                        .unavailable
                        .iter()
                        .any(|issue| issue.path == cache.join("Default/Cache")
                            && issue.status == ScanCoverageStatus::Protected),
                    "{id} {protected}"
                );
                std::fs::remove_file(nested).unwrap();
            }
            for fake in ["Sessions", "../Default", "Default.", "D:/outside"] {
                let fake_state = serde_json::json!({"profile": {"info_cache": {fake: {}}}});
                file(&data.join("Local State"), &fake_state.to_string());
                // A protected profile sibling with convincing metadata still cannot be a profile.
                file(&data.join("Sessions/Preferences"), "{}");
                file(&cache.join("Sessions/Cache/payload"), "must survive");
                assert!(
                    discover(&roots, family, OwnerState::Idle, None)
                        .candidates
                        .is_empty(),
                    "{id} {fake}"
                );
            }
            file(
                &data.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":{}}}}"#,
            );
            file(&data.join("Default/Preferences"), "null");
            assert!(
                discover(&roots, family, OwnerState::Idle, None)
                    .candidates
                    .is_empty()
            );
        }
    }

    #[test]
    fn chromium_preview_channels_require_registered_profiles_exact_leaves_and_idle_owner() {
        for (family, relative, owner) in [
            (
                profile("windows.chrome_beta.cache"),
                "Google/Chrome Beta",
                "chrome.exe",
            ),
            (
                profile("windows.chrome_canary.cache"),
                "Google/Chrome SxS",
                "chrome.exe",
            ),
            (
                profile("windows.edge_beta.cache"),
                "Microsoft/Edge Beta",
                "msedge.exe",
            ),
            (
                profile("windows.edge_dev.cache"),
                "Microsoft/Edge Dev",
                "msedge.exe",
            ),
        ] {
            let (_directory, roots) = fixture();
            let root = chromium(&roots, family);
            assert_eq!(
                root,
                roots
                    .local
                    .as_ref()
                    .unwrap()
                    .join(relative)
                    .join("User Data")
            );
            assert_eq!(owner_names(family), &[owner]);
            for sentinel in [
                "Bookmarks",
                "Sessions/Session_1",
                "Extensions/a/manifest.json",
                "Service Worker/CacheStorage/offline",
                "ShaderCache/data",
                "AI/session",
            ] {
                file(&root.join("Default").join(sentinel), "keep");
            }
            let expected = [
                "Default/Cache",
                "Default/Code Cache",
                "Profile 1/Cache",
                "Profile 1/Code Cache",
            ]
            .map(|relative| root.join(relative));
            let idle = discover(&roots, family, OwnerState::Idle, None);
            assert_eq!(idle.candidates, expected);
            assert!(idle.unavailable.is_empty());
            for (activity, status) in [
                (OwnerState::Busy, ScanCoverageStatus::Busy),
                (OwnerState::Unknown, ScanCoverageStatus::OwnershipUnknown),
            ] {
                let refused = discover(&roots, family, activity, None);
                assert!(refused.candidates.is_empty());
                assert_eq!(refused.unavailable.len(), 1);
                assert_eq!(refused.unavailable[0].status, status);
                assert!(refused.unavailable[0].detail.contains("rescan"));
            }
            file(&root.join("Profile 1/Preferences"), "null");
            let partial = discover(&roots, family, OwnerState::Idle, None);
            assert_eq!(partial.candidates, expected[..2]);
            assert_eq!(
                partial.unavailable[0].status,
                ScanCoverageStatus::OwnershipUnknown
            );
            file(&root.join("Profile 1/Preferences"), "{}");
            file(
                &root.join("Local State"),
                r#"{"profile":{"info_cache":{"Default":null,"Profile 1":{}}}}"#,
            );
            let corrupt_registration = discover(&roots, family, OwnerState::Idle, None);
            assert_eq!(corrupt_registration.candidates, expected[2..]);
            assert_eq!(corrupt_registration.unavailable.len(), 1);
            assert_eq!(
                corrupt_registration.unavailable[0].path,
                root.join("Default")
            );
            assert_eq!(
                corrupt_registration.unavailable[0].status,
                ScanCoverageStatus::OwnershipUnknown
            );
            file(
                &root.join("Local State"),
                r#"{"profile":{"info_cache":{"../outside":{}}}}"#,
            );
            let malformed = discover(&roots, family, OwnerState::Idle, None);
            assert!(malformed.candidates.is_empty());
            assert_eq!(
                malformed.unavailable[0].status,
                ScanCoverageStatus::OwnershipUnknown
            );
        }
    }

    #[test]
    fn busy_and_unknown_are_visible_and_profile_failure_does_not_hide_healthy_profile() {
        let (_directory, roots) = fixture();
        let root = chromium(&roots, profile("windows.chrome.cache"));
        for (state, expected) in [
            (OwnerState::Busy, ScanCoverageStatus::Busy),
            (OwnerState::Unknown, ScanCoverageStatus::OwnershipUnknown),
        ] {
            let result = discover(&roots, profile("windows.chrome.cache"), state, None);
            assert_eq!(result.candidates.len(), 6);
            assert_eq!(result.unavailable.len(), 6);
            assert!(
                result
                    .unavailable
                    .iter()
                    .all(|issue| issue.status == expected)
            );
        }
        file(&root.join("Profile 1/Preferences"), "invalid");
        let result = discover(
            &roots,
            profile("windows.chrome.cache"),
            OwnerState::Idle,
            None,
        );
        assert_eq!(result.candidates.len(), 3);
        assert_eq!(result.unavailable[0].path, root.join("Profile 1"));
        assert!(
            discover(
                &roots,
                profile("windows.chrome.cache"),
                OwnerState::Idle,
                Some(&root.join("Default/History"))
            )
            .candidates
            .is_empty()
        );
    }

    #[test]
    fn profile_path_traversal_foreign_names_and_oversized_metadata_fail_closed() {
        let (_directory, roots) = fixture();
        let root = chromium(&roots, profile("windows.chrome.cache"));
        for contents in [
            r#"{"profile":{"info_cache":{"../foreign":{}}}}"#,
            r#"{"profile":{"info_cache":{"C:\\foreign":{}}}}"#,
            "{}",
        ] {
            file(&root.join("Local State"), contents);
            let result = discover(
                &roots,
                profile("windows.chrome.cache"),
                OwnerState::Idle,
                None,
            );
            assert!(result.candidates.is_empty());
            assert_eq!(
                result.unavailable[0].status,
                ScanCoverageStatus::OwnershipUnknown
            );
        }
        file(
            &root.join("Local State"),
            &" ".repeat(METADATA_LIMIT as usize + 1),
        );
        assert!(
            discover(
                &roots,
                profile("windows.chrome.cache"),
                OwnerState::Idle,
                None
            )
            .candidates
            .is_empty()
        );
    }

    #[test]
    fn firefox_registration_and_local_roaming_separation_are_required() {
        let (_directory, roots) = fixture();
        let root = roots.root(profile("windows.firefox.cache")).unwrap();
        let roaming = roots.roaming.as_ref().unwrap().join("Mozilla/Firefox");
        file(
            &roaming.join("profiles.ini"),
            "[General]\nStartWithLastProfile=1\n[Profile0]\nName=default\nIsRelative=1\nPath=Profiles/abc.default\n",
        );
        file(&roaming.join("Profiles/abc.default/places.sqlite"), "keep");
        file(
            &root.join("Profiles/abc.default/cache2/entries/payload"),
            "cache",
        );
        file(
            &root.join("Profiles/foreign/cache2/entries/payload"),
            "keep",
        );
        let result = discover(
            &roots,
            profile("windows.firefox.cache"),
            OwnerState::Idle,
            None,
        );
        assert_eq!(
            result.candidates,
            vec![root.join("Profiles/abc.default/cache2")]
        );
        assert!(result.unavailable.is_empty(), "{:?}", result.unavailable);
        assert_eq!(
            fs::read_to_string(roaming.join("Profiles/abc.default/places.sqlite")).unwrap(),
            "keep"
        );
        for text in [
            "[Profile0]\nIsRelative=0\nPath=C:/foreign\n",
            "[Profile0]\nIsRelative=1\nPath=Profiles/../foreign\n",
            "[Profile0]\nIsRelative=1\nPath=Profiles/a\nPath=Profiles/b\n",
        ] {
            let parsed = firefox_profiles(text).expect("independent profile failure");
            assert!(parsed.names.is_empty());
            assert_eq!(parsed.unavailable.len(), 1);
        }
        assert!(firefox_profiles("[Profile0\nPath=Profiles/a").is_err());
        let mixed = "[Profile0]\nIsRelative=1\nPath=Profiles/abc.default\n[Profile1]\nIsRelative=0\nPath=C:/foreign\n[Profile2]\nIsRelative=1\nPath=Profiles/a\nPath=Profiles/b\n";
        file(&roaming.join("profiles.ini"), mixed);
        let result = discover(
            &roots,
            profile("windows.firefox.cache"),
            OwnerState::Idle,
            None,
        );
        assert_eq!(
            result.candidates,
            vec![root.join("Profiles/abc.default/cache2")]
        );
        assert_eq!(result.unavailable.len(), 2);
        assert!(
            result
                .unavailable
                .iter()
                .all(|issue| issue.path == roaming.join("profiles.ini"))
        );
        assert!(
            result
                .unavailable
                .iter()
                .any(|issue| issue.detail.contains("Profile1")
                    && issue.status == ScanCoverageStatus::Unsupported)
        );
        assert!(
            result
                .unavailable
                .iter()
                .any(|issue| issue.detail.contains("Profile2")
                    && issue.status == ScanCoverageStatus::OwnershipUnknown)
        );
    }

    #[test]
    fn editors_require_matching_installation_and_keep_user_agent_state() {
        for (family, directory_name, exe, application) in [
            (
                profile("windows.vscode.cache"),
                "Microsoft VS Code",
                "Code.exe",
                "code",
            ),
            (
                profile("windows.cursor.cache"),
                "cursor",
                "Cursor.exe",
                "cursor",
            ),
        ] {
            let (_directory, mut roots) = fixture();
            let root = roots.root(family).unwrap();
            for retained in [
                "User/globalStorage/state.vscdb",
                "User/workspaceStorage/session",
                "Backups/backup",
                "extensions/manifest",
            ] {
                file(&root.join(retained), "keep");
            }
            for cache in ["Cache", "Code Cache", "GPUCache", "CachedData"] {
                file(&root.join(cache).join("payload"), "cache");
            }
            let unproven = discover(&roots, family, OwnerState::Idle, None);
            assert!(unproven.candidates.is_empty());
            assert_eq!(
                unproven.unavailable[0].status,
                ScanCoverageStatus::OwnershipUnknown
            );
            let install = roots
                .local
                .as_ref()
                .unwrap()
                .join("Programs")
                .join(directory_name);
            file(&install.join(exe), "fixture executable marker; never run");
            file(
                &install.join("resources/app/product.json"),
                &format!("{{\"applicationName\":\"{application}\"}}"),
            );
            let result = discover(&roots, family, OwnerState::Idle, None);
            assert_eq!(result.candidates.len(), 4);
            assert!(result.unavailable.is_empty(), "{:?}", result.unavailable);
            assert_eq!(
                fs::read_to_string(root.join("User/workspaceStorage/session")).unwrap(),
                "keep"
            );
            roots.editor_override = true;
            assert_eq!(
                discover(&roots, family, OwnerState::Idle, None).unavailable[0].status,
                ScanCoverageStatus::Unsupported
            );
        }
    }

    #[test]
    fn tree_preserves_secrets_and_reports_budget_exhaustion() {
        let directory = tempdir().unwrap();
        for name in [
            ".git/config",
            ".GIT/config",
            ".env.local",
            ".ENV.local",
            ".npmrc",
            ".pypirc",
            ".netrc",
            "private.PFX",
            "private.P12",
            "id_ed25519",
            "IndexedDB/db",
            "workspaceStorage/state",
        ] {
            let candidate = directory.path().join(name.replace('/', "-"));
            file(&candidate.join(name), "keep");
            assert_eq!(
                verify_tree(
                    &candidate,
                    profile("windows.chrome.cache"),
                    SystemTime::now(),
                    &mut Budget::new()
                )
                .unwrap_err()
                .0,
                ScanCoverageStatus::Protected
            );
        }
        let mut budget = Budget {
            entries: 50_000,
            started: Instant::now(),
        };
        assert_eq!(
            verify_tree(
                directory.path(),
                profile("windows.chrome.cache"),
                SystemTime::now(),
                &mut budget
            )
            .unwrap_err()
            .0,
            ScanCoverageStatus::BudgetLimited
        );
    }

    #[test]
    fn reparse_and_unverified_children_are_never_traversed() {
        use crate::filesystem::{PathReparseProbe, ReparseProbeResult};
        struct Probe {
            blocked: PathBuf,
            unknown: bool,
            visited: std::sync::Mutex<Vec<PathBuf>>,
        }
        impl PathReparseProbe for Probe {
            fn probe(&self, path: &Path) -> ReparseProbeResult {
                self.visited.lock().unwrap().push(path.to_path_buf());
                if path == self.blocked {
                    if self.unknown {
                        ReparseProbeResult::Unsupported {
                            detail: "fixture unavailable".into(),
                        }
                    } else {
                        ReparseProbeResult::ReparsePoint { tag: 0x9000_001A }
                    }
                } else {
                    ReparseProbeResult::NotReparsePoint
                }
            }
        }
        let directory = tempdir().unwrap();
        let root = directory.path().join("Cache");
        file(&root.join("placeholder/keep"), "sentinel");
        for unknown in [false, true] {
            let probe = Probe {
                blocked: root.join("placeholder"),
                unknown,
                visited: std::sync::Mutex::new(Vec::new()),
            };
            assert_eq!(
                verify_tree_with_probe(
                    &root,
                    profile("windows.chrome.cache"),
                    SystemTime::now(),
                    &mut Budget::new(),
                    &probe
                )
                .unwrap_err()
                .0,
                ScanCoverageStatus::Protected
            );
            assert!(
                !probe
                    .visited
                    .lock()
                    .unwrap()
                    .contains(&root.join("placeholder/keep"))
            );
            assert_eq!(
                fs::read_to_string(root.join("placeholder/keep")).unwrap(),
                "sentinel"
            );
            let root_probe = Probe {
                blocked: root.clone(),
                unknown,
                visited: std::sync::Mutex::new(Vec::new()),
            };
            assert_eq!(
                cache_location_entry(&root, profile("windows.chrome.cache"), &root_probe)
                    .unwrap_err()
                    .0,
                ScanCoverageStatus::Protected
            );
            assert_eq!(*root_probe.visited.lock().unwrap(), vec![root.clone()]);
        }
    }

    #[cfg(windows)]
    fn age(path: &Path, when: SystemTime) {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .write(true)
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(when))
            .unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn stale_owned_temp_is_individual_and_recent_nested_or_locked_files_are_unavailable() {
        use std::os::windows::fs::OpenOptionsExt;
        let (_directory, roots) = fixture();
        let root = roots.root(profile("windows.user_temp.stale")).unwrap();
        let old = SystemTime::now() - Duration::from_secs(9 * 24 * 60 * 60);
        file(&root.join("old.tmp"), "stale owned fixture");
        file(&root.join("recent.tmp"), "recent fixture");
        file(&root.join("mixed/new.tmp"), "recent nested fixture");
        file(&root.join("locked.tmp"), "locked fixture");
        for path in [
            root.join("old.tmp"),
            root.join("mixed"),
            root.join("locked.tmp"),
        ] {
            age(&path, old);
        }
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(root.join("locked.tmp"))
            .unwrap();
        let result = discover(
            &roots,
            profile("windows.user_temp.stale"),
            OwnerState::Unknown,
            None,
        );
        assert_eq!(result.candidates.len(), 4, "{:?}", result.unavailable);
        assert!(!result.candidates.contains(&root));
        assert!(
            !result
                .unavailable
                .iter()
                .any(|issue| issue.path == root.join("old.tmp")),
            "{:?}",
            result.unavailable
        );
        assert!(
            result
                .unavailable
                .iter()
                .any(|issue| issue.path == root.join("mixed")
                    && issue.status == ScanCoverageStatus::Skipped)
        );
        assert!(
            result
                .unavailable
                .iter()
                .any(|issue| issue.path == root.join("locked.tmp")
                    && issue.status == ScanCoverageStatus::Busy)
        );
        drop(lock);
        assert!(
            discover(
                &roots,
                profile("windows.user_temp.stale"),
                OwnerState::Unknown,
                Some(&root.join("locked.tmp"))
            )
            .unavailable
            .is_empty()
        );
        assert!(root.join("old.tmp").exists());
    }

    #[cfg(windows)]
    #[test]
    fn user_temp_foreign_sid_is_ownership_unknown() {
        use windows_sys::Win32::Security::{
            CreateWellKnownSid, IsValidSid, SECURITY_MAX_SID_SIZE, WinLocalSystemSid,
        };
        let (_directory, roots) = fixture();
        let root = roots.root(profile("windows.user_temp.stale")).unwrap();
        let stale = root.join("old.tmp");
        file(&stale, "stale owned fixture");
        age(
            &stale,
            SystemTime::now() - Duration::from_secs(9 * 24 * 60 * 60),
        );
        let mut sid = vec![0u8; SECURITY_MAX_SID_SIZE as usize];
        let mut sid_size = SECURITY_MAX_SID_SIZE;
        // SAFETY: LocalSystem is a well-known SID; the buffer is SECURITY_MAX_SID_SIZE.
        unsafe {
            assert_ne!(
                CreateWellKnownSid(
                    WinLocalSystemSid,
                    std::ptr::null_mut(),
                    sid.as_mut_ptr().cast(),
                    &mut sid_size,
                ),
                0
            );
            sid.truncate(sid_size as usize);
            assert_ne!(IsValidSid(sid.as_mut_ptr().cast()), 0);
        }
        let result = with_expected_owner_sid_for_test(&sid, || {
            discover(
                &roots,
                profile("windows.user_temp.stale"),
                OwnerState::Unknown,
                None,
            )
        });
        assert!(
            !result.candidates.contains(&stale),
            "candidates={:?} unavailable={:?}",
            result.candidates,
            result.unavailable
        );
        assert!(
            result.unavailable.iter().any(|issue| issue.path == stale
                && issue.status == ScanCoverageStatus::OwnershipUnknown
                && issue.detail == "temporary entry is not proven owned by the current user"),
            "{:?}",
            result.unavailable
        );
        let owned = discover(
            &roots,
            profile("windows.user_temp.stale"),
            OwnerState::Unknown,
            None,
        );
        assert!(owned.candidates.contains(&stale), "{:?}", owned.unavailable);
        assert!(
            !owned.unavailable.iter().any(|issue| issue.path == stale),
            "{:?}",
            owned.unavailable
        );
    }

    #[cfg(windows)]
    #[test]
    fn native_owner_detects_current_process_and_invalid_queries_fail_closed() {
        let name = env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(owner_state(&[&name]), OwnerState::Busy);
        assert_eq!(owner_state(&[]), OwnerState::Unknown);
        assert_eq!(owner_state(&["../code.exe"]), OwnerState::Unknown);
        assert_eq!(
            owner_state(&["devsweep-fixture-impossible-owner-73488.exe"]),
            OwnerState::Idle
        );
    }
}
