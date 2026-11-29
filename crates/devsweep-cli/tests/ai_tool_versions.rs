//! Windows package caches. Each CLI process observes only this fixture home.
#![cfg(windows)]

use serde_json::Value;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn cli(home: &Path, override_dir: &Path, args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_devsweep"))
        .env("COPILOT_CLI_DIST_DIR", override_dir)
        .args(["clean", "ai"])
        .args(args)
        .args(["--format", "json"])
        .current_dir(home)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr))),
    )
}

fn scan(home: &Path, provider: &str, selected: &Path) -> Vec<String> {
    let (status, result) = cli(
        home.parent().unwrap(),
        selected,
        &[
            "scan",
            "--home",
            home.to_str().unwrap(),
            "--provider",
            provider,
        ],
    );
    assert_eq!(status, 0, "{result}");
    result["data"]["providers"][0]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["disposition"] == "candidate")
        .map(|r| r["relative_path"].as_str().unwrap().to_owned())
        .collect()
}

fn copilot_package(home: &Path, arch: &str, version: &str) {
    let dir = home.join("pkg").join(arch).join(version);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("package.json"),
        format!(r#"{{"name":"@github/copilot","version":"{version}"}}"#),
    )
    .unwrap();
    for name in ["index.js", "app.js", "cli-main.js", ".extraction-complete"] {
        fs::write(dir.join(name), b"").unwrap();
    }
}

fn pin_cursor(home: &Path, version: &str) {
    let ps = format!(
        "& \"$PSScriptRoot\\versions\\{version}\\node.exe\" \"$PSScriptRoot\\versions\\{version}\\index.js\" @args\nexit $LASTEXITCODE\n"
    );
    let cmd = format!(
        "@echo off\r\n\"%~dp0versions\\{version}\\node.exe\" \"%~dp0versions\\{version}\\index.js\" %*\r\n"
    );
    for alias in ["cursor-agent", "agent"] {
        fs::write(home.join(format!("{alias}.ps1")), &ps).unwrap();
        fs::write(home.join(format!("{alias}.cmd")), &cmd).unwrap();
    }
}

#[test]
fn scan_authorizes_only_complete_inactive_packages_and_stops_on_ambiguous_roots() {
    let temp = tempdir().unwrap();
    for provider in ["github-copilot-cli", "cursor-agent"] {
        let home = temp.path().join(provider);
        fs::create_dir(&home).unwrap();
        let (dir, old, active) = if provider == "github-copilot-cli" {
            for v in ["1.0.9", "1.0.10"] {
                copilot_package(&home, "win32-x64", v);
                copilot_package(&home, "win32-arm64", v);
            }
            ("pkg/win32-x64", "1.0.9", "1.0.10")
        } else {
            for v in ["2026.9.1-acde", "2026.11.2-cafe"] {
                let dir = home.join("versions").join(v);
                fs::create_dir_all(&dir).unwrap();
                for file in ["node.exe", "index.js"] {
                    fs::write(dir.join(file), b"fixture").unwrap();
                }
            }
            ("versions", "2026.9.1-acde", "2026.11.2-cafe")
        };
        let selected = home.join(dir).join(active);
        assert!(scan(&home, provider, &home.join("absent")).is_empty());
        if provider == "cursor-agent" {
            pin_cursor(&home, active);
        } else {
            assert_eq!(
                scan(&home, provider, &home.join("pkg/win32-arm64").join(active)),
                [format!("pkg/win32-arm64/{old}")]
            );
            let marker = home.join(dir).join(old).join("inuse.123.hold");
            fs::write(&marker, b"").unwrap();
            assert!(scan(&home, provider, &selected).is_empty());
            fs::remove_file(marker).unwrap();
        }
        assert_eq!(scan(&home, provider, &selected), [format!("{dir}/{old}")]);
        // Preview reopens the saved, normalized Windows home. Preserve identity
        // with the mixed-case physical path supplied by the live launcher.
        let (_, obs) = cli(
            temp.path(),
            &selected,
            &[
                "scan",
                "--home",
                home.to_str().unwrap(),
                "--provider",
                provider,
            ],
        );
        let observation: devsweep_core::ai::AiObservationV1 =
            serde_json::from_value(obs["data"].clone()).unwrap();
        let saved =
            devsweep_core::ai::plan_ai(&observation, devsweep_core::ai::AiClass::SupersededVersion)
                .unwrap();
        let plan_path = temp.path().join(format!("{provider}-plan.json"));
        fs::write(&plan_path, serde_json::to_vec(&saved).unwrap()).unwrap();
        let (status, preview) = cli(
            temp.path(),
            &selected,
            &["preview", "--plan", plan_path.to_str().unwrap()],
        );
        assert_eq!(status, 0, "{preview}");
        assert_eq!(preview["data"]["targets"].as_array().unwrap().len(), 1);
        fs::create_dir(home.join(dir).join(".staging")).unwrap();
        assert!(scan(&home, provider, &selected).is_empty());
        fs::remove_dir(home.join(dir).join(".staging")).unwrap();
        let linked = temp.path().join(format!("{provider}-linked"));
        let ok = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(&linked)
            .arg(&home)
            .output()
            .unwrap();
        assert!(ok.status.success());
        assert!(scan(&linked, provider, &selected).is_empty());
    }
}
