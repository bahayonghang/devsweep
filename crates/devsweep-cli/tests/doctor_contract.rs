use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn doctor(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_devsweep"))
        .arg("doctor")
        .args(args)
        .env("LOCALAPPDATA", home)
        .env("APPDATA", home)
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("PATH", home.join("bin"))
        .env("PATHEXT", ".EXE;.CMD")
        .current_dir(home)
        .output()
        .unwrap()
}

fn report(home: &Path) -> Value {
    let run = doctor(home, &["--format", "json"]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let doc: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(doc["command"], "doctor");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["outcome"], "succeeded");
    doc
}

fn row<'a>(doc: &'a Value, id: &str) -> &'a Value {
    doc["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap()
}

#[test]
fn first_run_reports_missing_stores_and_tools_without_creating_anything() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    let doc = report(&home);
    for (id, reason) in [
        ("audit.directory", "path_missing"),
        ("tool.cargo", "tool_missing"),
    ] {
        assert_eq!(row(&doc, id)["reason"], reason);
        assert_eq!(row(&doc, id)["status"], "failed");
    }
    assert_eq!(fs::read_dir(&home).unwrap().count(), 0);
}

fn tree(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    fn walk(path: &Path, rows: &mut Vec<(PathBuf, Option<Vec<u8>>)>) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rows.push((path.clone(), None));
                walk(&path, rows)
            } else {
                rows.push((path.clone(), Some(fs::read(path).unwrap())))
            }
        }
    }
    let mut rows = Vec::new();
    walk(root, &mut rows);
    rows.sort();
    rows
}

#[test]
fn existing_stores_and_provider_sentinels_survive_both_languages_and_json() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path().canonicalize().unwrap();
    let audit = home.join("DevSweep/audit/v1");
    fs::create_dir_all(&audit).unwrap();
    for name in [
        "clean",
        "software",
        "software-support",
        "status",
        "optimize",
    ] {
        fs::write(audit.join(format!("{name}.jsonl")), b"retained audit bytes").unwrap();
    }
    #[cfg(target_os = "macos")]
    let protection = home.join("Library/Application Support/devsweep");
    #[cfg(not(target_os = "macos"))]
    let protection = home.join("devsweep");
    fs::create_dir_all(&protection).unwrap();
    fs::write(
        protection.join("protected-paths.json"),
        br#"{"version":1,"paths":[]}"#,
    )
    .unwrap();
    let settings = home.join("DevSweep/settings");
    fs::create_dir_all(&settings).unwrap();
    fs::write(
        settings.join("clean-scan-roots-v1.json"),
        br#"{"schema_version":1,"roots":[]}"#,
    )
    .unwrap();
    let bin = home.join("bin");
    fs::create_dir(&bin).unwrap();
    #[cfg(windows)]
    fs::write(
        bin.join("pnpm.cmd"),
        "@echo off\r\necho launched > untrusted-provider-ran\r\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::write(
            bin.join("pnpm"),
            "#!/bin/sh\ntouch untrusted-provider-ran\n",
        )
        .unwrap();
        fs::set_permissions(bin.join("pnpm"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    // Recognized Go distribution version metadata, no executable version probe.
    let go = bin.join(if cfg!(windows) { "go.exe" } else { "go" });
    fs::write(&go, b"fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&go, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(home.join("VERSION"), "go1.25.3\ntime 2025-01-01\n").unwrap();
    let before = tree(&home);
    let doc = report(&home);
    for id in [
        "audit.directory",
        "audit.clean",
        "audit.status",
        "audit.software",
        "audit.software_support",
        "audit.optimize",
    ] {
        assert_eq!(row(&doc, id)["exists"], true);
        assert_eq!(row(&doc, id)["reason"], "permission_allowed");
        assert_eq!(row(&doc, id)["next_step"], "append_unverified");
    }
    for id in ["settings.protections", "settings.scan_roots"] {
        assert_eq!(row(&doc, id)["reason"], "store_readable");
    }
    assert_eq!(
        row(&doc, "tool.pnpm")["reason"],
        "tool_found_version_unknown"
    );
    assert_eq!(row(&doc, "tool.go")["value"], "1.25.3");
    assert_eq!(
        row(&doc, "build.version")["value"],
        env!("CARGO_PKG_VERSION")
    );
    #[cfg(windows)]
    assert_eq!(row(&doc, "restart_manager")["reason"], "api_present");
    #[cfg(not(windows))]
    assert_eq!(
        row(&doc, "restart_manager")["reason"],
        "platform_unsupported"
    );
    for (language, title, note) in [
        (
            "en",
            "Environment diagnostics",
            "Actual append is unverified.",
        ),
        ("zh-CN", "环境诊断", "实际追加能力未经验证。"),
    ] {
        let output = doctor(&home, &["--language", language]);
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(title) && text.contains(note) && text.contains(language));
        assert!(text.contains("[permission_allowed]") && text.contains("[tool_missing]"));
    }
    let rejected = doctor(&home, &["--language", "zh-CN", "--format", "json"]);
    assert_eq!(rejected.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&rejected.stdout).unwrap();
    assert_eq!(error["error"]["code"], "invalid_cli");
    assert_eq!(tree(&home), before);
}

#[cfg(windows)]
#[test]
fn local_acl_denial_and_unreadable_descriptor_have_distinct_evidence() {
    let home = tempfile::tempdir().unwrap();
    let audit = home.path().join("DevSweep/audit/v1");
    fs::create_dir_all(&audit).unwrap();
    let log = audit.join("clean.jsonl");
    fs::write(&log, b"unchanged").unwrap();
    let icacls = |path: &Path, args: &[&str]| {
        let result = Command::new("icacls")
            .arg(path)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    };
    // OWNER RIGHTS overrides the owner's implicit READ_CONTROL. The file is still readable.
    icacls(&log, &["/deny", "*S-1-3-4:(RC)"]);
    icacls(&audit, &["/deny", "*S-1-1-0:(WD)"]);
    let doc = report(home.path());
    icacls(&audit, &["/remove:d", "*S-1-1-0"]);

    assert_eq!(row(&doc, "audit.directory")["status"], "failed");
    assert_eq!(row(&doc, "audit.directory")["reason"], "permission_denied");
    assert_eq!(row(&doc, "audit.clean")["exists"], true);
    assert_eq!(row(&doc, "audit.clean")["reason"], "permission_unknown");
    use std::{io::Read, os::windows::fs::OpenOptionsExt};
    let mut contents = Vec::new();
    fs::OpenOptions::new()
        .access_mode(1)
        .open(log)
        .unwrap()
        .read_to_end(&mut contents)
        .unwrap();
    assert_eq!(contents, b"unchanged");
    home.close().unwrap();
}
