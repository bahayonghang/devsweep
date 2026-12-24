use std::{fs, io, path::Path, process::Command};

use serde_json::Value;

fn edit(home: &Path, group: &str, verb: &str, path: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_devsweep"));
    cmd.current_dir(home)
        .args(["clean", group, verb, "--confirm", "--path"])
        .arg(path);
    for var in [
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "HOME",
        "XDG_CONFIG_HOME",
    ] {
        cmd.env(var, home);
    }
    cmd
}

fn assert_input_error(mut cmd: Command, exit: i32, code: &str) {
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let out = cmd.stdout(writer).output().unwrap();
    assert_eq!(out.status.code(), Some(exit), "{cmd:?}: {out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).starts_with(code));

    cmd.args(["--format", "json"]);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(exit), "{cmd:?}: {out:?}");
    assert!(out.stderr.is_empty());

    let out = cmd.stdout(std::process::Stdio::piped()).output().unwrap();
    assert_eq!(out.status.code(), Some(exit), "{cmd:?}: {out:?}");
    assert!(out.stderr.is_empty());
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["error"]["code"], code);
}

#[test]
fn invalid_root_edits_precede_closed_stdout_and_create_no_settings() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let missing = home.join("missing");
    for (verb, target) in [
        ("add", Path::new("relative")),
        ("remove", Path::new("relative")),
        ("add", missing.as_path()),
    ] {
        let cmd = edit(home, "roots", verb, target);
        assert_input_error(cmd, 4, "scan_roots_unavailable");
        assert_eq!(fs::read_dir(home).unwrap().count(), 0);
    }
}

#[test]
fn missing_protection_target_precedes_closed_stdout_without_lock_or_audit() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    assert_input_error(
        edit(home, "protect", "add", &home.join("missing")),
        6,
        "protection_path_missing",
    );
    assert_eq!(fs::read_dir(home).unwrap().count(), 0);
}

#[test]
fn protection_accepts_a_relative_file_and_removes_it_after_it_disappears() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let file = Path::new("keep");
    fs::write(home.join(file), b"fixture").unwrap();
    let change = |verb| {
        let out = edit(home, "protect", verb, file)
            .args(["--format", "json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(doc["data"]["changed"], true);
        doc["data"]["identity_sha256"].as_str().unwrap().to_owned()
    };
    let added = change("add");
    fs::remove_file(home.join(file)).unwrap();
    assert_eq!(change("remove"), added);
    let audit = fs::read_to_string(home.join("DevSweep/audit/v1/clean.jsonl")).unwrap();
    assert_eq!(audit.lines().count(), 4);
}

fn stores() -> [(&'static str, &'static str, &'static str); 2] {
    let protections = if cfg!(target_os = "macos") {
        "Library/Application Support/devsweep/protected-paths.json"
    } else {
        "devsweep/protected-paths.json"
    };
    [
        (
            "roots",
            "DevSweep/settings/clean-scan-roots-v1.json",
            "scan_roots_unavailable",
        ),
        ("protect", protections, "protection_store_unavailable"),
    ]
}

#[test]
fn edits_decode_existing_stores_before_checking_output() {
    for (group, relative, code) in stores() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let store = home.join(relative);
        fs::create_dir_all(store.parent().unwrap()).unwrap();
        fs::write(&store, b"{").unwrap();
        for verb in ["add", "remove"] {
            assert_input_error(edit(home, group, verb, home), 4, code);
        }
        assert_eq!(fs::read(&store).unwrap(), b"{");
        assert!(!store.with_extension("lock").exists());
        assert!(!home.join("DevSweep/audit").exists());
    }
}

#[cfg(windows)]
#[test]
fn unreadable_stores_are_not_treated_as_missing_with_closed_stdout() {
    use std::os::windows::fs::OpenOptionsExt;

    for (group, relative, code) in stores() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let store = home.join(relative);
        fs::create_dir_all(store.parent().unwrap()).unwrap();
        let bytes = match group {
            "roots" => r#"{"schema_version":1,"roots":[]}"#,
            _ => r#"{"version":1,"paths":[]}"#,
        };
        fs::write(&store, bytes).unwrap();
        let exclusive = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&store)
            .unwrap();
        for verb in ["add", "remove"] {
            assert_input_error(edit(home, group, verb, home), 4, code);
        }
        drop(exclusive);
        assert_eq!(fs::read_to_string(&store).unwrap(), bytes);
        assert!(!store.with_extension("lock").exists());
        assert!(!home.join("DevSweep/audit").exists());
    }
}
