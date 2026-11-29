use super::*;

pub(super) fn archives(
    home: &Path,
    query: &mut Query<'_>,
    proof: &mut Footprint,
) -> Result<PathBuf> {
    let info: serde_json::Value = serde_json::from_str(&query(&["info", "--json"])?)?;
    ensure!(
        info["conda_version"] == "26.10.0",
        "unexpected conda info version"
    );
    let roots = info["pkgs_dirs"]
        .as_array()
        .context("conda package directories unavailable")?;
    ensure!(
        roots.len() == 1,
        "conda affects multiple or unknown package directories"
    );
    let root = output_path(
        roots[0]
            .as_str()
            .context("invalid conda package directory")?,
    )?;
    ensure!(
        paths_equal(&root, &home.join(".conda/pkgs")),
        "conda archive root outside reviewed layout"
    );
    checked_dir(&root)?;
    let dry: serde_json::Value =
        serde_json::from_str(&query(&["clean", "--tarballs", "--dry-run", "--json"])?)?;
    let t = &dry["tarballs"];
    ensure!(
        dry["success"] == true
            && dry.as_object().is_some_and(|o| o.len() == 2)
            && t["warnings"].as_array().is_some_and(Vec::is_empty),
        "incomplete conda archive dry-run"
    );
    let by_root = t["pkgs_dirs"]
        .as_object()
        .context("conda dry-run root list missing")?;
    let sizes = t["pkg_sizes"]
        .as_object()
        .context("conda archive sizes missing")?;
    if by_root.is_empty() && sizes.is_empty() && t["total_size"] == 0 {
        proof.empty = true;
        return Ok(root);
    }
    ensure!(
        by_root.len() == 1 && sizes.len() == 1,
        "conda dry-run is empty or reaches multiple roots"
    );
    let (dir, names) = by_root.iter().next().unwrap();
    ensure!(
        paths_equal(&root, &output_path(dir)?),
        "conda dry-run touches an unreviewed root"
    );
    let names = names.as_array().context("invalid conda archive list")?;
    let sizes = sizes
        .get(dir)
        .and_then(|v| v.as_object())
        .context("unexpected conda size footprint")?;
    ensure!(
        !names.is_empty() && names.len() == sizes.len() && names.len() <= 4096,
        "empty or incomplete conda archive list"
    );
    let mut archives = std::collections::BTreeMap::new();
    let mut total = 0u64;
    for value in names {
        let name = value.as_str().context("invalid conda archive")?;

        ensure!(
            !name.contains(['/', '\\', ':'])
                && !name.chars().any(char::is_control)
                && (name.ends_with(".conda") || name.ends_with(".tar.bz2")),
            "unexpected conda archive name"
        );
        let entry = inspect_entry_no_follow(&root.join(name), &SystemPathReparseProbe)?;
        ensure!(
            entry.is_file
                && entry.safety == PathSafety::Safe
                && sizes.get(name).and_then(serde_json::Value::as_u64) == Some(entry.len)
                && archives.insert(name, entry.len).is_none(),
            "conda archive identity or size changed"
        );
        total = total
            .checked_add(entry.len)
            .context("archive size overflow")?;
    }
    ensure!(
        t["total_size"].as_u64() == Some(total),
        "conda archive sizes disagree"
    );
    proof.archive_bytes = Some(total);
    proof.archive_paths = archives.keys().map(|name| root.join(name)).collect();
    proof.configuration.push(serde_json::to_string(&archives)?);
    Ok(root)
}
