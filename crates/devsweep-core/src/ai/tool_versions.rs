//! Windows tool-owned distributions. A launcher must identify a complete package
//! before a different, older directory can be considered for a recovery bundle.
use super::{
    AiClass, AiDisposition, AiError, AiInstalledTool, AiProvider, AiProviderObservation,
    check_cancel, normalize_home, scan,
};
use crate::process::CancelObserver;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const MAX_ENTRIES: usize = 256;
const OBSERVATION_WINDOW: std::time::Duration = std::time::Duration::from_secs(180);
const CURSOR_PS1: &str = "b5975caa126e855f4be9b6084791a47eb40dd0babccb297265bf131df033acfc";
const CURSOR_CMD: &str = "9244cdfcf1f42640f3ee17f40f9140171eb1ac3285077db066f51ccb4d6199a1";
const CURSOR_PROMOTE: &str = "4b6988a9d13658fb90bc1b2b4e38d20ad119258f7f200f49b965716b91644d4e";

pub(super) fn check_home(home: &Path) -> Result<(), AiError> {
    if home.is_absolute() && home.ancestors().all(plain_dir) {
        Ok(())
    } else {
        Err(AiError::unavailable(
            "source_unavailable",
            "tool cache is missing, linked or inaccessible",
        ))
    }
}

fn plain_dir(path: &Path) -> bool {
    scan::entry_is_safe(path) && path.is_dir()
}

fn plain_file(path: &Path) -> bool {
    scan::entry_is_safe(path) && path.is_file()
}

fn entries(path: &Path, cancel: &dyn CancelObserver) -> Option<Vec<String>> {
    if !plain_dir(path) {
        return None;
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(path).ok()?.take(MAX_ENTRIES + 1) {
        if cancel.is_cancel_requested() {
            return None;
        }
        names.push(entry.ok()?.file_name().into_string().ok()?);
    }
    if names.len() > MAX_ENTRIES {
        return None;
    }
    names.sort_unstable();
    Some(names)
}

fn mutation_marker(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "lock" | "staging" | "stage" | ".staging" | ".promote-lock" | "pending-launchers" | ".lock"
    ) || n.ends_with(".lock")
        || n.ends_with(".new")
        || n.ends_with(".previous")
        || n.starts_with(".extracting-")
        || n.starts_with(".replaced-")
}

fn small_file(path: &Path) -> Option<Vec<u8>> {
    if !plain_file(path) || fs::metadata(path).ok()?.len() > 64 * 1024 {
        return None;
    }
    use std::io::Read as _;
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(64 * 1024 + 1)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() <= 64 * 1024).then_some(data)
}

struct Versions {
    prefix: String,
    names: Vec<String>,
    active: String,
    keep: BTreeSet<String>,
}

pub(super) fn observe(
    provider: AiProvider,
    home: &Path,
    cancel: &dyn CancelObserver,
) -> Result<AiProviderObservation, AiError> {
    observe_target(provider, home, cancel, None)
}

/// Rebind the owner selector on each dispatch boundary while checking occupancy
/// only for the directory about to move.
pub(super) fn observe_target(
    provider: AiProvider,
    home: &Path,
    cancel: &dyn CancelObserver,
    only: Option<&str>,
) -> Result<AiProviderObservation, AiError> {
    check_cancel(cancel)?;
    let mut result = AiProviderObservation {
        provider,
        state: if home.try_exists().unwrap_or(false) {
            "present"
        } else {
            "absent"
        }
        .to_owned(),
        home: Some(normalize_home(home)?),
        installed_tool: None,
        rows: Vec::new(),
        session_bounded: false,
    };
    if check_home(home).is_err() {
        return Ok(result);
    }
    let Some(names) = entries(home, cancel) else {
        check_cancel(cancel)?;
        return Ok(result);
    };
    if names.iter().any(|n| mutation_marker(n)) {
        return Ok(result);
    }
    let versions = match provider {
        AiProvider::GithubCopilotCli => copilot(home, cancel),
        AiProvider::CursorAgent => cursor(home, cancel),
        _ => None,
    };
    check_cancel(cancel)?;
    let start = std::time::Instant::now();
    if let Some(versions) = versions {
        result.installed_tool = Some(AiInstalledTool {
            provider,
            version: versions.active.clone(),
            install_kind: "launcher".into(),
        });
        for name in versions.names {
            check_cancel(cancel)?;
            let relative = format!("{}/{name}", versions.prefix);
            if only.is_some_and(|target| target != relative) {
                continue;
            }
            let path = home.join(&relative);
            let (disposition, reason, hash) = if versions.keep.contains(&name) {
                (
                    AiDisposition::Protected,
                    if name == versions.active {
                        "current_version"
                    } else {
                        "retained_version"
                    },
                    None,
                )
            } else {
                let available = available_version(
                    provider,
                    &path,
                    OBSERVATION_WINDOW.saturating_sub(start.elapsed()),
                    cancel,
                );
                check_cancel(cancel)?;
                match available
                    .map_err(scan::HashError::from)
                    .and_then(|()| scan::version_hash(&path, cancel))
                {
                    Ok(hash) => (AiDisposition::Candidate, "selectable", Some(hash)),
                    Err(error) => (AiDisposition::InspectOnly, error.refusal()?, None),
                }
            };
            result.rows.push(scan::row(
                provider,
                AiClass::SupersededVersion,
                &relative,
                disposition,
                reason,
                hash,
            ));
        }
    }
    Ok(result)
}

fn available_version(
    provider: AiProvider,
    path: &Path,
    remaining: std::time::Duration,
    cancel: &dyn CancelObserver,
) -> Result<(), &'static str> {
    if provider == AiProvider::GithubCopilotCli
        && entries(path, cancel)
            .ok_or("version_occupancy_unknown")?
            .iter()
            .any(|name| name.starts_with("inuse."))
    {
        return Err("version_busy");
    }
    if provider == AiProvider::CursorAgent {
        let running = path.join(".running");
        match fs::symlink_metadata(&running) {
            Ok(_) if entries(&running, cancel).is_some_and(|names| names.is_empty()) => (),
            Ok(_) => return Err("version_busy"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("version_occupancy_unknown"),
        }
    }
    idle(path, remaining, cancel)
}

#[cfg(windows)]
fn idle(
    path: &Path,
    remaining: std::time::Duration,
    cancel: &dyn CancelObserver,
) -> Result<(), &'static str> {
    use crate::filesystem::occupancy::{OccupancyBudget, ProjectOccupancyRefusal, tree};
    tree::inspect_tree(
        path,
        OccupancyBudget {
            max_paths: 512,
            max_duration: remaining,
        },
        cancel,
    )
    .map_err(|r| match r {
        ProjectOccupancyRefusal::Busy { .. } => "version_busy",
        ProjectOccupancyRefusal::OwnershipUnknown { .. } => "version_occupancy_unknown",
    })
}
#[cfg(not(windows))]
fn idle(_: &Path, _: std::time::Duration, _: &dyn CancelObserver) -> Result<(), &'static str> {
    Err("version_occupancy_unknown")
}

fn cursor_date(name: &str) -> Option<(u32, u32, u32)> {
    let (date, rest) = name.split_once('-')?;
    let parts: Vec<_> = date.split('.').collect();
    let [y, m, d] = parts.as_slice() else {
        return None;
    };
    if y.len() != 4
        || !(1..=2).contains(&m.len())
        || !(1..=2).contains(&d.len())
        || !parts.iter().all(|s| s.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let suffix: Vec<_> = rest.split('-').collect();
    let hash = match suffix.as_slice() {
        [hash] => hash,
        [hh, mm, ss, hash]
            if [hh, mm, ss]
                .iter()
                .all(|t| t.len() == 2 && t.bytes().all(|c| c.is_ascii_digit())) =>
        {
            hash
        }
        _ => return None,
    };
    if hash.is_empty()
        || !hash
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return None;
    }
    let (y, m, d) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

fn cursor(home: &Path, cancel: &dyn CancelObserver) -> Option<Versions> {
    let root = home.join("versions");
    let mut names = entries(&root, cancel)?;
    for name in &names {
        if cancel.is_cancel_requested() {
            return None;
        }
        match name.as_str() {
            "promote-staged.cmd"
                if super::sha256_hex(&small_file(&root.join(name))?) == CURSOR_PROMOTE => {}
            "replace.log" if plain_file(&root.join(name)) => (),
            _ => {
                cursor_date(name)?;
                let dir = root.join(name);
                if !plain_dir(&dir)
                    || !["node.exe", "index.js"]
                        .iter()
                        .all(|n| plain_file(&dir.join(n)))
                {
                    return None;
                }
            }
        }
    }
    names.retain(|n| cursor_date(n).is_some());
    let ps = small_file(&home.join("cursor-agent.ps1"))?;
    let cmd = small_file(&home.join("cursor-agent.cmd"))?;
    if small_file(&home.join("agent.ps1"))? != ps || small_file(&home.join("agent.cmd"))? != cmd {
        return None;
    }
    let active = if super::sha256_hex(&ps) == CURSOR_PS1 && super::sha256_hex(&cmd) == CURSOR_CMD {
        // The Windows launcher sorts on calendar date only; same-date builds tie.
        if fs::symlink_metadata(home.join("node.exe")).is_ok() {
            return None;
        }
        let newest = names.iter().filter_map(|n| cursor_date(n)).max()?;
        let mut matches = names.iter().filter(|n| cursor_date(n) == Some(newest));
        let version = matches.next()?.clone();
        if matches.next().is_some() {
            return None;
        }
        version
    } else {
        // A direct version-pinned pair is also unambiguous. Accept only these
        // complete forwarding scripts (including the absence of extra commands).
        let ps = String::from_utf8(ps).ok()?.replace("\r\n", "\n");
        let cmd = String::from_utf8(cmd).ok()?.replace("\r\n", "\n");
        names.iter().find(|v|{
            let expected_ps=format!("& \"$PSScriptRoot\\versions\\{v}\\node.exe\" \"$PSScriptRoot\\versions\\{v}\\index.js\" @args\nexit $LASTEXITCODE\n");
            let expected_cmd=format!("@echo off\n\"%~dp0versions\\{v}\\node.exe\" \"%~dp0versions\\{v}\\index.js\" %*\n");
            ps==expected_ps && cmd==expected_cmd
        })?.clone()
    };
    let cutoff = cursor_date(&active)?;
    let keep = names
        .iter()
        .filter(|n| cursor_date(n) >= Some(cutoff))
        .cloned()
        .collect();
    Some(Versions {
        prefix: "versions".into(),
        names,
        active,
        keep,
    })
}

fn release(s: &str) -> Option<(u32, u32, u32, bool, u32)> {
    let (stable, pre) = s.split_once('-').map_or((s, None), |(v, r)| (v, Some(r)));
    let number = |s: &str| {
        if s.is_empty()
            || !s.bytes().all(|b| b.is_ascii_digit())
            || (s.len() > 1 && s.starts_with('0'))
        {
            return None;
        }
        s.parse::<u32>().ok()
    };
    let parts: Vec<_> = stable.split('.').collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    Some((
        number(a)?,
        number(b)?,
        number(c)?,
        pre.is_none(),
        match pre {
            Some(p) => number(p)?,
            None => 0,
        },
    ))
}

pub(super) fn valid_relative(provider: AiProvider, relative: &str) -> bool {
    let parts: Vec<_> = relative.split('/').collect();
    match (provider, parts.as_slice()) {
        (AiProvider::GithubCopilotCli, ["pkg", "win32-x64" | "win32-arm64", v]) => {
            release(v).is_some()
        }
        (AiProvider::CursorAgent, ["versions", v]) => cursor_date(v).is_some(),
        _ => false,
    }
}

fn copilot(home: &Path, cancel: &dyn CancelObserver) -> Option<Versions> {
    let pkg = home.join("pkg");
    let top = entries(&pkg, cancel)?;
    if top.iter().any(|n| mutation_marker(n)) {
        return None;
    }
    let (arch, active) = if let Some(path) = std::env::var_os("COPILOT_CLI_DIST_DIR") {
        let selected = PathBuf::from(path);
        if !selected.is_absolute() || !plain_dir(&selected) {
            return None;
        }
        let arch_dir = selected.parent()?;
        if !crate::filesystem::paths_equal(arch_dir.parent()?, &pkg)
            || !selected.ancestors().all(plain_dir)
        {
            return None;
        }
        (
            arch_dir.file_name()?.to_str()?.to_owned(),
            selected.file_name()?.to_str()?.to_owned(),
        )
    } else {
        native_copilot()?
    };
    if !matches!(arch.as_str(), "win32-x64" | "win32-arm64") {
        return None;
    }
    let cutoff = release(&active)?;
    let root = pkg.join(&arch);
    let mut names = entries(&root, cancel)?;
    for n in &names {
        if cancel.is_cancel_requested() {
            return None;
        }
        if n == ".session-operation-locks" {
            if !entries(&root.join(n), cancel)?.is_empty() {
                return None;
            }
            continue;
        }
        release(n)?;
        let dir = root.join(n);
        if !plain_dir(&dir)
            || ![".extraction-complete", "index.js", "app.js", "cli-main.js"]
                .iter()
                .all(|f| plain_file(&dir.join(f)))
        {
            return None;
        }
        let data: serde_json::Value =
            serde_json::from_slice(&small_file(&dir.join("package.json"))?).ok()?;
        if data["name"] != "@github/copilot" || data["version"].as_str() != Some(n) {
            return None;
        }
    }
    names.retain(|n| release(n).is_some());
    if !names.contains(&active) {
        return None;
    }
    // The native loader can prefer a newer cached version. Preserve every
    // version at or above the launcher's distribution, including across updates.
    let keep = names
        .iter()
        .filter(|n| release(n) >= Some(cutoff))
        .cloned()
        .collect();
    Some(Versions {
        prefix: format!("pkg/{arch}"),
        names,
        active,
        keep,
    })
}

#[cfg(not(windows))]
fn native_copilot() -> Option<(String, String)> {
    None
}

#[cfg(windows)]
fn native_copilot() -> Option<(String, String)> {
    use crate::filesystem::windows_version::{signed_by, version_field};
    use std::os::windows::ffi::OsStrExt;
    let path = crate::process::resolve_executable("copilot")?;
    if !path.is_absolute() || !path.ancestors().skip(1).all(plain_dir) || !plain_file(&path) {
        return None;
    }
    use std::os::windows::fs::OpenOptionsExt;
    // Pin the physical file across the publisher, version resource and COFF observations.
    let mut exe = fs::OpenOptions::new()
        .read(true)
        .share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ)
        .open(&path)
        .ok()?;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    if !signed_by(&wide, "GitHub, Inc.")
        || version_field(&wide, "ProductName")? != "GitHub Copilot CLI"
        || version_field(&wide, "CompanyName")? != "GitHub Inc."
        || version_field(&wide, "OriginalFilename")? != "copilot.exe"
    {
        return None;
    }
    let version = version_field(&wide, "ProductVersion")?;
    // Read the executable's actual COFF Machine; emulated x64 on ARM64 uses
    // the x64 package cache regardless of the architecture of this process.
    use std::io::{Read, Seek, SeekFrom};
    let mut dos = [0u8; 64];
    exe.read_exact(&mut dos).ok()?;
    if &dos[..2] != b"MZ" {
        return None;
    }
    let off = u32::from_le_bytes(dos[60..].try_into().ok()?);
    exe.seek(SeekFrom::Start(off.into())).ok()?;
    let mut pe = [0u8; 6];
    exe.read_exact(&mut pe).ok()?;
    if &pe[..4] != b"PE\0\0" {
        return None;
    }
    let arch = match u16::from_le_bytes([pe[4], pe[5]]) {
        0x8664 => "win32-x64",
        0xaa64 => "win32-arm64",
        _ => return None,
    };
    Some((arch.into(), version))
}
