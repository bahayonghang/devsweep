use std::process::Command;

#[test]
fn cached_windows_updates_are_observation_only() {
    let bin = env!("CARGO_BIN_EXE_devsweep");
    let temp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| Command::new(bin).args(args).output().unwrap();
    let list = run(&["optimize", "list", "--format", "json"]);
    assert!(list.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
    let entries = doc["data"]["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|row| row["id"] == "maintenance.windows_updates"
                && row["action_class"] == "observe")
    );
    let plan = temp.path().join("new-plan.json");
    for id in ["maintenance.windows_updates", "maintenance.disk_health"] {
        let out = run(&[
            "optimize",
            "plan",
            "--operation",
            id,
            "--output",
            plan.to_str().unwrap(),
        ]);
        assert_eq!(out.status.code(), Some(6));
        assert!(!plan.exists());
    }
    for lang in ["en", "zh-CN"] {
        let list = run(&["--language", lang, "optimize", "list"]);
        assert!(list.status.success());
        assert!(String::from_utf8_lossy(&list.stdout).contains("maintenance.windows_updates"));
    }
}

#[test]
#[ignore = "reads the host's cached Windows Update Agent catalogue"]
fn real_update_observation_returns_both_fields_in_json_and_both_languages() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_devsweep"))
            .args(args)
            .output()
            .unwrap()
    };
    for (lang, count_label) in [
        ("en", "Pending updates in local cache"),
        ("zh-CN", "本机缓存的待安装更新"),
    ] {
        let out = run(&["--language", lang, "optimize", "updates"]);
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains(count_label));
    }
    let observation = run(&["optimize", "updates", "--format", "json"]);
    assert!(observation.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&observation.stdout).unwrap();
    assert_eq!(doc["command"], "optimize.updates");
    assert!(doc["data"]["pending_updates"].is_object());
    assert!(doc["data"]["reboot_required"].is_object());
}
