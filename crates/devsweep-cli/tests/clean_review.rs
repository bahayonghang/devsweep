use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;
use tempfile::TempDir;

fn run(root: &Path, args: &[&str], code: i32) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_devsweep"));
    for key in [
        "LOCALAPPDATA",
        "APPDATA",
        "XDG_CONFIG_HOME",
        "HOME",
        "USERPROFILE",
    ] {
        command.env(key, root);
    }
    let result = command.current_dir(root).args(args).output().unwrap();
    assert_eq!(result.status.code(), Some(code), "{args:?}: {result:?}");
    result
}

fn project(root: &Path) {
    fs::create_dir_all(root.join(".next/cache")).unwrap();
    fs::write(root.join("package.json"), "{}").unwrap();
    fs::write(root.join(".next/cache/keep"), b"cache").unwrap();
}

fn scan(root: &Path, folder: &str, args: &[&str], code: i32) -> String {
    let mut command = vec!["clean", "scan", "--scope", "projects", "--root", folder];
    command.extend_from_slice(args);
    String::from_utf8(run(root, &command, code).stdout).unwrap()
}

#[test]
fn scan_distinguishes_empty_partial_inspect_only_and_selectable_before_details() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("empty")).unwrap();
    fs::create_dir_all(root.join("inspect/zig-out/bin")).unwrap();
    fs::write(root.join("inspect/build.zig"), "").unwrap();
    fs::write(root.join("inspect/zig-out/bin/keep"), "installed").unwrap();
    project(&root.join("项目"));
    let json: Value = serde_json::from_str(&scan(root, "项目", &["--format", "json"], 0)).unwrap();
    assert_eq!(json["command"], "clean.scan");
    let id = json["data"]["plan"]["targets"][0]["id"].as_str().unwrap();
    for (lang, requested, counts, sizes, empty, partial, inspect) in [
        (
            "en",
            "Requested: Projects",
            "Targets: 1 | Recycle Bin: 1 | Owner commands: 0 | Inspect only: 0",
            "Verified: 5 B | Partial lower bound: 0 B | Unknown: 0",
            "No plan needed",
            "Check the missing coverage",
            "Nothing can be selected",
        ),
        (
            "zh-CN",
            "请求范围：项目",
            "目标：1 | 回收站：1 | 工具命令：0 | 仅检查：0",
            "已核实：5 B | 部分测量下界：0 B | 未知：0",
            "无需创建计划",
            "请检查未覆盖的范围",
            "没有可选目标",
        ),
    ] {
        let args = ["--language", lang];
        let output = scan(root, "项目", &args, 0);
        let (summary, _) = output.split_once(id).unwrap();
        for expected in [requested, counts, sizes, "clean plan"] {
            assert!(summary.contains(expected), "{expected}: {output}");
        }
        for (folder, code, next) in [
            ("empty", 0, empty),
            ("missing", 5, partial),
            ("inspect", 0, inspect),
        ] {
            let text = scan(root, folder, &args, code);
            assert!(
                text.contains(next) && !text.contains("clean plan"),
                "{text}"
            );
            if code == 5 {
                assert!(text.contains("missing"), "{text}");
            }
        }
    }
}
