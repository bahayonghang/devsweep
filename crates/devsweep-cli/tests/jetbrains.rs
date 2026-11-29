#![cfg(windows)]
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};
mod fixture {
    include!("../../devsweep-core/tests/support/jetbrains.rs");
}

#[test]
fn jetbrains_cli_keeps_the_vendor_root_read_only_and_reviews_separate_ide_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (mut expected, kept) = fixture::plant(root);
    expected.sort();
    let run = |language: &str, args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_devsweep"));
        cmd.env_clear();
        for key in ["SystemRoot", "SystemDrive", "WINDIR"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.env("LOCALAPPDATA", root.join("Local"))
            .env("APPDATA", root.join("Roaming"))
            .env("USERPROFILE", root.join("Home"))
            .env("HOME", root.join("Home"))
            .env("TEMP", root.join("Local/Temp"))
            .env("TMP", root.join("Local/Temp"))
            .env("PATH", root.join("no-tools"))
            .env("LC_ALL", language)
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
    };
    let mut previous = None;
    for (lang, note) in [
        ("en", "Local History, settings and plugins"),
        ("zh-CN", "本地历史、设置和插件"),
    ] {
        let rules = run(
            lang,
            &[
                "--language",
                lang,
                "clean",
                "rules",
                "show",
                "--id",
                fixture::RULE,
            ],
        );
        assert_eq!(rules.status.code(), Some(0));
        assert!(String::from_utf8(rules.stdout).unwrap().contains(note));
        let scan = run(
            lang,
            &["clean", "scan", "--scope", "global", "--format", "json"],
        );
        let json: Value = serde_json::from_slice(&scan.stdout).unwrap();
        assert!(matches!(scan.status.code(), Some(0 | 5)), "{json}");
        let rows = json["data"]["plan"]["targets"].as_array().unwrap();
        let vendor = rows
            .iter()
            .find(|r| r["rule_id"] == "jetbrains.caches")
            .unwrap();
        assert_eq!(vendor["intent"]["type"], "inspect_only");
        assert_eq!(vendor["selected_by_default"], false);
        let leaves = rows
            .iter()
            .filter(|r| r["rule_id"] == fixture::RULE)
            .collect::<Vec<_>>();
        let coverage = json["data"]["health"]["coverage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == fixture::RULE)
            .unwrap();
        if ["busy", "ownership_unknown"].contains(&coverage["status"].as_str().unwrap()) {
            // A host IDE also owns all default layouts under the disposable profile.
            assert!(leaves.is_empty());
            assert_eq!(scan.status.code(), Some(5));
            continue;
        }
        let mut paths = leaves
            .iter()
            .map(|r| {
                assert_eq!(r["selected_by_default"], false);
                assert_ne!(r["intent"]["type"], "inspect_only");
                PathBuf::from(r["path"].as_str().unwrap())
            })
            .collect::<Vec<_>>();
        paths.sort();
        assert_eq!(paths, expected);
        if let Some(previous) = previous.as_ref() {
            assert_eq!(rows, previous);
        } else {
            previous = Some(rows.clone());
        }
        let human = run(
            lang,
            &["--language", lang, "clean", "scan", "--scope", "global"],
        );
        assert_eq!(human.status.code(), scan.status.code());
        assert!(String::from_utf8(human.stdout).unwrap().contains(note));
        if lang == "en" {
            let observation = root.join("observation.json");
            let saved = root.join("selected.json");
            fs::write(&observation, &scan.stdout).unwrap();
            let create = run(
                lang,
                &[
                    "clean",
                    "plan",
                    "--observation",
                    observation.to_str().unwrap(),
                    "--select",
                    leaves[0]["id"].as_str().unwrap(),
                    "--output",
                    saved.to_str().unwrap(),
                ],
            );
            assert_eq!(
                create.status.code(),
                Some(0),
                "{}",
                String::from_utf8_lossy(&create.stderr)
            );
            let preview = run(
                lang,
                &[
                    "clean",
                    "preview",
                    "--plan",
                    saved.to_str().unwrap(),
                    "--format",
                    "json",
                ],
            );
            assert_eq!(
                preview.status.code(),
                Some(0),
                "{}",
                String::from_utf8_lossy(&preview.stdout)
            );
        }
    }
    assert!(kept.iter().all(|p| p.is_file()));
}
