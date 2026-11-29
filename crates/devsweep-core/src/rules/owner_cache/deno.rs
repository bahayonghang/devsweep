use super::*;

pub(super) fn footprint(home: &Path, query: &mut Query, proof: &mut Footprint) -> Result<PathBuf> {
    let json: serde_json::Value = serde_json::from_str(&query(&["info", "--json"])?)?;
    ensure!(
        json["denoVersion"] == "2.9.8" && json["version"] == 1,
        "unknown Deno info layout"
    );
    let path = output_path(json["denoDir"].as_str().context("Deno directory missing")?)?;
    cache_base(home, &path, &["deno"])?;
    ensure!(
        json["originStorage"]
            .as_str()
            .is_some_and(|s| paths_equal(Path::new(s), &path.join("location_data"))),
        "unknown Deno storage layout"
    );
    if let Some(configured) = env_path("DENO_DIR") {
        ensure!(
            paths_equal(&configured, &path),
            "Deno configuration and reported root disagree"
        );
    }
    for (key, leaf) in [
        ("modulesCache", "remote"),
        ("npmCache", "npm"),
        ("typescriptCache", "gen"),
        ("registryCache", "registries"),
        ("webCacheStorage", "location_data/web_cache"),
    ] {
        ensure!(
            json[key]
                .as_str()
                .is_some_and(|s| paths_equal(Path::new(s), &path.join(leaf))),
            "unknown Deno cache layout"
        );
    }
    proof.coverage_only = Some("Deno clean includes origin storage and runtime payloads");
    Ok(path)
}
