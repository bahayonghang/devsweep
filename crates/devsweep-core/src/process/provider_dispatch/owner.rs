use super::*;

pub(super) fn resolve(entry: &Path, name: &str) -> Result<ProviderDispatch> {
    use anyhow::ensure;
    use std::env;
    let parent = entry
        .parent()
        .context("entry has no installation directory")?;
    ensure!(
        !entry.with_extension("shim").exists(),
        "custom provider shim is unsupported"
    );
    let mut support = Vec::new();
    let mut bind = |p: &Path| -> Result<()> {
        let p = p
            .canonicalize()
            .context("fixed provider support file unavailable")?;
        support.push((p.clone(), provider_file_digest(&p)?));
        Ok(())
    };
    if name == "corepack" {
        ensure!(
            env::var_os("NODE_OPTIONS").is_none()
                && env::var_os("NODE_PATH").is_none()
                && env::var_os("NODE_COMPILE_CACHE").is_none(),
            "Node delegation or external compile cache is unsupported"
        );
        let script = if entry
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("cmd"))
            && entry
                .file_stem()
                .is_some_and(|s| s.eq_ignore_ascii_case("corepack"))
        {
            bind(entry)?;
            parent.join("node_modules/corepack/dist/corepack.js")
        } else if entry.ends_with("corepack/dist/corepack.js") {
            entry.to_owned()
        } else {
            bail!(
                "unknown Corepack entrypoint; a fixed corepack/dist/corepack.js package is required"
            )
        };
        let canonical = script.canonicalize()?;
        ensure!(
            canonical.ends_with("corepack/dist/corepack.js"),
            "redirected Corepack package entry"
        );
        ensure!(
            provider_file_digest(&canonical)?
                == "3655bc798f300951f2070fee411b337d626b0c3ae80c2d24c46ccac4595d4bf9",
            "unknown Corepack entry script"
        );
        bind(&canonical)?;
        bind(&canonical.parent().unwrap().join("lib/corepack.cjs"))?;
        let adjacent = parent.join("node.exe");
        let node = if cfg!(windows) && adjacent.is_file() {
            adjacent
        } else {
            crate::process::resolve_executable("node").context("Node unavailable")?
        }
        .canonicalize()?;
        ensure!(
            native_binary(&node)? && !node.with_extension("shim").exists(),
            "native Node interpreter unavailable"
        );
        return Ok((node, vec![node_script_argument(&canonical)?], support));
    }
    if matches!(name, "conda" | "poetry") {
        // A Python console shim never runs. Reconstruct the fixed isolated module call.
        let dir = parent
            .file_name()
            .context("unknown Python install layout")?;
        ensure!(
            dir.eq_ignore_ascii_case("Scripts") || dir == "bin",
            "unknown Python provider layout"
        );
        let install = parent
            .parent()
            .context("unknown Python installation root")?;
        let (python, site) = if cfg!(windows) {
            ensure!(
                native_binary(entry)?
                    && entry
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("exe")),
                "custom Python wrapper is unsupported"
            );
            (
                if name == "conda" {
                    install.join("python.exe")
                } else {
                    parent.join("python.exe")
                },
                install.join("Lib/site-packages"),
            )
        } else {
            let lib = std::fs::read_dir(install.join("lib"))?
                .filter_map(|e| e.ok())
                .map(|e| e.path().join("site-packages"))
                .filter(|p| p.join(name).is_dir())
                .collect::<Vec<_>>();
            ensure!(lib.len() == 1, "unknown Python module installation layout");
            (parent.join("python"), lib[0].clone())
        };
        ensure!(native_binary(&python)?, "Python interpreter is unavailable");
        bind(entry)?;
        // venv's redirector reads the base interpreter from this file on Windows.
        if name == "poetry" {
            let cfg = install.join("pyvenv.cfg");
            bind(&cfg)?;
            let data = std::fs::read_to_string(cfg)?;
            ensure!(
                data.lines().any(|s| s
                    .trim()
                    .eq_ignore_ascii_case("include-system-site-packages = false")),
                "shared Python package configuration is unsupported"
            );
            let home = data
                .lines()
                .find_map(|s| s.strip_prefix("home = "))
                .context("base interpreter unavailable")?;
            let base = Path::new(home).join(if cfg!(windows) {
                "python.exe"
            } else {
                "python3"
            });
            bind(&base)?;
        }
        bind(&site.join(name).join("__main__.py"))?;
        if name == "conda" {
            bind(&site.join("conda/cli/main_clean.py"))?;
        } else {
            bind(&site.join("poetry/console/commands/cache/clear.py"))?;
            bind(&site.join("poetry/config/config.py"))?;
        }
        return Ok((
            python,
            ["-I", "-B", "-X", "utf8", "-m", name, "--no-plugins"]
                .map(str::to_owned)
                .to_vec(),
            support,
        ));
    }
    ensure!(
        native_binary(entry)?
            && entry
                .file_stem()
                .is_some_and(|s| s.eq_ignore_ascii_case(name)),
        "custom provider wrapper is unsupported"
    );
    if name == "dotnet" {
        ensure!(
            [
                "DOTNET_STARTUP_HOOKS",
                "DOTNET_ADDITIONAL_DEPS",
                "DOTNET_SHARED_STORE",
                "DOTNET_HOST_PATH"
            ]
            .iter()
            .all(|key| env::var_os(key).is_none()),
            "delegated .NET host configuration is unsupported"
        );
    }
    Ok((entry.to_owned(), vec![], support))
}
