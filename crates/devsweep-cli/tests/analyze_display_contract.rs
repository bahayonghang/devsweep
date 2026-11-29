use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};

struct Profile {
    temp: tempfile::TempDir,
    home: PathBuf,
    local: PathBuf,
}

impl Profile {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("fixture\u{202e} home");
        let local = home.join("AppData").join("Local");
        fs::create_dir_all(local.join("Temp")).unwrap();
        Self { temp, home, local }
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_locale(args, "en_US.UTF-8")
    }

    fn run_locale(&self, args: &[&str], locale: &str) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_devsweep"));
        command.env_clear();
        for key in ["SystemRoot", "WINDIR", "SYSTEMDRIVE", "COMSPEC", "PATHEXT"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        command
            .args(args)
            .current_dir(&self.home)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("APPDATA", &self.local)
            .env("LOCALAPPDATA", &self.local)
            .env("TEMP", self.local.join("Temp"))
            .env("TMP", self.local.join("Temp"))
            .env("TMPDIR", self.local.join("Temp"))
            .env("LC_ALL", locale)
            .env("PATH", self.home.join("no-tools"))
            .output()
            .unwrap()
    }
}

fn text(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn human_saved_roots_escape_data_and_json_preserves_it() {
    let profile = Profile::new();
    let store = profile
        .local
        .join("DevSweep/settings/clean-scan-roots-v1.json");
    fs::create_dir_all(store.parent().unwrap()).unwrap();
    let saved = profile.home.join("unavailable\u{1b}[31mroot");
    fs::write(
        &store,
        serde_json::to_vec(&json!({"schema_version":1,"roots":[saved]})).unwrap(),
    )
    .unwrap();
    let machine: Value = serde_json::from_str(&text(
        profile.run(&["clean", "roots", "list", "--format", "json"]),
    ))
    .unwrap();
    let path = machine["data"]["roots"][0]["path"].as_str().unwrap();
    assert!(path.contains('\u{202e}') && path.contains('\u{1b}'));
    for lang in ["en", "zh-CN"] {
        let human = text(profile.run(&["clean", "roots", "list", "--language", lang]));
        assert_escaped(&human, true);
        let missing = profile.run(&[
            "clean",
            "roots",
            "add",
            "--path",
            saved.to_str().unwrap(),
            "--confirm",
            "--language",
            lang,
        ]);
        assert_eq!(missing.status.code(), Some(4));
        assert_escaped(std::str::from_utf8(&missing.stderr).unwrap(), true);
    }
}

fn assert_escaped(output: &str, has_escape: bool) {
    assert!(
        !output.contains('\u{202e}') && output.contains(r"\u{202e}"),
        "{output:?}"
    );
    if has_escape {
        assert!(
            !output.contains('\u{1b}') && output.contains(r"\u{1b}"),
            "{output:?}"
        );
    }
}

#[test]
fn human_snapshot_comparison_escapes_saved_names_and_overview_escapes_roots() {
    let profile = Profile::new();
    let root = profile.home.join("tree");
    fs::create_dir(&root).unwrap();
    let scan = |output: &Path| {
        text(profile.run(&[
            "analyze",
            "scan",
            "--root",
            root.to_str().unwrap(),
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ]));
    };
    let before = profile.home.join("before.json");
    let after = profile.home.join("after.json");
    scan(&before);
    fs::write(root.join("example"), b"x").unwrap();
    scan(&after);
    let mut saved: Value = serde_json::from_slice(&fs::read(&after).unwrap()).unwrap();
    let name = "child\u{1b}[31m\u{202e}";
    saved["data"]["nodes"][1]["name"] = json!(name);
    fs::write(&after, serde_json::to_vec(&saved).unwrap()).unwrap();
    let compare = |flags: &[&str]| {
        let mut args = vec![
            "analyze",
            "compare",
            "--before",
            before.to_str().unwrap(),
            "--after",
            after.to_str().unwrap(),
        ];
        args.extend_from_slice(flags);
        text(profile.run(&args))
    };
    let machine: Value = serde_json::from_str(&compare(&["--format", "json"])).unwrap();
    assert!(
        machine["data"]["root"]
            .as_str()
            .unwrap()
            .contains('\u{202e}')
    );
    assert!(
        machine["data"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["path"].as_str().unwrap().contains(name))
    );
    for lang in ["en", "zh-CN"] {
        assert_escaped(&compare(&["--language", lang]), true);
        let overview = profile.run(&["analyze", "overview", "--language", lang]);
        assert!(matches!(overview.status.code(), Some(0 | 5)));
        assert_escaped(std::str::from_utf8(&overview.stdout).unwrap(), false);
    }
}

#[test]
fn overview_exit_matches_the_report_when_a_location_is_absent_or_unknown() {
    let profile = Profile::new();
    let uninspectable = profile.home.join(".codex");
    let check = |partial: bool| {
        for (lang, locale, label) in [
            ("en", "en_US.UTF-8", "unknown"),
            ("zh-CN", "zh_CN.UTF-8", "未知"),
        ] {
            let output = profile.run_locale(&["analyze", "overview", "--format", "json"], locale);
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["schema_version"], 1);
            assert_eq!(report["data"]["version"], 1);
            assert_eq!(
                report["outcome"],
                if partial { "partial" } else { "succeeded" }
            );
            assert_eq!(output.status.code(), Some(if partial { 5 } else { 0 }));
            let rows = report["data"]["rows"].as_array().unwrap();
            assert!(!rows.iter().any(|r| r["location"] == "old_downloads"));
            let ai = rows.iter().find(|r| {
                r["path"]
                    .as_str()
                    .is_some_and(|p| Path::new(p) == uninspectable)
            });
            if partial {
                assert_eq!(ai.unwrap()["size"], json!({"status":"unknown"}));
            } else {
                assert!(ai.is_none());
            }
            let human = profile.run_locale(&["analyze", "overview", "--language", lang], locale);
            assert_eq!(human.status.code(), output.status.code());
            assert_eq!(
                std::str::from_utf8(&human.stdout).unwrap().contains(label),
                partial
            );
        }
    };
    check(false);
    let other = profile.temp.path().join("other");
    fs::create_dir(&other).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let linked = Command::new("powershell.exe")
            .args(["-NoProfile","-NonInteractive","-Command","$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:ROOT_LINK -Target $env:ROOT_TARGET | Out-Null"])
            .creation_flags(0x08000000)
            .env("ROOT_LINK", &uninspectable).env("ROOT_TARGET", &other)
            .output().unwrap();
        assert!(
            linked.status.success(),
            "{}",
            String::from_utf8_lossy(&linked.stderr)
        );
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&other, &uninspectable).unwrap();
    check(true);
}
