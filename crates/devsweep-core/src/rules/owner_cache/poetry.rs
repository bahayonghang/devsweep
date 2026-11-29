use super::*;

pub(super) fn footprint(home: &Path, query: &mut Query, proof: &mut Footprint) -> Result<PathBuf> {
    let base = output_path(&query(&["config", "cache-dir"])?)?;
    cache_base(home, &base, &["pypoetry/Cache", "pypoetry"])?;
    let names = query(&["cache", "list"])?;
    ensure!(
        names.lines().filter(|s| s.trim() == "PyPI").count() == 1,
        "named PyPI repository unavailable"
    );
    let path = base.join("cache/repositories/PyPI");
    if let Some(config) = env_path("POETRY_CONFIG_DIR") {
        ensure_disjoint(&config, &path)?;
    }
    let envs = output_path(&query(&["config", "virtualenvs.path"])?)?;
    ensure_disjoint(&envs, &path)?;
    proof.configuration.push(normalize_absolute_path(&envs)?);
    Ok(path)
}
