use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;

fn run(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_devsweep"))
        .current_dir(cwd)
        .env("LOCALAPPDATA", home)
        .env("APPDATA", home)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn saved_roots_are_explicit_and_empty_saved_scans_do_not_scan_cwd() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path().join("current");
    let project = temp.path().join("Projects");
    fs::create_dir(&cwd).unwrap();
    fs::create_dir(&project).unwrap();
    let invoke = |args: &[&str]| run(temp.path(), &cwd, args);
    let list = invoke(&["clean", "roots", "list", "--format", "json"]);
    assert!(
        list.status.success(),
        "{}",
        String::from_utf8_lossy(&list.stderr)
    );
    let doc: Value = serde_json::from_slice(&list.stdout).unwrap();
    assert!(doc["data"]["roots"].as_array().unwrap().is_empty());
    assert_eq!(doc["data"]["suggestions"].as_array().unwrap().len(), 1);
    let empty = invoke(&[
        "clean",
        "scan",
        "--scope",
        "projects",
        "--saved-roots",
        "--format",
        "json",
    ]);
    assert_eq!(empty.status.code(), Some(2));
    let doc: Value = serde_json::from_slice(&empty.stdout).unwrap();
    assert_eq!(doc["error"]["code"], "no_saved_roots");
    let add = invoke(&[
        "clean",
        "roots",
        "add",
        "--path",
        project.to_str().unwrap(),
        "--confirm",
        "--format",
        "json",
    ]);
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );
    let saved = invoke(&[
        "clean",
        "scan",
        "--saved-roots",
        "--scope",
        "projects",
        "--format",
        "json",
    ]);
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    assert_eq!(
        invoke(&["clean", "scan", "--root", ".", "--saved-roots"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn cli_merges_concurrent_changes_and_retains_other_missing_roots() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let parent = home.join("Projects");
    let nested = parent.join("nested");
    let sibling = home.join("other");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(&sibling).unwrap();
    let edit = |action: &str, path: &Path| {
        let output = run(
            home,
            home,
            &[
                "clean",
                "roots",
                action,
                "--path",
                path.to_str().unwrap(),
                "--confirm",
                "--format",
                "json",
            ],
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    };
    let list = || {
        let output = run(home, home, &["clean", "roots", "list", "--format", "json"]);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["data"].clone()
    };
    edit("add", &parent);
    std::thread::scope(|scope| {
        scope.spawn(|| edit("add", &nested));
        scope.spawn(|| edit("add", &sibling));
    });
    let data = list();
    assert_eq!(data["roots"].as_array().unwrap().len(), 3);
    assert!(data["suggestions"].as_array().unwrap().is_empty());
    for row in data["roots"].as_array().unwrap() {
        assert_eq!(row["exists"], true);
        assert_eq!(row["readable"], true);
        assert_eq!(row["reparse_point"], false);
    }
    for (lang, heading) in [("en", "Saved project roots"), ("zh-CN", "已保存的项目根")] {
        let out = run(home, home, &["--language", lang, "clean", "roots", "list"]);
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains(heading));
    }
    fs::remove_dir(&nested).unwrap();
    fs::remove_dir(&sibling).unwrap();
    let replacement = home.join("replacement");
    fs::create_dir(&replacement).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| edit("remove", &sibling));
        scope.spawn(|| edit("add", &replacement));
    });
    assert_eq!(list()["roots"].as_array().unwrap().len(), 3);
    assert_eq!(list()["roots"][1]["exists"], false);
    let partial = run(
        home,
        home,
        &[
            "clean",
            "scan",
            "--scope",
            "projects",
            "--saved-roots",
            "--format",
            "json",
        ],
    );
    assert_eq!(partial.status.code(), Some(5));
    let doc: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert!(doc["data"]["health"]["coverage"].as_array().unwrap().iter().any(|row| row["status"]=="failed" && row["id"].as_str().unwrap().ends_with("nested")));
}

#[test]
fn default_explicit_and_saved_inputs_select_the_intended_roots() {
    let temp = tempfile::tempdir().unwrap();
    let cwd = temp.path().join("cwd");
    let saved = temp.path().join("saved");
    fs::create_dir(&cwd).unwrap();
    fs::create_dir(&saved).unwrap();
    let run_here = |args: &[&str]| run(temp.path(), &cwd, args);
    assert!(
        run_here(&[
            "clean",
            "roots",
            "add",
            "--path",
            saved.to_str().unwrap(),
            "--confirm"
        ])
        .status
        .success()
    );
    for (flags, name) in [
        (vec![], "cwd"),
        (vec!["--root", "."], "cwd"),
        (vec!["--saved-roots"], "saved"),
    ] {
        let mut args = vec!["clean", "scan", "--scope", "projects", "--format", "json"];
        args.extend(flags);
        let out = run_here(&args);
        assert!(out.status.success());
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let rows = v["data"]["health"]["coverage"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0]["id"].as_str().unwrap().ends_with(name));
    }
    let store = temp
        .path()
        .join("DevSweep/settings/clean-scan-roots-v1.json");
    fs::write(&store, b"future or corrupt").unwrap();
    for (lang, hint) in [("en", "permissions"), ("zh-CN", "访问权限")] {
        let out = run_here(&[
            "--language",
            lang,
            "clean",
            "scan",
            "--saved-roots",
            "--scope",
            "projects",
        ]);
        assert_eq!(out.status.code(), Some(4));
        assert!(String::from_utf8_lossy(&out.stderr).contains(hint));
    }
    assert_eq!(fs::read(&store).unwrap(), b"future or corrupt");
}

#[cfg(windows)]
#[test]
fn inaccessible_store_is_preserved_and_replaced_junction_is_failed_coverage() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let dir = home.join("selected");
    let other = home.join("other");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(&other).unwrap();
    let invoke = |args: &[&str]| run(home, home, args);
    assert!(
        invoke(&[
            "clean",
            "roots",
            "add",
            "--path",
            dir.to_str().unwrap(),
            "--confirm"
        ])
        .status
        .success()
    );
    let store = home.join("DevSweep/settings/clean-scan-roots-v1.json");
    let before = fs::read(&store).unwrap();
    let exclusive = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&store)
        .unwrap();
    let scan = || {
        invoke(&[
            "clean",
            "scan",
            "--saved-roots",
            "--scope",
            "projects",
            "--format",
            "json",
        ])
    };
    let denied = scan();
    assert_eq!(denied.status.code(), Some(4));
    assert_eq!(
        serde_json::from_slice::<Value>(&denied.stdout).unwrap()["error"]["code"],
        "scan_roots_unavailable"
    );
    drop(exclusive);
    assert_eq!(fs::read(&store).unwrap(), before);
    fs::remove_dir(&dir).unwrap();
    assert!(Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",
        "New-Item -ItemType Junction -Path $env:ROOT_LINK -Target $env:ROOT_TARGET | Out-Null"])
        .env("ROOT_LINK",&dir).env("ROOT_TARGET",&other).status().unwrap().success());
    let listed = invoke(&["clean", "roots", "list", "--format", "json"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&listed.stdout).unwrap()["data"]["roots"][0]["reparse_point"],
        true
    );
    let partial = scan();
    assert_eq!(partial.status.code(), Some(5));
    assert_eq!(
        serde_json::from_slice::<Value>(&partial.stdout).unwrap()["data"]["health"]["coverage"][0]
            ["status"],
        "failed"
    );
    fs::remove_dir(dir).unwrap();
}
