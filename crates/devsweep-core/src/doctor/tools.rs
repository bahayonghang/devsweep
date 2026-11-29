use super::{CheckStatus::*, DoctorCheck, io_reason, local_entry};
use crate::filesystem::{PathSafety, SystemPathReparseProbe, inspect_entry_no_follow};
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
};

const TOOLS: &[&str] = &[
    "cargo", "npm", "node", "pnpm", "yarn", "py", "python", "python3", "pip", "go", "uv", "bun",
    "mbx", "conda", "poetry", "dotnet", "deno", "mise", "corepack", "winget",
];

pub(super) fn check_tools(files: &super::LocalFiles) -> Vec<DoctorCheck> {
    let search = env::var_os("PATH").unwrap_or_default();
    let directories: Vec<_> = env::split_paths(&search)
        .map(|path| {
            let observation = local_entry(files, &path).map(|entry| entry.is_dir);
            (path, observation)
        })
        .collect();
    let suffixes = suffixes();
    TOOLS
        .iter()
        .map(|name| {
            let id = format!("tool.{name}");
            if *name == "winget" && !cfg!(windows) {
                return DoctorCheck::new(&id, Unsupported, "platform_unsupported", "use_windows");
            }
            let mut unknown = false;
            for (dir, inspected) in &directories {
                match inspected {
                    Ok(true) => {}
                    Err("path_missing") | Ok(false) => continue,
                    Err(_) => {
                        unknown = true;
                        continue;
                    }
                }
                for suffix in &suffixes {
                    let path = dir.join(format!("{name}{suffix}"));
                    match tool_at(files, &path) {
                        Ok(Some(version)) => {
                            let mut check = match version.filter(|_| !unknown) {
                                Some(version) => DoctorCheck::new(
                                    &id,
                                    Available,
                                    "file_version_observed",
                                    "none",
                                )
                                .value(version),
                                None => DoctorCheck::new(
                                    &id,
                                    Available,
                                    "tool_found_version_unknown",
                                    "check_tool_version",
                                ),
                            };
                            check.exists = Some(true);
                            return check;
                        }
                        Ok(None) | Err("path_missing") => {}
                        Err(_) => unknown = true,
                    }
                }
            }
            if unknown {
                DoctorCheck::new(&id, Unsupported, "tool_lookup_incomplete", "review_path")
            } else {
                DoctorCheck::new(&id, Failed, "tool_missing", "review_path")
            }
        })
        .collect()
}

fn suffixes() -> Vec<String> {
    #[cfg(windows)]
    {
        // Limit PATHEXT to supported executable/shim forms and never interpolate a path separator.
        env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|suffix| {
                [".exe", ".com", ".bat", ".cmd"]
                    .iter()
                    .any(|ext| suffix.eq_ignore_ascii_case(ext))
            })
            .map(str::to_owned)
            .collect()
    }
    #[cfg(not(windows))]
    {
        vec![String::new()]
    }
}

fn tool_at(files: &super::LocalFiles, path: &Path) -> Result<Option<Option<String>>, &'static str> {
    let entry =
        inspect_entry_no_follow(path, &SystemPathReparseProbe).map_err(|e| io_reason(&e))?;
    #[cfg(windows)]
    if matches!(
        entry.safety,
        PathSafety::ReparsePoint {
            tag: Some(0x8000001b)
        }
    ) {
        return Ok(Some(None)); // Windows execution alias, never follow its target.
    }
    if entry.safety != PathSafety::Safe {
        return Err("path_unavailable");
    }
    if !entry.is_file {
        return Ok(None);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path)
            .map_err(|e| io_reason(&e))?
            .permissions()
            .mode()
            & 0o111
            == 0
        {
            return Ok(None);
        }
    }
    #[cfg(windows)]
    if let Some(version) = super::windows::file_version(path) {
        return Ok(Some(Some(version)));
    }
    Ok(Some(go_distribution_version(files, path)))
}

// Official Go distributions install bin/go beside a VERSION file. Parse only a bounded
// numeric release token, so unrelated or malformed bytes cannot become diagnostic text.
fn go_distribution_version(files: &super::LocalFiles, path: &Path) -> Option<String> {
    if !path.file_stem()?.eq_ignore_ascii_case("go")
        || path.parent()?.file_name()? != OsStr::new("bin")
    {
        return None;
    }
    let source: PathBuf = path.parent()?.parent()?.join("VERSION");
    let info = local_entry(files, &source).ok()?;
    if !info.is_file || info.len > 1024 {
        return None;
    }
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(source)
        .ok()?
        .take(1025)
        .read_to_string(&mut text)
        .ok()?;
    let version = text.lines().next()?.strip_prefix("go")?;
    if version.len() > 40
        || !version.contains('.')
        || !version
            .split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    Some(version.into())
}
