use std::process::Command;

#[test]
fn generated_project_rules_explain_project_evidence_and_cost_in_both_languages() {
    for (id, en, zh) in [
        ("dart.tool", "package_config.json", "当前包"),
        ("zig.cache", "manifest", "清单"),
        ("zig.out", "install", "安装"),
        ("terragrunt.cache", "source", "来源"),
        ("node.expo", "devices", "设备"),
        ("android.cxx", "CMake", "模块"),
        ("swift.build", "SwiftPM", "本包"),
        ("composer.vendor", "network", "网络"),
    ] {
        for (language, expected) in [("en", en), ("zh-CN", zh)] {
            for command in [vec!["list"], vec!["show", "--id", id]] {
                let output = Command::new(env!("CARGO_BIN_EXE_devsweep"))
                    .args(["--language", language, "clean", "rules"])
                    .args(command)
                    .output()
                    .unwrap();
                assert!(output.status.success());
                let stdout = String::from_utf8(output.stdout).unwrap();
                assert!(
                    stdout.contains(id) && stdout.contains(expected),
                    "{id} {language} {expected}"
                );
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn unrepresentable_generated_project_reports_skipped_coverage_as_json() {
    use std::os::unix::ffi::OsStrExt;

    let root = tempfile::tempdir().unwrap();
    let project = root
        .path()
        .join(std::ffi::OsStr::from_bytes(b"project\xff"));
    std::fs::create_dir_all(project.join(".dart_tool")).unwrap();
    std::fs::write(project.join("pubspec.yaml"), "name: fixture\n").unwrap();
    for selected_root in [root.path(), project.as_path()] {
        let output = Command::new(env!("CARGO_BIN_EXE_devsweep"))
            .args(["clean", "scan", "--root"])
            .arg(selected_root)
            .args(["--scope", "projects", "--format", "json"])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(5),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["data"]["plan"]["targets"].as_array().unwrap().len(),
            0
        );
        let coverage = &report["data"]["health"]["coverage"][0];
        assert_eq!(coverage["status"], "skipped");
        let diagnostics = report["data"]["health"]["diagnostics"].as_array().unwrap();
        assert!(
            diagnostics
                .iter()
                .any(|item| item["path"] == root.path().to_str().unwrap()
                    && item["detail"].as_str().unwrap().contains("unrepresentable"))
        );
    }
}
