#![cfg(windows)]

use serde_json::Value;
use std::{fs, path::Path, process::Command};

const LEAVES: &[(&str, &str)] = &[
    ("windows.steam.webcache", "Steam/htmlcache/Cache"),
    (
        "windows.epic.webcache",
        "EpicGamesLauncher/Saved/webcache_4430/Cache",
    ),
    ("windows.nvidia.dxcache", "NVIDIA/DXCache"),
    ("windows.nvidia.glcache", "NVIDIA/GLCache"),
    ("windows.amd.dxcache", "AMD/DxCache"),
    ("windows.intel.shadercache", "Intel/ShaderCache"),
    ("windows.d3d.shadercache", "D3DSCache"),
    ("windows.intel.low_shadercache", "Intel/ShaderCache"),
];

#[test]
fn global_scan_game_and_shader_leaves_require_selection_and_explain_cost() {
    let temp = tempfile::tempdir().unwrap();
    let local = temp.path().join("Local");
    let empty = temp.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let low = empty.join("AppData/LocalLow");
    let path_for = |id: &str, relative: &str| {
        if id == "windows.intel.low_shadercache" {
            low.join(relative)
        } else {
            local.join(relative)
        }
    };
    for (id, relative) in LEAVES {
        let leaf = path_for(id, relative);
        fs::create_dir_all(&leaf).unwrap();
        fs::write(leaf.join("cached.bin"), b"fixture").unwrap();
    }
    let run = |language: &str, args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_devsweep"));
        command.env_clear();
        for name in ["SystemRoot", "SystemDrive", "WINDIR"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command
            .args(args)
            .env("LC_ALL", language)
            .env("LANG", language)
            .env("LOCALAPPDATA", &local)
            .env("APPDATA", &empty)
            .env("HOME", &empty)
            .env("USERPROFILE", &empty)
            .env("TEMP", local.join("Temp"))
            .env("PATH", &empty)
            .current_dir(&empty)
            .output()
            .unwrap()
    };
    // This single occupied leaf fixes the partial exit status even on hosts
    // where the user also has one of the launchers open.
    let _held = fs::File::open(local.join("NVIDIA/GLCache/cached.bin")).unwrap();
    let mut first = None;
    for (language, cost) in [("en", "recompile shaders"), ("zh-CN", "重新编译着色器")] {
        let scan = ["clean", "scan", "--scope", "global"];
        let out = run(language, &[&scan[..], &["--format", "json"]].concat());
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(5), "{json}");
        let rows = json["data"]["plan"]["targets"].as_array().unwrap();
        for &(id, rel) in LEAVES {
            let target = rows
                .iter()
                .find(|r| r["rule_id"] == id)
                .unwrap_or_else(|| panic!("{id}: {rows:?}"));
            assert_eq!(target["selected_by_default"], false, "{id}");
            assert_eq!(
                Path::new(target["path"].as_str().unwrap()),
                path_for(id, rel)
            );
        }
        if language == "en" {
            let observation = temp.path().join("scan.json");
            let plan = temp.path().join("reviewed.json");
            fs::write(&observation, &out.stdout).unwrap();
            let id = rows
                .iter()
                .find(|r| r["rule_id"] == "windows.d3d.shadercache")
                .unwrap()["id"]
                .as_str()
                .unwrap();
            let selected = run(
                "en",
                &[
                    "clean",
                    "plan",
                    "--observation",
                    observation.to_str().unwrap(),
                    "--select",
                    id,
                    "--output",
                    plan.to_str().unwrap(),
                ],
            );
            assert_eq!(selected.status.code(), Some(0));
            let saved: Value = serde_json::from_slice(&fs::read(&plan).unwrap()).unwrap();
            let selected_rows = saved["targets"].as_array().unwrap();
            assert_eq!(selected_rows.len(), 1);
            assert_eq!(selected_rows[0]["id"], id);
            let preview = run(
                "en",
                &[
                    "clean",
                    "preview",
                    "--plan",
                    plan.to_str().unwrap(),
                    "--format",
                    "json",
                ],
            );
            assert_eq!(preview.status.code(), Some(0));
        }
        let preview = run(
            language,
            &[
                "--language",
                language,
                "clean",
                "preview",
                "--plan",
                temp.path().join("reviewed.json").to_str().unwrap(),
            ],
        );
        let text = String::from_utf8(preview.stdout).unwrap();
        assert!(preview.status.success() && text.contains(cost), "{text}");
        if let Some(previous) = &first {
            assert_eq!(rows, previous);
        } else {
            first = Some(rows.clone());
        }
        let rules = run(
            language,
            &[
                "--language",
                language,
                "clean",
                "rules",
                "show",
                "--id",
                "windows.d3d.shadercache",
            ],
        );
        assert_eq!(rules.status.code(), Some(0));
        assert!(String::from_utf8(rules.stdout).unwrap().contains(cost));
        let human = run(language, &[&["--language", language][..], &scan].concat());
        assert_eq!(human.status.code(), Some(5));
        let text = String::from_utf8(human.stdout).unwrap();
        assert!(text.contains(cost), "{text}");
    }
}
