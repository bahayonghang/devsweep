use super::*;

pub(super) fn footprint(home: &Path, query: &mut Query, proof: &mut Footprint) -> Result<PathBuf> {
    let path = output_path(&query(&["cache", "path"])?)?;
    cache_base(home, &path, &["mise", "mise/cache"])?;
    let expected_state = home.join(".local/state/mise");
    let tasks = output_path(&query(&["settings", "get", "task.cache_dir"])?)?;
    ensure!(
        paths_equal(&tasks, &path.join("task-artifacts")),
        "mise task cache outside reviewed cache"
    );
    let data = env_path("MISE_DATA_DIR").context("mise data root unavailable")?;
    let config = env_path("MISE_CONFIG_DIR").context("mise configuration root unavailable")?;
    let mut retained = vec![data, config];
    retained.extend(
        ["MISE_INSTALLS_DIR", "MISE_DOWNLOADS_DIR", "MISE_SHIMS_DIR"]
            .iter()
            .filter_map(|key| env_path(key)),
    );
    for candidate in [&path, &expected_state] {
        for other in &retained {
            ensure_disjoint(other, candidate)?;
        }
    }
    proof.configuration.extend(
        retained
            .iter()
            .map(|p| normalize_absolute_path(p))
            .collect::<Result<Vec<_>>>()?,
    );
    for name in ["env-cache", "task-artifacts"] {
        let leaf = expected_state.join(name);
        checked_dir(&leaf)?;
        check_tree(&leaf)?;
        proof.state_caches.push(leaf);
    }
    proof.configuration.push(normalize_absolute_path(&tasks)?);
    Ok(path)
}

// Even "cache path" in this mise release runs legacy migrations. Never run it
// against a profile that would move state or create a migration marker.
pub(super) fn ready(home: &Path) -> Result<()> {
    let cache =
        env_path("MISE_CACHE_DIR").context("mise cache root is not explicitly configured")?;
    cache_base(home, &cache, &["mise", "mise/cache"])?;
    let state = env_path("MISE_STATE_DIR")
        .context("mise state roots unverified; migration cannot be excluded")?;
    ensure!(
        paths_equal(&state, &home.join(".local/state/mise")),
        "unverified mise state directory"
    );
    let marker = state.join("incomplete-installs/.migrated");
    checked_dir(marker.parent().unwrap())?;
    let marker = inspect_entry_no_follow(&marker, &SystemPathReparseProbe)?;
    ensure!(
        marker.is_file && marker.safety == PathSafety::Safe,
        "mise incomplete-install migration is pending"
    );
    for (key, leaves) in [
        (
            "MISE_DATA_DIR",
            &[
                "trusted-configs",
                "tracked_config_files",
                "tracked-config-files",
            ][..],
        ),
        ("MISE_CONFIG_DIR", &["trusted-configs"][..]),
        ("MISE_CACHE_DIR", &["trusted-configs"][..]),
    ] {
        let root = env_path(key).context("mise roots are not explicitly configured")?;
        checked_dir(&root)?;
        for leaf in leaves {
            match fs::symlink_metadata(root.join(leaf)) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
                _ => bail!("mise configuration migration is pending or unknown"),
            }
        }
    }
    Ok(())
}
