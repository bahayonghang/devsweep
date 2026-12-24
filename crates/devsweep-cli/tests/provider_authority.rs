//! Real CLI/process/provider authority roundtrips against disposable fixtures.
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

struct Fixture {
    _dir: TempDir,
    root: PathBuf,
    bin: PathBuf,
    home: PathBuf,
    environment: Vec<(String, std::ffi::OsString)>,
    recorded_native_owner: bool,
}

#[cfg(windows)]
#[test]
fn developer_cache_partial_scan_shows_each_refusal_in_both_languages() {
    let fixture = Fixture::new("unused", "1.0", None);
    let local = fixture.home.join("AppData/Local");
    let layouts = [
        ("windows.node_gyp.headers", "node-gyp/Cache/22.14.0"),
        (
            "windows.electron.downloads",
            "electron/Cache/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        ),
        ("windows.tsserver.typings", "Microsoft/TypeScript/5.9"),
        (
            "windows.pyinstaller.bincache",
            "pyinstaller/bincache01py31264bit",
        ),
    ];
    for (_, path) in layouts {
        fs::create_dir_all(local.join(path)).unwrap();
    }
    let scan = ["clean", "scan", "--scope", "global"];
    for (language, label) in [("en", "Ownership unresolved"), ("zh-CN", "归属未确认")] {
        let output = fixture.run(&[&scan[..], &["--language", language]].concat());
        assert_eq!(
            output.status.code(),
            Some(5),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = std::str::from_utf8(&output.stdout).unwrap();
        for (id, _) in layouts {
            assert!(
                text.lines()
                    .any(|line| line.contains(id) && line.contains(label)),
                "{id}"
            );
        }
    }
    let output = fixture.run(&[&scan[..], &["--format", "json"]].concat());
    assert_eq!(output.status.code(), Some(5));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    for (id, path) in layouts {
        let unit = report["data"]["health"]["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|unit| unit["id"] == id)
            .expect(id);
        assert_eq!(unit["status"], "ownership_unknown");
        assert_eq!(unit["target_count"], 0);
        assert_eq!(Path::new(unit["path"].as_str().unwrap()), local.join(path));
        assert!(
            report["data"]["plan"]["targets"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["rule_id"] != id)
        );
    }
}

impl Fixture {
    fn new(name: &str, version: &str, script: Option<&str>) -> Self {
        let dir = TempDir::new().expect("fixture");
        // macOS temp lives under the /var symlink. Walk the resolved directory
        // so ancestor checks see /private/var, which is not a symlink.
        #[cfg(unix)]
        let root = dir.path().canonicalize().expect("canonical fixture");
        #[cfg(not(unix))]
        let root = dir.path().to_path_buf();
        let bin = root.join("tools 空格");
        let home = root.join("home");
        let cache = root.join("cache warning 空格");
        let build_cache = root.join("build cache 空格");
        for path in [&bin, &home, &cache, &build_cache, &cache.join("cache")] {
            fs::create_dir_all(path).expect("directory");
        }
        fs::write(cache.join("sentinel"), "must remain").expect("sentinel");
        fs::write(
            bin.join("provider.json"),
            serde_json::to_vec(&json!({"version":version,"cache":cache,"build_cache":build_cache}))
                .expect("JSON"),
        )
        .expect("fixture config");
        if let Some(script) = script {
            #[cfg(windows)]
            fs::write(
                bin.join(format!("{name}.cmd")),
                "THIS SHIM MUST NEVER BE EXECUTED",
            )
            .expect("shim");
            let entry = bin.join(script);
            fs::create_dir_all(entry.parent().expect("parent")).expect("script directory");
            fs::write(&entry, "#!/usr/bin/env node\n// fixed entrypoint\n").expect("script");
            #[cfg(unix)]
            std::os::unix::fs::symlink(&entry, bin.join(name))
                .expect("standard package bin symlink");
            fs::copy(
                env!("CARGO_BIN_EXE_process_fixture"),
                bin.join(format!("node{}", std::env::consts::EXE_SUFFIX)),
            )
            .expect("native fixture");
        } else {
            fs::copy(
                env!("CARGO_BIN_EXE_process_fixture"),
                bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
            )
            .expect("native fixture");
        }
        Self {
            _dir: dir,
            root,
            bin,
            home,
            environment: vec![],
            recorded_native_owner: false,
        }
    }
    fn run(&self, args: &[&str]) -> Output {
        self.run_with_env(args, &[])
    }
    fn run_with_env(&self, args: &[&str], environment: &[(&str, &str)]) -> Output {
        let mut command = if self.recorded_native_owner {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args([
                    "--exact",
                    "recorded_native_owner_cli",
                    "--ignored",
                    "--quiet",
                    "--nocapture",
                ])
                .env(
                    "DEVSWEEP_TEST_OWNER_ARGS",
                    serde_json::to_string(args).unwrap(),
                )
                .env("DEVSWEEP_TEST_OWNER_ROOT", &self.root);
            command
        } else {
            let mut command = Command::new(env!("CARGO_BIN_EXE_devsweep"));
            command.args(args);
            command
        };
        let mut output = command
            .env("PATH", &self.bin)
            .env("USERPROFILE", &self.home)
            .env("HOME", &self.home)
            .env("APPDATA", self.home.join("AppData/Roaming"))
            .env("LOCALAPPDATA", self.home.join("AppData/Local"))
            .env("PROGRAMDATA", self.home.join("ProgramData"))
            .env_remove("CARGO_HOME")
            .env_remove("NPM_CONFIG_USERCONFIG")
            .env_remove("NPM_CONFIG_GLOBALCONFIG")
            .env_remove("UV_CONFIG_FILE")
            .env_remove("PIP_CONFIG_FILE")
            .env_remove("GOENV")
            .env_remove("YARN_CONFIG")
            .env_remove("YARN_YARN_PATH")
            .env_remove("yarn_yarn_path")
            .env_remove("yarn_rc_filename")
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("YARN_RC_FILENAME", "fixture-yarn.yml")
            .env("TEMP", &self.root)
            .env("TMP", &self.root)
            .env("TMPDIR", &self.root)
            .envs(
                self.environment
                    .iter()
                    .map(|(key, value)| (key.as_str(), value)),
            )
            .envs(environment.iter().copied())
            .current_dir(&self.home)
            .output()
            .expect("CLI process");
        if self.recorded_native_owner {
            let end = output
                .stdout
                .windows(CLI_START.len())
                .position(|b| b == CLI_START)
                .expect("fixture dispatcher started")
                + CLI_START.len();
            output.stdout.drain(..end);
        }
        output
    }
    fn json(&self, args: &[&str]) -> Value {
        let result = self.run(args);
        assert!(
            result.status.success(),
            "{args:?}: {} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice(&result.stdout).expect("one JSON document")
    }
    fn plan(&self, rule: &str) -> PathBuf {
        self.plan_with_scan_codes(rule, &[0])
    }

    fn plan_with_scan_codes(&self, rule: &str, codes: &[i32]) -> PathBuf {
        let observation = self.root.join("observation.json");
        let output = self.run(&["clean", "scan", "--scope", "global", "--format", "json"]);
        assert!(
            output
                .status
                .code()
                .is_some_and(|code| codes.contains(&code)),
            "scan: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let document: Value = serde_json::from_slice(&output.stdout).expect("scan");
        fs::write(&observation, output.stdout).expect("observation");
        let target = document["data"]["plan"]["targets"]
            .as_array()
            .expect("targets")
            .iter()
            .find(|target| target["rule_id"] == rule)
            .expect("provider target");
        let plan = self.root.join("plan.json");
        let result = self.run(&[
            "clean",
            "plan",
            "--observation",
            observation.to_str().unwrap(),
            "--select",
            target["id"].as_str().unwrap(),
            "--output",
            plan.to_str().unwrap(),
        ]);
        assert!(
            result.status.success(),
            "plan: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        plan
    }
    fn preview(&self, plan: &Path) -> String {
        let value = self.json(&[
            "clean",
            "preview",
            "--plan",
            plan.to_str().unwrap(),
            "--format",
            "json",
        ]);
        value["data"]["digest"]
            .as_str()
            .expect("preview digest")
            .to_string()
    }
    fn execute(&self, plan: &Path, digest: &str) -> Output {
        self.run(&[
            "clean",
            "execute",
            "--plan",
            plan.to_str().unwrap(),
            "--preview-digest",
            digest,
            "--confirm",
            "--format",
            "json",
        ])
    }
}

#[test]
fn preview_marks_owner_commands_irreversible_without_dispatch_or_audit() {
    let fixture = Fixture::new("uv", "uv 0.9.0", None);
    let plan = fixture.plan("uv.cache.clean");
    let digest = fixture.preview(&plan);
    for (language, command, trash) in [
        ("en", "Owner command (irreversible)", "Move to Recycle Bin"),
        ("zh-CN", "工具清理命令（不可撤销）", "移入回收站"),
    ] {
        let output = fixture.run(&[
            "--language",
            language,
            "clean",
            "preview",
            "--plan",
            plan.to_str().unwrap(),
        ]);
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(output.status.success(), "{text}");
        assert!(text.contains(command) && !text.contains(trash), "{text}");
        assert!(
            text.contains("uv.cache.clean") && text.contains(&digest),
            "{text}"
        );
    }
    assert!(!fixture.bin.join("invoked.json").exists());
    assert!(
        !fixture
            .home
            .join("AppData/Local/DevSweep/audit/v1/clean.jsonl")
            .exists()
    );
    assert!(fixture.root.join("cache warning 空格/sentinel").is_file());
}

#[test]
fn standard_native_providers_roundtrip_and_preserve_cache_sentinels() {
    for (name, version, script, rule) in [
        (
            "npm",
            "11.0.0",
            Some("node_modules/npm/bin/npm-cli.js"),
            "npm.cache.clean",
        ),
        (
            "pnpm",
            "10.0.0",
            Some("node_modules/pnpm/bin/pnpm.cjs"),
            "pnpm.store.prune",
        ),
        (
            "yarn",
            "1.22.22",
            Some("node_modules/yarn/bin/yarn.js"),
            "yarn.cache.clean.classic",
        ),
        (
            "yarn",
            "4.0.0",
            Some("node_modules/yarn/bin/yarn.js"),
            "yarn.cache.clean.modern",
        ),
        (
            "py",
            "pip 25.0 from fixture (python 3.13)",
            None,
            "pip.cache.purge",
        ),
        (
            "go",
            "go version go1.26.0 windows/amd64",
            None,
            "go.mod_cache.clean",
        ),
        (
            "go",
            "go version go1.26.0 windows/amd64",
            None,
            "go.build_cache.clean",
        ),
        ("uv", "uv 0.9.0", None, "uv.cache.clean"),
        ("bun", "1.3.0", None, "bun.cache.clean"),
    ] {
        let fixture = Fixture::new(name, version, script);
        let plan = fixture.plan(rule);
        let digest = fixture.preview(&plan);
        let result = fixture.execute(&plan, &digest);
        assert!(
            result.status.success(),
            "{name}: {} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            fixture.bin.join("invoked.json").is_file(),
            "owner command was dispatched"
        );
        assert!(fixture.root.join("cache warning 空格/sentinel").is_file());
    }
}

#[test]
fn production_preview_rejects_replaced_shim_script_node_and_configuration() {
    for changed in [
        #[cfg(windows)]
        "npm.cmd",
        "node_modules/npm/bin/npm-cli.js",
        if cfg!(windows) { "node.exe" } else { "node" },
        "config",
    ] {
        let fixture = Fixture::new("npm", "11.0.0", Some("node_modules/npm/bin/npm-cli.js"));
        let config = fixture.home.join(".npmrc");
        fs::write(&config, "cache=before\n//registry/:_authToken=not-hashed\n").expect("config");
        let plan = fixture.plan("npm.cache.clean");
        let digest = fixture.preview(&plan);
        if changed == "config" {
            fs::write(&config, "cache=after\n//registry/:_authToken=not-hashed\n")
                .expect("config drift");
        } else {
            use std::io::Write;
            fs::OpenOptions::new()
                .append(true)
                .open(fixture.bin.join(changed))
                .expect("same path")
                .write_all(b"changed")
                .expect("replace identity");
        }
        let output = fixture.execute(&plan, &digest);
        assert!(
            !output.status.success(),
            "stale {changed} authority accepted"
        );
        assert!(
            !fixture.bin.join("invoked.json").exists(),
            "no simulated cleanup occurred"
        );
        assert!(fixture.root.join("cache warning 空格/sentinel").is_file());
    }
}

#[test]
fn yarn_custom_rc_content_is_bound_and_delegation_is_unavailable_during_scan() {
    let fixture = Fixture::new("yarn", "4.0.0", Some("node_modules/yarn/bin/yarn.js"));
    let config = fixture.home.join("fixture-yarn.yml");
    fs::write(&config, "globalFolder: before\nnpmAuthToken: retained\n").unwrap();
    let plan = fixture.plan("yarn.cache.clean.modern");
    let digest = fixture.preview(&plan);
    fs::write(&config, "globalFolder: after\nnpmAuthToken: retained\n").unwrap();
    assert!(!fixture.execute(&plan, &digest).status.success());
    assert!(!fixture.bin.join("invoked.json").exists());
    for declaration in ["yarnPath: delegate.cjs", "yarn-path \"delegate.js\""] {
        fs::write(&config, declaration).unwrap();
        let output = fixture.run(&["clean", "scan", "--scope", "global", "--format", "json"]);
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        let yarn = document["data"]["health"]["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|unit| unit["id"] == "yarn")
            .unwrap();
        assert_eq!(yarn["status"], "unsupported");
        assert!(yarn["detail"].as_str().unwrap().contains("delegation"));
        assert!(
            !document["data"]["plan"]["targets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|target| target["rule_id"].as_str().unwrap().starts_with("yarn."))
        );
    }
    fs::write(&config, "globalFolder: after\n").unwrap();
    fs::write(
        fixture.home.join("lowercase-rc.yml"),
        "  yarnPath: delegate.cjs\n",
    )
    .unwrap();
    for environment in [
        ("YARN_YARN_PATH", "delegate.cjs"),
        ("yarn_yarn_path", "delegate.cjs"),
        ("yarn_rc_filename", "lowercase-rc.yml"),
    ] {
        let output = fixture.run_with_env(
            &["clean", "scan", "--scope", "global", "--format", "json"],
            &[environment],
        );
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        let yarn = document["data"]["health"]["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|unit| unit["id"] == "yarn")
            .unwrap();
        assert_eq!(yarn["status"], "unsupported");
        assert!(
            yarn["detail"].as_str().unwrap().contains("delegation")
                || yarn["detail"].as_str().unwrap().contains("conflicting")
        );
    }
}

#[test]
fn yarn_classic_config_sources_bind_content_and_refuse_delegation_before_queries() {
    for source in [
        ".config/yarn/config",
        #[cfg(windows)] // Unix returns ENOTDIR for the preceding nested config path.
        ".config/yarn",
        ".yarn/config",
        "platform-config",
        "YARN_CONFIG",
    ] {
        let mut fixture = Fixture::new("yarn", "1.22.22", Some("node_modules/yarn/bin/yarn.js"));
        let config = match source {
            "platform-config" => {
                #[cfg(windows)]
                let path = fixture.home.join("AppData/Local/Yarn/Config");
                #[cfg(unix)]
                let path = {
                    fixture.environment.push((
                        "XDG_CONFIG_HOME".into(),
                        fixture.home.join("xdg").into_os_string(),
                    ));
                    fixture.home.join("xdg/yarn")
                };
                path
            }
            "YARN_CONFIG" => {
                let path = fixture.home.join("custom-classic.rc");
                fixture
                    .environment
                    .push(("YARN_CONFIG".into(), path.clone().into_os_string()));
                path
            }
            _ => fixture.home.join(source),
        };
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        fs::write(&config, "cache-folder before\nnpmAuthToken retained\n").unwrap();
        let plan = fixture.plan("yarn.cache.clean.classic");
        let digest = fixture.preview(&plan);
        fs::write(&config, "cache-folder after\nnpmAuthToken retained\n").unwrap();
        assert!(
            !fixture.execute(&plan, &digest).status.success(),
            "{source}: same-path configuration drift must reject the old digest"
        );
        assert!(!fixture.bin.join("invoked.json").exists());
        let call_log = fixture.bin.join("provider-calls.jsonl");
        for declaration in [
            "yarn-path delegate.js",
            "yarnPath: delegate.cjs",
            "--cwd another-project",
            "--use-yarnrc another.rc",
            "--cache.cache-folder another-cache",
        ] {
            fs::write(&config, declaration).unwrap();
            let calls = fs::read(&call_log).unwrap();
            let scan = fixture.run(&["clean", "scan", "--scope", "global", "--format", "json"]);
            let document: Value = serde_json::from_slice(&scan.stdout).unwrap();
            let coverage = document["data"]["health"]["coverage"]
                .as_array()
                .unwrap()
                .iter()
                .find(|unit| unit["id"] == "yarn")
                .unwrap();
            assert_eq!(coverage["status"], "unsupported", "{source}: {declaration}");
            assert!(
                !document["data"]["plan"]["targets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|target| target["rule_id"].as_str().unwrap().starts_with("yarn."))
            );
            let preview = fixture.run(&[
                "clean",
                "preview",
                "--plan",
                plan.to_str().unwrap(),
                "--format",
                "json",
            ]);
            assert!(!preview.status.success(), "{source}: {declaration}");
            assert_eq!(
                fs::read(&call_log).unwrap(),
                calls,
                "{source}: {declaration} must refuse discovery and preview before any provider invocation"
            );
            assert!(!fixture.bin.join("invoked.json").exists());
        }
        assert_eq!(
            fs::read_to_string(fixture.root.join("cache warning 空格/sentinel")).unwrap(),
            "must remain"
        );
    }
    let fixture = Fixture::new("yarn", "1.22.22", Some("node_modules/yarn/bin/yarn.js"));
    let output = fixture.run_with_env(
        &["clean", "scan", "--scope", "global", "--format", "json"],
        &[("YARN_CONFIG", "relative.rc")],
    );
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    let coverage = document["data"]["health"]["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|unit| unit["id"] == "yarn")
        .unwrap();
    assert_eq!(coverage["status"], "unsupported");
    assert!(coverage["detail"].as_str().unwrap().contains("relative"));
    assert!(!fixture.bin.join("provider-calls.jsonl").exists());
}

#[test]
#[cfg(windows)]
fn all_provider_config_sources_bind_nonsecret_content_without_binding_credentials() {
    for (name, version, script, rule, relative, before, after) in [
        (
            "npm",
            "11.0.0",
            Some("node_modules/npm/bin/npm-cli.js"),
            "npm.cache.clean",
            ".npmrc",
            "cache=before",
            "cache=after",
        ),
        (
            "pnpm",
            "10.0.0",
            Some("node_modules/pnpm/bin/pnpm.cjs"),
            "pnpm.store.prune",
            ".npmrc",
            "store-dir=before",
            "store-dir=after",
        ),
        (
            "py",
            "pip 25.0 from fixture (python 3.13)",
            None,
            "pip.cache.purge",
            "AppData/Roaming/pip/pip.ini",
            "[global]\ncache-dir=before",
            "[global]\ncache-dir=after",
        ),
        (
            "yarn",
            "4.0.0",
            Some("node_modules/yarn/bin/yarn.js"),
            "yarn.cache.clean.modern",
            ".yarnrc.yml",
            "globalFolder: before",
            "globalFolder: after",
        ),
        (
            "go",
            "go version go1.26.0 windows/amd64",
            None,
            "go.mod_cache.clean",
            "AppData/Roaming/go/env",
            "GOMODCACHE=before",
            "GOMODCACHE=after",
        ),
        (
            "uv",
            "uv 0.9.0",
            None,
            "uv.cache.clean",
            "AppData/Roaming/uv/uv.toml",
            "cache-dir='before'",
            "cache-dir='after'",
        ),
        (
            "bun",
            "1.3.0",
            None,
            "bun.cache.clean",
            ".bunfig.toml",
            "[install.cache]\ndir='before'",
            "[install.cache]\ndir='after'",
        ),
    ] {
        let fixture = Fixture::new(name, version, script);
        let config = fixture.home.join(relative);
        fs::create_dir_all(config.parent().expect("parent")).expect("configuration directory");
        fs::write(&config, before).expect("configuration");
        let plan = fixture.plan(rule);
        let digest = fixture.preview(&plan);
        fs::write(config, after).expect("same-path config replacement");
        assert!(
            !fixture.execute(&plan, &digest).status.success(),
            "{rule} config drift was accepted"
        );
        assert!(!fixture.bin.join("invoked.json").exists());
    }
    let fixture = Fixture::new("npm", "11.0.0", Some("node_modules/npm/bin/npm-cli.js"));
    let config = fixture.home.join(".npmrc");
    fs::write(&config, "cache=same\n//registry/:_authToken=first").expect("configuration");
    let plan = fixture.plan("npm.cache.clean");
    let digest = fixture.preview(&plan);
    fs::write(config, "cache=same\n//registry/:_authToken=second").expect("credentials update");
    assert!(
        fixture.execute(&plan, &digest).status.success(),
        "unrelated credentials must not be fingerprinted"
    );
}

#[path = "provider_authority/owner_cache.rs"]
mod owner_cache;

const CLI_START: &[u8] = b"BEGIN-DEVSWEEP-FIXTURE-STDOUT\n";

/// Runs only in a separate libtest process. Cargo supplies the recorder path
/// independently of the temporary provider installation under test.
#[test]
#[ignore = "subprocess entry for the recorded native provider fixture"]
fn recorded_native_owner_cli() {
    use std::io::Write;
    let root = PathBuf::from(std::env::var_os("DEVSWEEP_TEST_OWNER_ROOT").expect("isolated root"));
    assert_eq!(std::env::current_dir().unwrap(), root.join("home"));
    devsweep_core::process::native_owner_fixture::initialize(&root).unwrap();
    let args: Vec<String> =
        serde_json::from_str(&std::env::var("DEVSWEEP_TEST_OWNER_ARGS").unwrap()).unwrap();
    std::io::stdout().write_all(CLI_START).unwrap();
    std::io::stdout().flush().unwrap();
    devsweep::run_with_args(
        std::iter::once("devsweep".into())
            .chain(args.into_iter().map(Into::into))
            .collect(),
    )
    .unwrap();
    std::process::exit(0);
}
