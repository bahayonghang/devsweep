//! Read-only footprint proof shared by global discovery and live command binding.
use super::definitions::owner_commands::OwnerCommand;
use crate::filesystem::{
    PathSafety, SystemPathReparseProbe, inspect_entry_no_follow, normalize_absolute_path,
    paths_equal,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{
    env, fs,
    path::{Component, Path, PathBuf},
};

mod conda;
mod corepack;
mod deno;
mod dotnet;
pub(super) mod localization;
mod mise;
mod poetry;

#[derive(Serialize)]
pub(crate) struct Footprint {
    pub path: PathBuf,
    pub version: String,
    pub configuration: Vec<String>,
    pub archive_bytes: Option<u64>,
    // The serialized configuration already binds the sorted archive names and sizes.
    #[serde(skip)]
    pub archive_paths: Vec<PathBuf>,
    pub state_caches: Vec<PathBuf>,
    pub empty: bool,
    pub coverage_only: Option<&'static str>,
}

pub(crate) const MISE_STATE_EVIDENCE: &str = "mise cache clear state directory";

pub(crate) fn reviewed_state_paths(evidence: &[crate::model::Evidence]) -> Vec<PathBuf> {
    evidence
        .iter()
        .filter_map(|item| match item {
            crate::model::Evidence::KnownCacheDir { source, path }
                if source == MISE_STATE_EVIDENCE =>
            {
                Some(path.clone())
            }
            _ => None,
        })
        .collect()
}

type Query<'a> = dyn FnMut(&[&str]) -> Result<String> + 'a;

pub(crate) fn inspect(
    rule: &OwnerCommand,
    program: &Path,
    query: &mut Query<'_>,
) -> Result<Footprint> {
    let home = env_path(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .context("user home unavailable")?;
    if rule.program == "mise" {
        mise::ready(&home)?;
    }
    let version = query(&["--version"])?;
    let version = version.trim();
    let supported = match rule.program {
        "conda" => version == "conda 26.10.0",
        "poetry" => version == "Poetry (version 2.5.2)",
        "dotnet" => version == "8.0.428",
        "deno" => version.lines().eq([
            "deno 2.9.8 (stable, release, x86_64-pc-windows-msvc)",
            "v8 15.0.245.2-rusty",
            "typescript 6.0.3",
        ]),
        "mise" => version == "2026.11.14 windows-x64 (2026-11-24)",
        "corepack" => version == "0.36.0",
        _ => false,
    };
    ensure!(supported, "provider version outside the reviewed release");
    let mut proof = Footprint {
        path: PathBuf::new(),
        version: version.into(),
        configuration: vec![],
        archive_bytes: None,
        archive_paths: Vec::new(),
        state_caches: Vec::new(),
        empty: false,
        coverage_only: None,
    };
    if rule.program == "dotnet" {
        let sdk = program
            .parent()
            .context("SDK root unavailable")?
            .join("sdk")
            .join(&proof.version);
        for name in [
            "dotnet.dll",
            "NuGet.CommandLine.XPlat.dll",
            "NuGet.Commands.dll",
            "NuGet.Common.dll",
            "NuGet.Configuration.dll",
        ] {
            let path = sdk
                .join(name)
                .canonicalize()
                .context("reviewed .NET SDK assembly unavailable")?;
            proof.configuration.push(serde_json::to_string(&(
                path.clone(),
                crate::process::provider_file_digest(&path)?,
            ))?);
        }
    }
    let root = match rule.program {
        "conda" => conda::archives(&home, query, &mut proof)?,
        "poetry" => poetry::footprint(&home, query, &mut proof)?,
        "dotnet" => dotnet::footprint(rule, &home, query, &mut proof)?,
        "deno" => deno::footprint(&home, query, &mut proof)?,
        "mise" => mise::footprint(&home, query, &mut proof)?,
        "corepack" => corepack::verified_cache(&home, &mut proof)?,
        _ => bail!("unknown owner"),
    };
    checked_dir(&root)?;
    if proof.coverage_only.is_none() && rule.program != "conda" && rule.program != "corepack" {
        check_tree(&root)?;
    }
    for path in std::iter::once(&root).chain(&proof.state_caches) {
        ensure_disjoint(program, path)?;
        proof.configuration.push(serde_json::to_string(
            &crate::filesystem::capture_path_identity(path)?,
        )?);
    }
    let keys: &[&str] = match rule.program {
        "conda" => &["CONDA_PKGS_DIRS", "CONDARC"],
        "poetry" => &[
            "POETRY_CACHE_DIR",
            "POETRY_CONFIG_DIR",
            "POETRY_VIRTUALENVS_PATH",
        ],
        "dotnet" => &[
            "NUGET_HTTP_CACHE_PATH",
            "NUGET_SCRATCH",
            "NUGET_PACKAGES",
            "NUGET_PLUGINS_CACHE_PATH",
        ],
        "mise" => &[
            "MISE_CACHE_DIR",
            "MISE_STATE_DIR",
            "MISE_TASK_CACHE_DIR",
            "MISE_CONFIG_FILE",
            "MISE_GLOBAL_CONFIG_FILE",
        ],
        "corepack" => &["COREPACK_HOME", "XDG_CACHE_HOME", "LOCALAPPDATA"],
        _ => &[],
    };
    for key in keys {
        proof.configuration.push(serde_json::to_string(&(
            key,
            env::var_os(key).map(|v| v.to_string_lossy().into_owned()),
        ))?);
    }
    proof.path = root;
    Ok(proof)
}

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key).map(PathBuf::from)
}

fn output_path(text: &str) -> Result<PathBuf> {
    let trimmed = text.trim();
    ensure!(
        !trimmed.is_empty() && !trimmed.chars().any(char::is_control),
        "ambiguous provider path"
    );
    let path = PathBuf::from(trimmed);
    ensure!(
        path.is_absolute() && !path.components().any(|c| matches!(c, Component::ParentDir)),
        "relative or escaping provider path"
    );
    Ok(path)
}

fn cache_base(home: &Path, path: &Path, layouts: &[&str]) -> Result<()> {
    let bases = [
        home.join(".cache"),
        home.join("AppData/Local"),
        home.join("Library/Caches"),
        home.join(".local/share"),
    ];
    ensure!(
        bases
            .iter()
            .any(|base| layouts.iter().any(|s| paths_equal(&base.join(s), path))),
        "cache outside reviewed current-user layout"
    );
    Ok(())
}

fn ensure_disjoint(left: &Path, right: &Path) -> Result<()> {
    for path in [left, right] {
        ensure!(
            path.is_absolute() && !path.components().any(|c| matches!(c, Component::ParentDir)),
            "relative or escaping retained root"
        );
        for parent in path.ancestors() {
            match inspect_entry_no_follow(parent, &SystemPathReparseProbe) {
                Ok(entry) => ensure!(
                    entry.safety == PathSafety::Safe,
                    "redirected retained or cache path"
                ),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
    }
    use crate::filesystem::path_is_within;
    ensure!(
        !path_is_within(left, right) && !path_is_within(right, left),
        "cache overlaps retained installation, configuration or data"
    );
    Ok(())
}

fn checked_dir(path: &Path) -> Result<()> {
    for parent in path.ancestors() {
        let entry = inspect_entry_no_follow(parent, &SystemPathReparseProbe)?;
        ensure!(
            entry.is_dir && entry.safety == PathSafety::Safe,
            "cache has an unreadable or redirected ancestor"
        );
    }
    Ok(())
}

fn children(path: &Path) -> Result<Vec<PathBuf>> {
    let mut entries = vec![];
    for item in fs::read_dir(path)? {
        ensure!(
            entries.len() < 4096,
            "provider layout exceeds inspection budget"
        );
        entries.push(item?.path());
    }
    entries.sort();
    Ok(entries)
}

fn check_tree(root: &Path) -> Result<()> {
    let mut pending = vec![root.to_owned()];
    let mut count = 0;
    while let Some(path) = pending.pop() {
        for item in fs::read_dir(path)? {
            count += 1;
            ensure!(
                count <= 4096,
                "cache exceeds complete layout inspection budget"
            );
            let path = item?.path();
            let entry = inspect_entry_no_follow(&path, &SystemPathReparseProbe)?;
            ensure!(
                entry.safety == PathSafety::Safe && (entry.is_dir || entry.is_file),
                "unexpected cache entry or redirect"
            );
            if entry.is_dir {
                pending.push(path);
            }
        }
    }
    Ok(())
}
