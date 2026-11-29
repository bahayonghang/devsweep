use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};

struct Profile {
    _temp: tempfile::TempDir,
    home: PathBuf,
    local: PathBuf,
}

impl Profile {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("fixture\u{202e} home");
        let local = home.join("AppData").join("Local");
        fs::create_dir_all(local.join("Temp")).unwrap();
        Self {
            _temp: temp,
            home,
            local,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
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
