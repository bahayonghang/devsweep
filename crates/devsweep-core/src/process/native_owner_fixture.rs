//! Opt-in injection for the isolated provider-authority test process.
//! The shipping CLI never initializes this adapter.
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

struct Fixture {
    root: PathBuf,
    digest: String,
}
static FIXTURE: OnceLock<Fixture> = OnceLock::new();

/// Install the recorder built beside this integration test's Cargo deps directory.
pub fn initialize(root: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let harness = std::env::current_exe()?.canonicalize()?;
    let deps = harness
        .parent()
        .context("test harness directory unavailable")?;
    let target = deps.parent().context("Cargo target unavailable")?;
    let recorder = target
        .join(format!("process_fixture{}", std::env::consts::EXE_SUFFIX))
        .canonicalize()?;
    ensure!(
        std::env::temp_dir().canonicalize()?.starts_with(&root)
            && deps.file_name().is_some_and(|name| name == "deps")
            && harness
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.starts_with("provider_authority-"))
            && !recorder.starts_with(&root),
        "expected the compiled provider authority harness and Cargo's process recorder"
    );
    let fixture = Fixture {
        root,
        digest: super::provider_file_digest(&recorder)?,
    };
    ensure!(
        FIXTURE.set(fixture).is_ok(),
        "fixture was already initialized"
    );
    Ok(())
}

pub(super) fn matches(entry: &Path) -> Result<bool> {
    let Some(fixture) = FIXTURE.get() else {
        return Ok(false);
    };
    Ok(entry.starts_with(&fixture.root) && super::provider_file_digest(entry)? == fixture.digest)
}
