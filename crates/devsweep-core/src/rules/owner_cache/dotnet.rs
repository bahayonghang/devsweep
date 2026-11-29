use super::*;

pub(super) fn footprint(
    rule: &OwnerCommand,
    home: &Path,
    query: &mut Query,
    proof: &mut Footprint,
) -> Result<PathBuf> {
    let cli_home = env_path("DOTNET_CLI_HOME").unwrap_or_else(|| home.to_owned());
    let sdk_state = cli_home.join(".dotnet");
    checked_dir(&sdk_state)?;
    let marker = inspect_entry_no_follow(
        &sdk_state.join("8.0.428.dotnetFirstUseSentinel"),
        &SystemPathReparseProbe,
    )?;
    ensure!(
        marker.is_file && marker.safety == PathSafety::Safe,
        "SDK first-use initialization is incomplete"
    );
    proof
        .configuration
        .push(normalize_absolute_path(&cli_home)?);
    let (kind, expected) = if rule.doc.id == "nuget.http" {
        let cache = home.join(if cfg!(windows) {
            "AppData/Local"
        } else {
            ".local/share"
        });
        ("http-cache", cache.join("NuGet/v3-cache"))
    } else {
        let suffix = if cfg!(windows) {
            "NuGetScratch".to_owned()
        } else {
            format!(
                "NuGetScratch{}",
                env::var("USER").context("NuGet user unavailable")?
            )
        };
        let temp = env::temp_dir();
        if cfg!(windows) {
            ensure!(
                paths_equal(&temp, &home.join("AppData/Local/Temp")),
                "custom NuGet temporary root unsupported"
            );
        } else {
            ensure!(
                temp == Path::new("/tmp") || temp == home.join(".cache/tmp"),
                "custom NuGet temporary root unsupported"
            );
        }
        ("temp", temp.join(suffix))
    };
    let output = query(&["nuget", "locals", kind, "--list"])?;
    let path = output_path(
        output
            .trim()
            .strip_prefix(&format!("{kind}: "))
            .context("unexpected NuGet cache response")?,
    )?;
    ensure!(
        paths_equal(&expected, &path),
        "NuGet cache outside reviewed layout"
    );

    for key in [
        "global-packages",
        "plugins-cache",
        if kind == "temp" { "http-cache" } else { "temp" },
    ] {
        let text = query(&["nuget", "locals", key, "--list"])?;
        let other = output_path(
            text.trim()
                .strip_prefix(&format!("{key}: "))
                .context("unknown NuGet sibling cache")?,
        )?;
        ensure_disjoint(&path, &other)?;
        proof.configuration.push(normalize_absolute_path(&other)?);
    }
    Ok(path)
}
