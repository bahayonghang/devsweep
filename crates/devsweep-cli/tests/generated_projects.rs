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
