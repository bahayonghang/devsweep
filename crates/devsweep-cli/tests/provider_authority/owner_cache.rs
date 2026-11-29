use super::*;

#[test]
fn command_cache_rules_are_discoverable_in_both_languages() {
    let fixture = Fixture::new("unused", "1", None);
    for (language, note) in [("en", "origin storage"), ("zh-CN", "源站存储")] {
        let result = fixture.run(&["clean", "rules", "list", "--language", language]);
        assert_eq!(result.status.code(), Some(0));
        let text = String::from_utf8(result.stdout).unwrap();
        for id in [
            "conda.tarballs",
            "poetry.pypi",
            "nuget.http",
            "nuget.temp",
            "deno.cache.inspect",
            "mise.cache.clear",
            "corepack.cache.clean",
        ] {
            assert!(text.contains(id), "missing {id}");
        }
        assert!(text.contains(note));
    }
}

struct Case {
    cli: Fixture,
    rule: &'static str,
    owner: PathBuf,
    config: PathBuf,
    args: Vec<String>,
    retained: Vec<PathBuf>,
}

fn file(root: &Path, relative: &str, bytes: &[u8]) -> PathBuf {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    path
}

fn binary(dir: &Path, name: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_process_fixture"), &path).unwrap();
    path
}

fn response(args: &[&str], answer: impl ToString) -> Value {
    json!([args, answer.to_string()])
}

fn case(name: &str, escaped: bool) -> Case {
    let (program, version, rule, action): (&str, &str, &str, &[&str]) = match name {
        "conda" => (
            "conda",
            "conda 26.10.0",
            "conda.tarballs",
            &["clean", "--tarballs", "--yes"],
        ),
        "poetry" => (
            "poetry",
            "Poetry (version 2.5.2)",
            "poetry.pypi",
            &["cache", "clear", "PyPI", "--all", "--no-interaction"],
        ),
        "http" => (
            "dotnet",
            "8.0.428",
            "nuget.http",
            &["nuget", "locals", "http-cache", "--clear"],
        ),
        "temp" => (
            "dotnet",
            "8.0.428",
            "nuget.temp",
            &["nuget", "locals", "temp", "--clear"],
        ),
        "deno" => (
            "deno",
            "deno 2.9.8 (stable, release, x86_64-pc-windows-msvc)\nv8 15.0.245.2-rusty\ntypescript 6.0.3",
            "deno.cache.inspect",
            &[],
        ),
        "mise" => (
            "mise",
            "2026.11.14 windows-x64 (2026-11-24)",
            "mise.cache.clear",
            &["cache", "clear"],
        ),
        "corepack" => (
            "corepack",
            "0.36.0",
            "corepack.cache.clean",
            &["cache", "clean"],
        ),
        _ => unreachable!(),
    };
    let mut cli = Fixture::new("unused", "1", None);
    cli.recorded_native_owner = matches!(program, "deno" | "dotnet" | "mise");
    let home = cli.home.clone();
    let outside = home.join("Documents");
    fs::create_dir_all(&outside).unwrap();
    let root = |local: &str| {
        if escaped {
            outside.clone()
        } else {
            home.join(local)
        }
    };
    let mut args = Vec::new();
    let mut answers = Vec::new();
    let mut retained = Vec::new();
    let owner = match name {
        "conda" | "poetry" => {
            let install = cli.root.join("python install");
            cli.bin = install.join(if cfg!(windows) { "Scripts" } else { "bin" });
            binary(&cli.bin, program);
            let py = if cfg!(windows) && name == "conda" {
                binary(&install, "python")
            } else {
                binary(&cli.bin, "python")
            };
            let site = install.join(if cfg!(windows) {
                "Lib/site-packages"
            } else {
                "lib/python3.13/site-packages"
            });
            file(&site, &format!("{name}/__main__.py"), b"entry");
            if name == "conda" {
                file(&site, "conda/cli/main_clean.py", b"conda clean");
                let pkgs = root(".conda/pkgs");
                let archive = "sample-1.0-0.conda";
                file(&pkgs, archive, b"archive");
                retained.extend([
                    file(&pkgs, "sample-1.0-0/info/index.json", b"keep"),
                    file(&home, ".conda/envs/keep", b"keep"),
                ]);
                answers.push(response(
                    &["info", "--json"],
                    json!({"conda_version":"26.10.0","pkgs_dirs":[pkgs]}),
                ));
                answers.push(response(&["clean","--tarballs","--dry-run","--json"],json!({"success":true,"tarballs":{"warnings":[],"pkgs_dirs":{pkgs.to_str().unwrap():[archive]},"pkg_sizes":{pkgs.to_str().unwrap():{archive:7}},"total_size":7}})));
            } else {
                let base = install.join("base");
                binary(&base, if cfg!(windows) { "python" } else { "python3" });
                file(
                    &install,
                    "pyvenv.cfg",
                    format!(
                        "home = {}\ninclude-system-site-packages = false\n",
                        base.display()
                    )
                    .as_bytes(),
                );
                file(&site, "poetry/console/commands/cache/clear.py", b"clear");
                file(&site, "poetry/config/config.py", b"config");
                let p = root(".cache/pypoetry");
                file(&p, "cache/repositories/PyPI/a/record", b"cache");
                retained.extend([
                    file(&p, "cache/repositories/Private/keep", b"keep"),
                    file(&p, "virtualenvs/keep", b"keep"),
                    file(&home, ".config/pypoetry/keep", b"keep"),
                ]);
                answers.push(response(&["config", "cache-dir"], p.display()));
                answers.push(response(&["cache", "list"], "Private\nPyPI"));
                answers.push(response(
                    &["config", "virtualenvs.path"],
                    p.join("virtualenvs").display(),
                ));
            }
            args.extend(["-I", "-B", "-X", "utf8", "-m", name, "--no-plugins"].map(String::from));
            py
        }
        "http" | "temp" => {
            file(&home, ".dotnet/8.0.428.dotnetFirstUseSentinel", b"");
            cli.environment
                .push(("DOTNET_CLI_HOME".into(), home.clone().into_os_string()));
            let sdk = cli.bin.join("sdk/8.0.428");
            for n in [
                "dotnet.dll",
                "NuGet.CommandLine.XPlat.dll",
                "NuGet.Commands.dll",
                "NuGet.Common.dll",
                "NuGet.Configuration.dll",
            ] {
                file(&sdk, n, b"assembly");
            }
            let http = home.join(if cfg!(windows) {
                "AppData/Local/NuGet/v3-cache"
            } else {
                ".local/share/NuGet/v3-cache"
            });
            let temp_root = home.join(if cfg!(windows) {
                "AppData/Local/Temp"
            } else {
                ".cache/tmp"
            });
            fs::create_dir_all(&temp_root).unwrap();
            for key in ["TEMP", "TMP", "TMPDIR"] {
                cli.environment
                    .push((key.into(), temp_root.clone().into_os_string()));
            }
            let temp = temp_root.join(if cfg!(windows) {
                "NuGetScratch".into()
            } else {
                format!("NuGetScratch{}", std::env::var("USER").unwrap())
            });
            for (key, path) in [
                ("http-cache", http),
                ("temp", temp),
                ("global-packages", home.join(".nuget/packages")),
                ("plugins-cache", home.join("NuGet/plugins-cache")),
            ] {
                let p = if escaped && key == action[2] {
                    outside.clone()
                } else {
                    path
                };
                let sentinel = file(&p, "test.dat", b"keep");
                if key != action[2] {
                    retained.push(sentinel);
                }
                answers.push(response(
                    &["nuget", "locals", key, "--list"],
                    format!("{key}: {}", p.display()),
                ));
            }
            binary(&cli.bin, program)
        }
        "deno" => {
            let p = root(".cache/deno");
            retained.extend([
                file(&p, "location_data/site/keep", b"keep"),
                file(&p, "runtime/keep", b"keep"),
            ]);
            answers.push(response(&["info","--json"],json!({"version":1,"denoVersion":"2.9.8","denoDir":p,"originStorage":p.join("location_data"),"modulesCache":p.join("remote"),"npmCache":p.join("npm"),"typescriptCache":p.join("gen"),"registryCache":p.join("registries"),"webCacheStorage":p.join("location_data/web_cache")})));
            binary(&cli.bin, program)
        }
        "mise" => {
            let p = root(".cache/mise");
            let state = home.join(".local/state/mise");
            file(&p, "node/download", b"cache");
            file(&state, "incomplete-installs/.migrated", b"");
            cli.environment
                .push(("MISE_CACHE_DIR".into(), p.clone().into_os_string()));
            for leaf in ["env-cache/data", "task-artifacts/task"] {
                file(&state, leaf, b"cache");
            }
            retained.extend([
                file(&home, ".local/share/mise/installs/node/bin/node", b"keep"),
                file(&home, ".config/mise/config.toml", b"keep"),
                file(&state, "history/keep", b"keep"),
            ]);
            for (key, path) in [
                ("MISE_STATE_DIR", state),
                ("MISE_DATA_DIR", home.join(".local/share/mise")),
                ("MISE_CONFIG_DIR", home.join(".config/mise")),
            ] {
                cli.environment.push((key.into(), path.into_os_string()));
            }
            answers.push(response(&["cache", "path"], p.display()));
            answers.push(response(
                &["settings", "get", "task.cache_dir"],
                p.join("task-artifacts").display(),
            ));
            binary(&cli.bin, program)
        }
        "corepack" => {
            let entry=file(&cli.bin,"node_modules/corepack/dist/corepack.js",b"#!/usr/bin/env node\nprocess.env.COREPACK_ENABLE_DOWNLOAD_PROMPT??='0';\nrequire('module').enableCompileCache?.();\nrequire('./lib/corepack.cjs').runMain(process.argv.slice(2));");
            file(
                &cli.bin,
                "node_modules/corepack/dist/lib/corepack.cjs",
                b"bound implementation",
            );
            #[cfg(windows)]
            // Stock Windows launcher from Corepack 0.36.0 shims/nodewin.
            file(&cli.bin,"corepack.cmd",concat!(
                    "@SETLOCAL\r\n",
                    "@IF EXIST \"%~dp0\\node.exe\" (\r\n",
                    "  \"%~dp0\\node.exe\"  \"%~dp0\\node_modules\\corepack\\dist\\corepack.js\" %*\r\n",
                    ") ELSE (\r\n",
                    "  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n",
                    "  node  \"%~dp0\\node_modules\\corepack\\dist\\corepack.js\" %*\r\n",
                    ")\r\n",
                ).as_bytes());
            #[cfg(unix)]
            std::os::unix::fs::symlink(&entry, cli.bin.join("corepack")).unwrap();
            let p = root(".cache/node/corepack");
            let yarn = p.join("v1/yarn/4.11.0");
            file(&yarn, "yarn.js", b"abc");
            file(&yarn,".corepack",br#"{"locator":{"name":"yarn","reference":"4.11.0"},"bin":["yarn","yarnpkg"],"hash":"sha512.ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"}"#);
            retained.extend([
                file(&p, "lastKnownGood.json", b"keep"),
                file(&home, ".config/node/keep", b"keep"),
            ]);
            cli.environment
                .push(("COREPACK_HOME".into(), p.into_os_string()));
            args.push(
                entry
                    .components()
                    .collect::<PathBuf>()
                    .display()
                    .to_string(),
            );
            binary(&cli.bin, "node")
        }
        _ => unreachable!(),
    };
    let config = owner.parent().unwrap().join("provider.json");
    let missing = cli.root.join("missing-cache");
    fs::write(
        &config,
        serde_json::to_vec(&json!({"version":version,"cache":missing,"answers":answers})).unwrap(),
    )
    .unwrap();
    args.extend(action.iter().map(|s| s.to_string()));
    Case {
        cli,
        rule,
        owner,
        config,
        args,
        retained,
    }
}

#[cfg(windows)]
fn analyze_owner_selection(
    c: &Case,
    root: &Path,
    relative: &[&str],
    expected_owners: &[Option<&str>],
) -> (PathBuf, Vec<u64>) {
    let scan = c.cli.json(&[
        "analyze",
        "scan",
        "--root",
        root.to_str().unwrap(),
        "--format",
        "json",
    ]);
    let nodes = scan["data"]["nodes"].as_array().unwrap();
    let mut ids = Vec::new();
    for (&path, &owner) in relative.iter().zip(expected_owners) {
        let mut id = 0u64;
        for part in path.split('/') {
            id = nodes
                .iter()
                .find(|n| n["parent_id"] == id && n["name"] == part)
                .unwrap()["id"]
                .as_u64()
                .unwrap();
        }
        assert_eq!(
            nodes.iter().find(|n| n["id"] == id).unwrap()["clean_rule_id"].as_str(),
            owner,
            "{path}"
        );
        ids.push(id);
    }
    let snap = c.cli.root.join("analysis.json");
    fs::write(&snap, serde_json::to_vec(&scan).unwrap()).unwrap();
    let plan = c.cli.root.join("analysis-plan.json");
    let mut args = vec![
        "analyze",
        "trash-plan",
        "--snapshot",
        snap.to_str().unwrap(),
        "--output",
        plan.to_str().unwrap(),
    ];
    let selectors: Vec<_> = ids.iter().map(u64::to_string).collect();
    for value in &selectors {
        args.extend(["--select", value]);
    }
    let result = c.cli.run(&args);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    (plan, ids)
}

#[cfg(windows)]
#[test]
fn analyze_conda_uses_the_verified_tarball_list_and_rereads_it_at_preview() {
    let c = case("conda", false);
    let root = c.cli.home.join(".conda");
    file(&root, "pkgs/unlisted.conda", b"another");
    let overview = c.cli.json(&["analyze", "overview", "--format", "json"]);
    let row = overview["data"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["rule_id"] == c.rule)
        .unwrap();
    assert_eq!(row["size"], json!({"status":"measured","bytes":7}));
    let (plan, ids) = analyze_owner_selection(
        &c,
        &root,
        &[
            "pkgs/sample-1.0-0.conda",
            "pkgs",
            "pkgs/sample-1.0-0/info/index.json",
            "pkgs/unlisted.conda",
        ],
        &[Some(c.rule), None, None, None],
    );
    let preview = || {
        c.cli.json(&[
            "analyze",
            "trash-preview",
            "--plan",
            plan.to_str().unwrap(),
            "--format",
            "json",
        ])["data"]
            .clone()
    };
    let first = preview();
    assert_eq!(first["items"].as_array().unwrap().len(), 2);
    for id in &ids[..2] {
        assert!(
            first["refused"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["node_id"] == *id && r["rule_id"] == c.rule)
        );
    }
    let mut config: Value = serde_json::from_slice(&fs::read(&c.config).unwrap()).unwrap();
    let answers = config["answers"].as_array_mut().unwrap();
    let answer = answers.iter_mut().find(|row| row[0][0] == "clean").unwrap();
    let mut response: Value = serde_json::from_str(answer[1].as_str().unwrap()).unwrap();
    let tarballs = &mut response["tarballs"];
    let name = tarballs["pkgs_dirs"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    tarballs["pkgs_dirs"][&name]
        .as_array_mut()
        .unwrap()
        .push(json!("unlisted.conda"));
    tarballs["pkg_sizes"][&name]["unlisted.conda"] = json!(7);
    tarballs["total_size"] = json!(14);
    answer[1] = json!(response.to_string());
    fs::write(&c.config, serde_json::to_vec(&config).unwrap()).unwrap();
    let latest = preview();
    assert_ne!(first["digest"], latest["digest"]);
    assert_eq!(latest["items"].as_array().unwrap().len(), 1);
    assert_eq!(latest["items"][0]["node_id"], ids[2]);
    assert!(
        latest["refused"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["node_id"] == ids[3] && r["rule_id"] == c.rule)
    );
}

#[cfg(windows)]
#[test]
fn analyze_mise_covers_both_reviewed_state_directories_and_keeps_history_independent() {
    let c = case("mise", false);
    let (plan, ids) = analyze_owner_selection(
        &c,
        &c.cli.home.join(".local/state"),
        &[
            "mise/env-cache/data",
            "mise/task-artifacts/task",
            "mise",
            "mise/history/keep",
        ],
        &[Some(c.rule), Some(c.rule), None, None],
    );
    let preview = c.cli.json(&[
        "analyze",
        "trash-preview",
        "--plan",
        plan.to_str().unwrap(),
        "--format",
        "json",
    ]);
    let data = &preview["data"];
    assert_eq!(data["items"].as_array().unwrap().len(), 1);
    assert_eq!(data["items"][0]["node_id"], ids[3]);
    for id in &ids[..3] {
        assert!(
            data["refused"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["node_id"] == *id && r["rule_id"] == c.rule)
        );
    }
}

const PROVIDERS: &[&str] = &[
    "conda", "poetry", "http", "temp", "deno", "mise", "corepack",
];

fn coverage(c: &Case) -> Value {
    let out = c
        .cli
        .run(&["clean", "scan", "--scope", "global", "--format", "json"]);
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    let row = doc["data"]["health"]["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == c.rule)
        .unwrap()
        .clone();
    assert!(
        doc["data"]["plan"]["targets"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["rule_id"] != c.rule)
    );
    assert!(!c.owner.parent().unwrap().join("dispatch.json").exists());
    for keep in &c.retained {
        assert_eq!(fs::read(keep).unwrap(), b"keep");
    }
    row
}

#[test]
fn owner_cache_roundtrips_bind_native_program_fixed_arguments_and_preserve_sentinels() {
    for name in PROVIDERS {
        let c = case(name, false);
        if *name == "deno" {
            let row = coverage(&c);
            for (lang, reason) in [("en", "origin storage"), ("zh-CN", "源站存储")] {
                let output = c
                    .cli
                    .run(&["clean", "scan", "--scope", "global", "--language", lang]);
                assert!(
                    String::from_utf8(output.stdout)
                        .unwrap()
                        .lines()
                        .any(|s| s.contains(c.rule) && s.contains(reason))
                );
            }
            assert_eq!(row["status"], "unsupported");
            assert!(row["detail"].as_str().unwrap().contains("origin storage"));
            continue;
        }
        let plan = c.cli.plan_with_scan_codes(c.rule, &[0, 5]);
        let digest = c.cli.preview(&plan);
        let out = c.cli.execute(&plan, &digest);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        let record: Value = serde_json::from_slice(
            &fs::read(c.owner.parent().unwrap().join("dispatch.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            Path::new(record["program"].as_str().unwrap())
                .canonicalize()
                .unwrap(),
            c.owner.canonicalize().unwrap()
        );
        assert_eq!(record["args"], json!(c.args));
        for keep in c.retained {
            assert_eq!(fs::read(keep).unwrap(), b"keep");
        }
    }
}

#[test]
fn every_owner_reports_missing_unsupported_version_and_out_of_bounds_without_cleanup() {
    for name in PROVIDERS {
        let mut c = case(name, false);
        let mut j: Value = serde_json::from_slice(&fs::read(&c.config).unwrap()).unwrap();
        j["version"] = json!("unexpected release");
        fs::write(&c.config, serde_json::to_vec(&j).unwrap()).unwrap();
        assert_eq!(coverage(&c)["status"], "unsupported", "{name}");
        c.cli.bin = c.cli.root.join("empty");
        fs::create_dir_all(&c.cli.bin).unwrap();
        assert_eq!(coverage(&c)["status"], "absent", "{name}");
        let c = case(name, true);
        assert_eq!(coverage(&c)["status"], "unsupported", "{name}");
    }
}

#[test]
fn stale_entry_interpreter_support_file_configuration_or_footprint_never_dispatches() {
    use std::io::Write;
    for (name, change) in [
        ("conda", "module"),
        ("poetry", "interpreter"),
        ("http", "assembly"),
        ("http", "native_image"),
        ("mise", "native_image"),
        ("mise", "cache_path"),
        ("corepack", "script"),
        ("corepack", "bundle"),
        ("corepack", "interpreter"),
        ("corepack", "unknown_contents"),
        ("corepack", "configuration"),
    ] {
        let mut c = case(name, false);
        let plan = c.cli.plan_with_scan_codes(c.rule, &[0, 5]);
        let digest = c.cli.preview(&plan);
        match change {
            "cache_path" => {
                let mut j: Value = serde_json::from_slice(&fs::read(&c.config).unwrap()).unwrap();
                j["answers"][0][1] = json!(c.cli.home.join("Documents"));
                fs::write(&c.config, serde_json::to_vec(&j).unwrap()).unwrap();
            }
            "configuration" => {
                c.cli.environment.push((
                    "COREPACK_HOME".into(),
                    c.cli.home.join("Documents").into_os_string(),
                ));
            }
            "unknown_contents" => {
                file(
                    &c.cli.home,
                    ".cache/node/corepack/v1/yarn/4.11.0/keep.txt",
                    b"keep",
                );
            }
            _ => {
                let path = match change {
                    "module" => c
                        .cli
                        .root
                        .join("python install")
                        .join(if cfg!(windows) {
                            "Lib/site-packages"
                        } else {
                            "lib/python3.13/site-packages"
                        })
                        .join("conda/cli/main_clean.py"),
                    "assembly" => c.cli.bin.join("sdk/8.0.428/NuGet.Commands.dll"),
                    "script" => c.cli.bin.join("node_modules/corepack/dist/corepack.js"),
                    "bundle" => c
                        .cli
                        .bin
                        .join("node_modules/corepack/dist/lib/corepack.cjs"),
                    "interpreter" | "native_image" => c.owner.clone(),
                    _ => unreachable!(),
                };
                fs::OpenOptions::new()
                    .append(true)
                    .open(path)
                    .unwrap()
                    .write_all(b"change")
                    .unwrap();
            }
        }
        let log = c.owner.parent().unwrap().join("provider-calls.jsonl");
        let calls_before = (change == "native_image").then(|| fs::read(&log).unwrap());
        let out = c.cli.execute(&plan, &digest);
        if let Some(calls) = calls_before {
            assert_eq!(fs::read(log).unwrap(), calls);
        }
        assert!(!out.status.success(), "{name} {change}");
        assert!(!c.owner.parent().unwrap().join("dispatch.json").exists());
        for keep in c.retained {
            assert_eq!(fs::read(keep).unwrap(), b"keep");
        }
    }
}

#[test]
fn conda_refuses_extra_roots_and_mise_checks_each_reviewed_state_leaf() {
    let c = case("conda", false);
    let mut j: Value = serde_json::from_slice(&fs::read(&c.config).unwrap()).unwrap();
    j["answers"][0][1]=json!(json!({"conda_version":"26.10.0","pkgs_dirs":[c.cli.home.join(".conda/pkgs"),c.cli.home.join("other/pkgs")]}).to_string());
    fs::write(&c.config, serde_json::to_vec(&j).unwrap()).unwrap();
    assert!(
        coverage(&c)["detail"]
            .as_str()
            .unwrap()
            .contains("multiple")
    );
    let c = case("mise", false);
    let plan = c.cli.plan_with_scan_codes(c.rule, &[0, 5]);
    let digest = c.cli.preview(&plan);
    for lang in ["en", "zh-CN"] {
        let output = c.cli.run(&[
            "clean",
            "preview",
            "--plan",
            plan.to_str().unwrap(),
            "--language",
            lang,
        ]);
        assert!(output.status.success());
        let preview = String::from_utf8(output.stdout).unwrap();
        for leaf in ["env-cache", "task-artifacts"] {
            assert!(preview.lines().any(|line| line.trim().ends_with(leaf)));
        }
    }
    let path = c.cli.home.join(".local/state/mise/env-cache/data");
    let result = c.cli.run(&[
        "clean",
        "protect",
        "add",
        "--path",
        path.to_str().unwrap(),
        "--confirm",
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let out = c.cli.execute(&plan, &digest);
    assert!(
        !c.owner.parent().unwrap().join("dispatch.json").exists(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn unknown_native_owners_receive_no_version_or_cache_queries() {
    for name in ["deno", "mise", "http"] {
        let mut c = case(name, false);
        c.cli.recorded_native_owner = false;
        let out = c
            .cli
            .run(&["clean", "scan", "--scope", "global", "--format", "json"]);
        let data: Value = serde_json::from_slice(&out.stdout).unwrap();
        let unit = data["data"]["health"]["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == c.rule)
            .unwrap();
        assert!(
            !c.owner
                .parent()
                .unwrap()
                .join("provider-calls.jsonl")
                .exists(),
            "{name} ran before identity was established"
        );
        assert_eq!(unit["status"], "unsupported", "{name}");
        assert_eq!(unit["target_count"], 0, "{name}");
        for path in &c.retained {
            assert_eq!(fs::read(path).unwrap(), b"keep");
        }
    }
}

#[test]
fn corepack_custom_wrapper_does_not_even_receive_a_version_query() {
    let c = case("corepack", false);
    let entry = c.cli.bin.join("node_modules/corepack/dist/corepack.js");
    fs::write(entry, b"#!/usr/bin/env node\nrequire('./delegate')").unwrap();
    assert_eq!(coverage(&c)["status"], "unsupported");
    assert!(!c.cli.bin.join("provider-calls.jsonl").exists());
}

#[test]
fn identical_mise_at_a_new_path_requires_review_and_an_external_task_cache_is_unavailable() {
    let mut c = case("mise", false);
    let plan = c.cli.plan_with_scan_codes(c.rule, &[0, 5]);
    let digest = c.cli.preview(&plan);
    let new = c.cli.root.join("new tools");
    fs::create_dir(&new).unwrap();
    fs::copy(&c.owner, new.join(c.owner.file_name().unwrap())).unwrap();
    fs::copy(&c.config, new.join("provider.json")).unwrap();
    c.cli.bin = new.clone();
    let out = c.cli.execute(&plan, &digest);
    assert!(!out.status.success());
    assert!(!new.join("dispatch.json").exists());
    let mut j: Value = serde_json::from_slice(&fs::read(&c.config).unwrap()).unwrap();
    j["answers"][1][1] = json!(c.cli.home.join("Documents"));
    fs::write(new.join("provider.json"), serde_json::to_vec(&j).unwrap()).unwrap();
    assert!(
        coverage(&c)["detail"]
            .as_str()
            .unwrap()
            .contains("task cache outside")
    );
}

#[test]
fn malformed_conda_dry_run_and_unrecognized_deno_layout_have_no_cleanup_target() {
    for name in ["conda", "deno"] {
        let c = case(name, false);
        let mut j: Value = serde_json::from_slice(&fs::read(&c.config).unwrap()).unwrap();
        if name == "conda" {
            j["answers"][1][1] = json!(
                json!({"success":true,"tarballs":{"warnings":["unreadable package directory"]}})
                    .to_string()
            );
        } else {
            j["answers"][0][1]=json!(json!({"version":1,"denoVersion":"2.9.8","denoDir":c.cli.home.join(".cache/deno"),"originStorage":c.cli.home.join("Documents")}).to_string());
        }
        fs::write(&c.config, serde_json::to_vec(&j).unwrap()).unwrap();
        assert_eq!(coverage(&c)["status"], "unsupported");
    }
}

#[test]
fn empty_conda_archive_set_is_complete_and_partial_or_inconsistent_archives_are_refused() {
    let c = case("conda", false);
    let root = c.cli.home.join(".conda/pkgs");
    let mut j: Value = serde_json::from_slice(&fs::read(&c.config).unwrap()).unwrap();
    for (names, sizes, bytes, status) in [
        (json!({}), json!({}), 0, "empty"),
        (
            json!({root.to_str().unwrap():["sample-1.0-0.conda"]}),
            json!({root.to_str().unwrap():{"different.conda":7}}),
            7,
            "unsupported",
        ),
        (
            json!({root.to_str().unwrap():["downloading.conda.partial"]}),
            json!({root.to_str().unwrap():{"downloading.conda.partial":7}}),
            7,
            "unsupported",
        ),
    ] {
        j["answers"][1][1]=json!(json!({"success":true,"tarballs":{"warnings":[],"pkg_sizes":sizes,"pkgs_dirs":names,"total_size":bytes}}).to_string());
        fs::write(&c.config, serde_json::to_vec(&j).unwrap()).unwrap();
        assert_eq!(coverage(&c)["status"], status);
    }
}

#[test]
fn pending_mise_migration_is_coverage_only_before_any_probe() {
    let c = case("mise", false);
    file(&c.cli.home, ".config/mise/trusted-configs/keep", b"keep");
    assert_eq!(coverage(&c)["status"], "unsupported");
    assert!(!c.cli.bin.join("provider-calls.jsonl").exists());
}

#[cfg(windows)]
#[test]
fn unknown_corepack_shim_beside_a_real_package_is_not_a_discovery_entry() {
    let c = case("corepack", false);
    file(
        &c.cli.bin,
        "corepack.cmd",
        b"@echo off\r\ncustom-wrapper.cmd %*\r\n",
    );
    assert_eq!(coverage(&c)["status"], "unsupported");
    assert!(!c.cli.bin.join("provider-calls.jsonl").exists());
}
