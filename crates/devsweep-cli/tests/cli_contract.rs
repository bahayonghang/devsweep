use std::{
    fs,
    io::Read,
    path::Path,
    process::{Command, Output, Stdio},
};

use tempfile::TempDir;

fn devsweep(args: &[&str]) -> Output {
    let settings = TempDir::new().expect("private CLI settings");
    Command::new(env!("CARGO_BIN_EXE_devsweep"))
        .args(args)
        .env("APPDATA", settings.path())
        .env("XDG_CONFIG_HOME", settings.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("devsweep process runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout is UTF-8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr is UTF-8")
}

#[test]
fn reviewed_size_help_explains_live_scope_and_rejects_a_stale_id() {
    for (language, scope, budget) in [
        ("en", "selected scope", "larger budget"),
        ("zh-CN", "所选范围", "加大预算"),
    ] {
        let help = devsweep(&["--language", language, "clean", "scan", "--help"]);
        let text = stdout(&help);
        assert!(help.status.success(), "{}", stderr(&help));
        assert!(text.contains(scope) && text.contains(budget), "{text}");
    }

    let dir = TempDir::new().unwrap();
    let root = dir.path().join("项目");
    fs::create_dir_all(root.join("zig-out/bin")).unwrap();
    fs::write(root.join("build.zig"), "// project").unwrap();
    fs::write(root.join("zig-out/bin/example"), "installed").unwrap();
    let args = [
        "clean",
        "scan",
        "--root",
        root.to_str().unwrap(),
        "--scope",
        "projects",
        "--format",
        "json",
    ];
    let scan = devsweep(&args);
    assert!(scan.status.success(), "{}", stderr(&scan));
    let report: serde_json::Value = serde_json::from_slice(&scan.stdout).unwrap();
    let id = report["data"]["plan"]["targets"][0]["id"].as_str().unwrap();
    let mut review = args.to_vec();
    review.extend(["--rescan-target", id]);
    let reviewed = devsweep(&review);
    assert!(reviewed.status.success(), "{}", stderr(&reviewed));
    let report: serde_json::Value = serde_json::from_slice(&reviewed.stdout).unwrap();
    let row = &report["data"]["plan"]["targets"][0];
    assert_eq!(row["id"], id);
    assert_eq!(row["estimated_bytes"], 9);
    assert_eq!(row["intent"]["type"], "inspect_only");
    assert_eq!(row["selected_by_default"], false);
    let coverage = report["data"]["health"]["coverage"].as_array().unwrap();
    assert_eq!(coverage.len(), 1);
    assert_eq!(coverage[0]["scope"], "project");

    fs::rename(root.join("build.zig"), root.join("old-marker")).unwrap();
    let stale = devsweep(&review);
    assert!(!stale.status.success());
    let error: serde_json::Value = serde_json::from_slice(&stale.stdout).unwrap();
    assert_eq!(error["error"]["code"], "scan_failed");
    assert!(error["data"].is_null());
}

#[test]
fn optimize_repeat_flags_save_order_and_require_explicit_run_authority() {
    let root = TempDir::new().unwrap();
    let path = root.path().join("batch.json");
    let file = path.to_str().unwrap();
    let planned = devsweep(&[
        "optimize",
        "plan",
        "--operation",
        "maintenance.clock_probe",
        "--operation",
        "dns.flush",
        "--output",
        file,
    ]);
    assert!(planned.status.success(), "{}", stderr(&planned));
    let plan: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(plan["version"], 2);
    assert_eq!(
        plan["operations"][0]["operation_id"],
        "maintenance.clock_probe"
    );
    assert_eq!(plan["operations"][1]["operation_id"], "dns.flush");
    let digest = format!("sha256:{}", "f".repeat(64));
    for tail in [vec!["--confirm"], vec!["--preview-digest", &digest]] {
        let mut args = vec!["optimize", "run", "--plan", file];
        args.extend(tail);
        assert_eq!(devsweep(&args).status.code(), Some(2));
    }
    let bad = root.path().join("bad.json");
    for rejected in ["dns.flush", "settings.search", "guidance.drive_optimize"] {
        let result = devsweep(&[
            "optimize",
            "plan",
            "--operation",
            "dns.flush",
            "--operation",
            rejected,
            "--output",
            bad.to_str().unwrap(),
        ]);
        assert!(!result.status.success());
        assert!(!bad.exists());
    }
}

#[test]
fn analyze_overview_reports_disjoint_totals_old_downloads_and_review_destinations() {
    use std::time::{Duration, SystemTime};
    let fixture = TempDir::new().unwrap();
    let home = fixture.path().join("Home");
    let local = home.join("AppData/Local");
    let roaming = home.join("AppData/Roaming");
    let temp = local.join("Temp");
    for path in [
        &temp,
        &roaming,
        &home.join("Downloads"),
        &home.join(".m2/repository"),
        &home.join(".codex"),
    ] {
        fs::create_dir_all(path).unwrap();
    }
    for (path, bytes) in [
        ("ordinary", 3),
        ("Downloads/old.msi", 11),
        ("Downloads/current.msi", 5),
        (".codex/config", 7),
        (".m2/repository/item", 13),
        ("AppData/Local/Temp/data", 17),
        ("AppData/Local/cursor-agent/version", 8),
        ("AppData/Local/CopilotOverride/pkg/archive", 10),
        ("AppData/Local/wsl/distro/ext4.vhdx", 19),
        ("Documents/Hyper-V/Virtual Hard Disks/image.vhdx", 23),
        ("Documents/Hyper-V/Virtual Hard Disks/notes.txt", 29),
    ] {
        let path = home.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![0u8; bytes]).unwrap();
    }
    let old = home.join("Downloads/old.msi");
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(91 * 86_400))
        .unwrap();
    let run_locale = |args: &[&str], locale: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_devsweep"));
        for (key, _) in std::env::vars_os() {
            if !["SYSTEMROOT", "WINDIR", "SYSTEMDRIVE", "COMSPEC", "PATHEXT"]
                .iter()
                .any(|keep| key.eq_ignore_ascii_case(keep))
            {
                command.env_remove(key);
            }
        }
        command
            .args(args)
            .env("USERPROFILE", &home)
            .env("HOME", &home)
            .env("APPDATA", &roaming)
            .env("LOCALAPPDATA", &local)
            .env("COPILOT_PKG_CACHE_HOME", local.join("CopilotOverride"))
            .env("CARGO_HOME", home.join("absent-cargo"))
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .env("TMPDIR", &temp)
            .env("LC_ALL", locale)
            .env("PATH", fixture.path().join("no-tools"))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let run = |args: &[&str]| run_locale(args, "en_US.UTF-8");
    let json = run(&["analyze", "overview", "--format", "json"]);
    assert!(json.status.success(), "{}", stderr(&json));
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(value["command"], "analyze.overview");
    let rows = value["data"]["rows"].as_array().unwrap();
    let zh = run_locale(&["analyze", "overview", "--format", "json"], "zh_CN.UTF-8");
    assert!(zh.status.success(), "{}", stderr(&zh));
    let zh: serde_json::Value = serde_json::from_slice(&zh.stdout).unwrap();
    let stable = |data: &serde_json::Value| {
        let mut snapshot = data.clone();
        for row in snapshot["data"]["rows"].as_array_mut().unwrap() {
            if row["location"] == "recycle_bin" {
                // Windows reports live shell usage across volumes between subprocesses.
                row["size"] = serde_json::Value::Null;
            }
        }
        snapshot
    };
    assert_eq!(stable(&value), stable(&zh));
    let row = |kind: &str| rows.iter().find(|r| r["location"] == kind).unwrap();
    assert_eq!(row("home")["size"]["bytes"], 91);
    assert_eq!(row("app_data")["size"]["bytes"], 54);
    assert_eq!(
        row("old_downloads")["size"],
        serde_json::json!({"status":"lower_bound","bytes":11})
    );
    assert_eq!(row("old_downloads")["included_in"], "home");
    assert_eq!(row("old_downloads")["additive"], false);
    assert_eq!(row("user_temp")["included_in"], "app_data");
    assert_eq!(row("wsl_disk")["size"]["bytes"], 19);
    assert_eq!(row("hyper_v_disk")["size"]["bytes"], 23);
    let mut ai_sizes = rows
        .iter()
        .filter(|r| r["location"] == "ai_home")
        .map(|r| {
            assert_eq!(r["mode"], "clean");
            r["size"]["bytes"].as_u64().unwrap()
        })
        .collect::<Vec<_>>();
    ai_sizes.sort_unstable();
    assert_eq!(ai_sizes, [7, 8, 10]);
    assert_eq!(row("package_cache")["mode"], "clean");
    assert!(rows.iter().all(|r| {
        !r["path"]
            .as_str()
            .is_some_and(|p| p.contains("absent-cargo"))
    }));
    assert!(
        rows.iter()
            .all(|r| r.get("action").is_none() && r.get("digest").is_none())
    );
    #[cfg(windows)]
    assert_eq!(row("recycle_bin")["mode"], "status");
    for (language, title, age) in [
        ("en", "Storage overview", "at least"),
        ("zh-CN", "空间占用概览", "至少"),
    ] {
        let output = run(&["--language", language, "analyze", "overview"]);
        assert!(output.status.success(), "{}", stderr(&output));
        let rendered = stdout(&output);
        assert!(
            rendered.contains(title) && rendered.contains(age),
            "{rendered}"
        );
    }
    assert!(old.is_file());

    let work = home.join("Projects");
    fs::create_dir_all(work.join("valid/node_modules/pkg")).unwrap();
    fs::write(work.join("valid/package.json"), "{}").unwrap();
    fs::create_dir_all(work.join("ordinary/node_modules")).unwrap();
    let scan = run(&[
        "analyze",
        "scan",
        "--root",
        work.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(scan.status.success(), "{}", stderr(&scan));
    let saved = fixture.path().join("analysis.json");
    fs::write(&saved, &scan.stdout).unwrap();
    let source = saved.to_str().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&scan.stdout).unwrap();
    let nodes = value["data"]["nodes"].as_array().unwrap();
    let find = |parent: u64, name: &str| {
        nodes
            .iter()
            .find(|n| n["parent_id"] == parent && n["name"] == name)
            .unwrap()
    };
    let valid = find(0, "valid")["id"].as_u64().unwrap();
    let ordinary = find(0, "ordinary")["id"].as_u64().unwrap();
    let covered = find(valid, "node_modules");
    let plain = find(ordinary, "node_modules");
    assert_eq!(covered["clean_rule_id"], "node.node_modules");
    assert!(plain.get("clean_rule_id").is_none());
    let (valid, covered) = (valid.to_string(), covered["id"].to_string());
    for (verb, node) in [("list", valid.as_str()), ("explain", covered.as_str())] {
        for (lang, hint) in [("en", "Review in Clean"), ("zh-CN", "前往清理审阅")] {
            let out = run(&[
                "--language",
                lang,
                "analyze",
                verb,
                "--snapshot",
                source,
                "--node",
                node,
            ]);
            assert!(
                out.status.success()
                    && stdout(&out).contains(hint)
                    && stdout(&out).contains("node.node_modules"),
                "{}",
                stdout(&out)
            );
        }
    }
    #[cfg(windows)]
    {
        let plain = plain["id"].to_string();
        let output = fixture.path().join("trash.json");
        let output = output.to_str().unwrap();
        let created = run(&[
            "analyze",
            "trash-plan",
            "--snapshot",
            source,
            "--select",
            &covered,
            "--select",
            &valid,
            "--select",
            &plain,
            "--output",
            output,
        ]);
        assert!(created.status.success(), "{}", stderr(&created));
        let plan: serde_json::Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
        assert_eq!(plan["refused"].as_array().unwrap().len(), 2);
        let preview = run(&[
            "analyze",
            "trash-preview",
            "--plan",
            output,
            "--format",
            "json",
        ]);
        assert!(preview.status.success(), "{}", stderr(&preview));
        let result: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
        assert_eq!(result["data"]["items"].as_array().unwrap().len(), 1);
        assert_eq!(result["data"]["items"][0]["node_id"].to_string(), plain);
        assert!(
            result["data"]["refused"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["reason_code"] == "clean_managed"
                    && row["rule_id"] == "node.node_modules")
        );
    }
}

#[test]
fn analyze_access_time_in_list_largest_and_explain_includes_legacy_unknown() {
    let t = TempDir::new().unwrap();
    let root = t.path().join("root");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("archive.bin"), b"fixture").unwrap();
    let scan = devsweep(&[
        "analyze",
        "scan",
        "--root",
        root.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(scan.status.success(), "{}", stderr(&scan));
    let mut document: serde_json::Value = serde_json::from_slice(&scan.stdout).unwrap();
    let file = t.path().join("snapshot.json");
    let path = file.to_str().unwrap();
    for known in [true, false] {
        let node = &mut document["data"]["nodes"][1];
        if known {
            node["last_accessed_ms"] = 1_700_000_000_000u64.into();
        } else {
            node.as_object_mut().unwrap().remove("last_accessed_ms");
        }
        fs::write(&file, serde_json::to_vec(&document).unwrap()).unwrap();
        for (command, key, argument) in [
            ("list", "--node", "0"),
            ("largest", "--min-bytes", "0"),
            ("explain", "--node", "1"),
        ] {
            let args = ["analyze", command, "--snapshot", path, key, argument];
            let output = devsweep(&[&args[..], &["--format", "json"]].concat());
            assert!(output.status.success(), "{}", stderr(&output));
            let doc: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            let row = match command {
                "list" => &doc["data"]["children"][0],
                "largest" => &doc["data"]["files"][0],
                _ => &doc["data"],
            };
            assert_eq!(
                row.get("last_accessed_ms").unwrap().as_u64(),
                known.then_some(1_700_000_000_000)
            );
            for (lang, label, unknown) in [
                ("en", "Days since last access", "unknown"),
                ("zh-CN", "距上次访问天数", "未知"),
            ] {
                let human = devsweep(&[&["--language", lang][..], &args[..]].concat());
                assert!(human.status.success(), "{}", stderr(&human));
                let rendered = stdout(&human);
                let access = rendered.lines().find(|line| line.contains(label)).unwrap();
                assert_eq!(access.contains(unknown), !known, "{access}");
            }
        }
    }
}

#[test]
fn analyze_largest_ranks_retained_files_and_reports_snapshot_coverage() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path().join("rank");
    fs::create_dir(&root).unwrap();
    for (name, size) in [("z.bin", 9), ("a.bin", 9), ("b.bin", 8), ("x.bin", 3)] {
        fs::write(root.join(name), vec![0; size]).unwrap();
    }
    let scanned = devsweep(&[
        "analyze",
        "scan",
        "--root",
        root.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(scanned.status.success(), "{}", stderr(&scanned));
    let mut envelope: serde_json::Value = serde_json::from_slice(&scanned.stdout).unwrap();
    envelope["data"]["completeness"] = "partial_budget".into();
    let file = fixture.path().join("saved.json");
    fs::write(&file, serde_json::to_vec(&envelope).unwrap()).unwrap();
    let path = file.to_str().unwrap();
    let args = [
        "analyze",
        "largest",
        "--snapshot",
        path,
        "--min-bytes",
        "8",
        "--limit",
        "2",
    ];
    let output = devsweep(&[&args[..], &["--format", "json"]].concat());
    assert!(output.status.success(), "{}", stderr(&output));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["command"], "analyze.largest");
    assert_eq!(value["outcome"], "partial");
    let data = &value["data"];
    assert_eq!(data["retained_files_only"], true);
    assert_eq!(data["matching_files"], 3);
    assert_eq!(data["files"].as_array().unwrap().len(), 2);
    assert!(
        data["files"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("a.bin")
    );
    assert!(
        data["files"][1]["path"]
            .as_str()
            .unwrap()
            .ends_with("z.bin")
    );
    for (lang, expected) in [
        ("en", "retained in the snapshot"),
        ("zh-CN", "仅限快照中保留的文件"),
    ] {
        let human = devsweep(&[&args[..], &["--language", lang]].concat());
        let rendered = stdout(&human);
        assert!(rendered.contains(expected));
        assert!(rendered.contains(if lang == "en" {
            "Some paths were not observed"
        } else {
            "部分路径未能扫描"
        }));
    }
    let empty = devsweep(&["analyze", "largest", "--snapshot", path, "--format", "json"]);
    let value: serde_json::Value = serde_json::from_slice(&empty.stdout).unwrap();
    assert_eq!(value["data"]["files"], serde_json::json!([]));
    assert!(
        !devsweep(&["analyze", "largest", "--snapshot", path, "--limit", "1001"])
            .status
            .success()
    );
}

#[test]
fn developer_cache_rules_explain_coverage_and_rebuild_cost_in_both_languages() {
    let machine = devsweep(&["clean", "rules", "list", "--format", "json"]);
    assert_eq!(machine.status.code(), Some(0), "{}", stderr(&machine));
    let json: serde_json::Value = serde_json::from_slice(&machine.stdout).unwrap();
    let rules = json["data"]["rules"].as_array().unwrap();
    let en = devsweep(&["--language", "en", "clean", "rules", "list"]);
    let zh = devsweep(&["--language", "zh-CN", "clean", "rules", "list"]);
    assert_eq!(en.status.code(), Some(0));
    assert_eq!(zh.status.code(), Some(0));
    for (id, en_cost, zh_cost) in [
        (
            "windows.node_gyp.headers",
            "download the headers",
            "重新下载头文件",
        ),
        (
            "windows.electron.downloads",
            "download its archives",
            "重新下载安装包",
        ),
        (
            "windows.tsserver.typings",
            "fetch type declarations",
            "重新获取类型声明",
        ),
        (
            "windows.pyinstaller.bincache",
            "process the binaries",
            "重新处理二进制文件",
        ),
    ] {
        let rule = rules.iter().find(|r| r["id"] == id).expect(id);
        assert_eq!(rule["safety_class"], "inspect_only", "{id}");
        assert_eq!(rule["platform_applicability"], "windows");
        for (output, reason, cost) in [
            (&en, "Coverage only", en_cost),
            (&zh, "仅记录覆盖", zh_cost),
        ] {
            let text = stdout(output);
            let line = text.lines().find(|line| line.contains(id)).expect(id);
            assert!(line.contains(reason) && line.contains(cost), "{line}");
        }
    }
}

#[test]
fn registered_chromium_rules_are_listed_and_explained_in_both_languages() {
    let channels = [
        ("windows.chrome_beta.cache", "Chrome Beta"),
        ("windows.chrome_canary.cache", "Chrome Canary"),
        ("windows.edge_beta.cache", "Edge Beta"),
        ("windows.edge_dev.cache", "Edge Dev"),
        ("windows.brave.cache", "Brave"),
        ("windows.vivaldi.cache", "Vivaldi"),
        ("windows.opera.cache", "Opera"),
        ("windows.opera_gx.cache", "Opera GX"),
    ];
    let machine = devsweep(&["clean", "rules", "list", "--format", "json"]);
    let settings = TempDir::new().unwrap();
    let store = settings
        .path()
        .join("DevSweep/settings/presentation-v1.json");
    fs::create_dir_all(store.parent().unwrap()).unwrap();
    fs::write(&store, br#"{"schema_version":1,"language":"zh-CN"}"#).unwrap();
    let chinese = Command::new(env!("CARGO_BIN_EXE_devsweep"))
        .args(["clean", "rules", "list", "--format", "json"])
        .env("APPDATA", settings.path())
        .env("XDG_CONFIG_HOME", settings.path())
        .env("LOCALAPPDATA", settings.path())
        .output()
        .unwrap();
    assert_eq!(chinese.status.code(), Some(0));
    assert_eq!(
        machine.stdout, chinese.stdout,
        "rule JSON ignores saved presentation language"
    );
    assert!(machine.status.success(), "{}", stderr(&machine));
    let json: serde_json::Value = serde_json::from_slice(&machine.stdout).unwrap();
    assert_eq!(json["schema_version"], 1);
    let rules = json["data"]["rules"].as_array().unwrap();
    for (id, _) in channels {
        let rule = rules.iter().find(|rule| rule["id"] == id).unwrap();
        assert_eq!(rule["scope"], "global");
        assert_eq!(rule["platform_applicability"], "windows");
        assert_eq!(rule["safety_class"], "trash");
        assert_eq!(rule["risk"], "medium");
    }
    for (language, evidence) in [("en", "registered profiles"), ("zh-CN", "已登记配置文件")]
    {
        let list = devsweep(&["--language", language, "clean", "rules", "list"]);
        assert!(list.status.success(), "{}", stderr(&list));
        let list = stdout(&list);
        for (id, channel) in channels {
            let line = list.lines().find(|line| line.contains(id)).unwrap();
            assert!(line.contains(channel) && line.contains(evidence), "{line}");
            let show = devsweep(&["--language", language, "clean", "rules", "show", "--id", id]);
            assert!(show.status.success(), "{}", stderr(&show));
            let show = stdout(&show);
            assert!(
                show.contains(id) && show.contains(channel) && show.contains(evidence),
                "{show}"
            );
        }
    }
}

#[test]
fn software_inventory_v1_optional_evidence_and_legacy_contract() {
    use devsweep_core::software::{
        SoftwareInventoryV1, software_inventory_fingerprint, validated_installed_on,
    };
    let legacy = include_str!("../../devsweep-core/tests/fixtures/software/inventory-legacy.json");
    let populated =
        include_str!("../../devsweep-core/tests/fixtures/software/inventory-evidence.json");
    for (raw, has_evidence) in [(legacy, false), (populated, true)] {
        let inventory: SoftwareInventoryV1 = serde_json::from_str(raw).unwrap();
        assert_eq!(inventory.version, 1);
        assert_eq!(
            software_inventory_fingerprint(&inventory).unwrap(),
            inventory.fingerprint
        );
        let value = serde_json::to_value(&inventory).unwrap();
        assert_eq!(
            value,
            serde_json::from_str::<serde_json::Value>(raw).unwrap()
        );
        let row = &value["entries"][0];
        let mut expected = vec![
            "display_name",
            "eligibility",
            "id",
            "identity",
            "last_used",
            "provenance",
            "publisher",
            "scope",
            "size",
            "version",
        ];
        if has_evidence {
            expected.extend(["icon", "installed_on"]);
            assert_eq!(row["icon"]["path"], r"C:\Fixture Apps\Evidence.exe");
            assert_eq!(row["icon"]["index"], -101);
            assert_eq!(
                validated_installed_on(inventory.entries[0].installed_on.as_deref()),
                Some("2024-02-29")
            );
            assert_eq!(row["icon"].as_object().unwrap().len(), 2);
        } else {
            assert_eq!(
                inventory.fingerprint,
                "sha256:78020d9bcae6440a1857e3e9de9b8c83d52c9663ed2164a03821b6afbbd30457"
            );
            assert!(inventory.entries[0].icon.is_none());
            assert!(inventory.entries[0].installed_on.is_none());
        }
        expected.sort_unstable();
        assert_eq!(
            row.as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            expected
        );
        for forbidden in ["UninstallString", "QuietUninstallString", "program", "argv"] {
            assert!(!raw.contains(forbidden));
        }
    }

    let mut value: serde_json::Value = serde_json::from_str(populated).unwrap();
    for wrong in [serde_json::json!("-101"), serde_json::json!(2147483648_u64)] {
        value["entries"][0]["icon"]["index"] = wrong;
        assert!(serde_json::from_value::<SoftwareInventoryV1>(value.clone()).is_err());
    }
    value["entries"][0]["icon"] = serde_json::Value::Null;
    value["entries"][0]["installed_on"] = serde_json::Value::Null;
    let absent: SoftwareInventoryV1 = serde_json::from_value(value).unwrap();
    assert!(absent.entries[0].icon.is_none());
    assert!(absent.entries[0].installed_on.is_none());
}

#[test]
fn software_msi_saved_plan_and_closed_optional_registration_contract() {
    use devsweep_core::software::{
        MsiContext, MsiRegistrationEvidenceV1, SoftwareEligibility, SoftwareEligibilityReason,
        SoftwareEligibilityState, SoftwareIdentity, SoftwareInventoryV1, software_entry_id,
        software_inventory_fingerprint,
    };
    let mut inventory: SoftwareInventoryV1 = serde_json::from_str(include_str!(
        "../../devsweep-core/tests/fixtures/software/inventory-legacy.json"
    ))
    .unwrap();
    let identity = SoftwareIdentity::Msi {
        product_code: "{12345678-1234-1234-1234-1234567890AB}".to_string(),
        context: MsiContext::UserUnmanaged,
    };
    inventory.observed_at_unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    inventory.entries[0].identity = identity;
    inventory.entries[0].id = software_entry_id(&inventory.entries[0].identity).unwrap();
    inventory.entries[0].eligibility = SoftwareEligibility {
        state: SoftwareEligibilityState::Selectable,
        reason: SoftwareEligibilityReason::EligibleCurrentUserMsi,
    };
    inventory.entries[0].msi_registration = Some(MsiRegistrationEvidenceV1 {
        user_sid: "S-1-5-21-100".to_string(),
        package_code: "{12345678-1234-1234-1234-1234567890AB}".to_string(),
        registration_digest: format!("sha256:{}", "a".repeat(64)),
        tool_digest: format!("sha256:{}", "b".repeat(64)),
    });
    inventory.fingerprint = software_inventory_fingerprint(&inventory).unwrap();
    let mut value = serde_json::to_value(&inventory).unwrap();
    assert_eq!(
        value["entries"][0]["msi_registration"]
            .as_object()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        serde_json::from_value::<SoftwareInventoryV1>(value.clone()).unwrap(),
        inventory
    );
    value["entries"][0]["msi_registration"]["program"] = "untrusted".into();
    assert!(serde_json::from_value::<SoftwareInventoryV1>(value).is_err());
    let directory = TempDir::new().unwrap();
    let input = directory.path().join("inventory.json");
    let output = directory.path().join("plan.json");
    fs::write(&input, serde_json::to_vec(&inventory).unwrap()).unwrap();
    let result = devsweep(&[
        "software",
        "plan",
        "--inventory",
        input.to_str().unwrap(),
        "--select",
        &inventory.entries[0].id,
        "--output",
        output.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr(&result));
    let saved = fs::read_to_string(&output).unwrap();
    for forbidden in [
        "msi_registration",
        "S-1-5",
        "tool_digest",
        "program",
        "argv",
    ] {
        assert!(!saved.contains(forbidden));
    }
    for argv in [
        vec!["software", "uninstall", "--plan", "plan.json", "--confirm"],
        vec![
            "software",
            "uninstall",
            "--plan",
            "plan.json",
            "--preview-digest",
            "sha256:invalid",
        ],
    ] {
        assert_eq!(devsweep(&argv).status.code(), Some(2));
    }
    if let SoftwareIdentity::Msi { product_code, .. } = &mut inventory.entries[0].identity {
        product_code.push_str(" /i injected");
    }
    inventory.entries[0].id = software_entry_id(&inventory.entries[0].identity).unwrap();
    inventory.fingerprint = software_inventory_fingerprint(&inventory).unwrap();
    fs::write(&input, serde_json::to_vec(&inventory).unwrap()).unwrap();
    let rejected = directory.path().join("rejected.json");
    let result = devsweep(&[
        "software",
        "plan",
        "--inventory",
        input.to_str().unwrap(),
        "--select",
        &inventory.entries[0].id,
        "--output",
        rejected.to_str().unwrap(),
    ]);
    assert!(!result.status.success());
    assert!(!rejected.exists());
}

#[test]
fn history_totals_known_and_legacy_unknown_moves_are_localized() {
    let root = TempDir::new().unwrap();
    let journal = root.path().join("DevSweep/audit/v1/clean.jsonl");
    fs::create_dir_all(journal.parent().unwrap()).unwrap();
    let execute = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_devsweep"))
            .args(["history", "totals"])
            .args(args)
            .env("LOCALAPPDATA", root.path())
            .env("APPDATA", root.path())
            .output()
            .unwrap()
    };
    let record = include_str!(
        "../../devsweep-core/tests/fixtures/history/clean-v1/execution-transition.jsonl"
    )
    .lines()
    .last()
    .unwrap()
    .replace("\"command\"", "\"move_to_trash\"");
    let known = record.replace(
        "\"duration_ms\":12",
        "\"duration_ms\":12,\"estimated_bytes\":512",
    );
    for (content, expected, unknown) in [
        (String::new(), 0, 0),
        (format!("{known}\n"), 512, 0),
        (
            format!(
                "{known}\n{}\n",
                record.replace("op-clean-v1-fixture", "older")
            ),
            512,
            1,
        ),
    ] {
        fs::write(&journal, content).unwrap();
        let result = execute(&["--format", "json"]);
        let expected_exit = if unknown == 0 { 0 } else { 5 };
        assert_eq!(
            result.status.code(),
            Some(expected_exit),
            "{}",
            stderr(&result)
        );
        let value: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(
            value["outcome"],
            if unknown == 0 { "succeeded" } else { "partial" }
        );
        assert_eq!(
            value["data"]["clean"],
            serde_json::json!({"known_bytes":expected, "unknown_records":unknown, "lower_bound":unknown != 0})
        );
        assert_eq!(value["data"]["software"]["succeeded"], 0);
        assert_eq!(value["data"]["optimize"]["succeeded"], 0);
        for (locale, minimum) in [("en", "at least"), ("zh-CN", "至少")] {
            let result = execute(&["--language", locale]);
            assert_eq!(
                result.status.code(),
                Some(expected_exit),
                "{}",
                stderr(&result)
            );
            assert_eq!(stdout(&result).contains(minimum), unknown != 0);
        }
    }
}

#[test]
fn clean_preview_help_explains_selection_and_gives_read_only_examples() {
    for (language, selection, lower_bound) in [
        ("en", "selected targets", "lower bound"),
        ("zh-CN", "已选目标", "下界"),
    ] {
        let output = devsweep(&["--language", language, "clean", "preview", "--help"]);
        assert!(output.status.success(), "{}", stderr(&output));
        let help = stdout(&output);
        assert!(
            help.contains(selection) && help.contains(lower_bound),
            "{help}"
        );
        assert!(
            help.contains("devsweep clean preview --plan plan.json\n"),
            "{help}"
        );
        assert!(
            help.contains("devsweep clean preview --plan plan.json --format json"),
            "{help}"
        );
    }
}

#[test]
fn history_help_includes_the_status_audit_domain() {
    let output = devsweep(&["history", "list", "--help"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains("status"));
    assert!(text.contains("software"));
}

#[test]
fn software_plan_reads_incremental_evidence_without_adding_it_to_execution_authority() {
    use devsweep_core::software::{SoftwareInventoryV1, software_inventory_fingerprint};
    let mut inventory: SoftwareInventoryV1 = serde_json::from_str(include_str!(
        "../../devsweep-core/tests/fixtures/software/inventory-evidence.json"
    ))
    .unwrap();
    inventory.observed_at_unix_ms = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    // A saved malformed decoration remains fingerprint input; it is never a command.
    inventory.entries[0].installed_on = Some("invalid-date".to_string());
    inventory.fingerprint = software_inventory_fingerprint(&inventory).unwrap();
    let directory = TempDir::new().unwrap();
    let input = directory.path().join("inventory.json");
    let output = directory.path().join("plan.json");
    fs::write(&input, serde_json::to_vec(&inventory).unwrap()).unwrap();
    let result = devsweep(&[
        "software",
        "plan",
        "--inventory",
        input.to_str().unwrap(),
        "--select",
        &inventory.entries[0].id,
        "--output",
        output.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(0), "{}", stderr(&result));
    let plan: serde_json::Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
    assert_eq!(plan["version"], 1);
    assert_eq!(plan["inventory_fingerprint"], inventory.fingerprint);
    assert_eq!(plan["selected_ids"][0], inventory.entries[0].id);
    let text = serde_json::to_string(&plan).unwrap();
    for absent in ["icon", "installed_on", "Evidence.exe", "invalid-date"] {
        assert!(!text.contains(absent));
    }
}

#[test]
fn shell_completions_cover_the_commands_advertised_by_clap() {
    let help = stdout(&devsweep(&["--help"]));
    let commands = help
        .split_once("Commands:\n")
        .unwrap()
        .1
        .split("\n\n")
        .next()
        .unwrap();
    let roots: Vec<_> = commands
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert!(roots.contains(&"clean") && roots.contains(&"history"));
    for (shell, signature) in [
        ("powershell", "Register-ArgumentCompleter"),
        ("bash", "COMPREPLY"),
        ("zsh", "#compdef devsweep"),
        ("fish", "complete -c devsweep"),
    ] {
        let output = devsweep(&["completion", shell]);
        assert!(output.status.success(), "{shell}: {}", stderr(&output));
        let script = stdout(&output);
        assert!(script.contains(signature), "{shell} syntax");
        for root in &roots {
            let completion = match shell {
                "powershell" => format!("[CompletionResult]::new('{root}', '{root}',"),
                "bash" => format!("devsweep,{root})"),
                "zsh" => format!("'{root}:"),
                "fish" => format!("__fish_devsweep_needs_command\" -f -a \"{root}\""),
                _ => unreachable!(),
            };
            assert!(script.contains(&completion), "{shell} omits {root}");
        }
    }
    assert_eq!(devsweep(&["completion", "elvish"]).status.code(), Some(2));
}

#[test]
fn help_exposes_only_the_frozen_roots_in_english_and_chinese() {
    let english = devsweep(&["--help"]);
    assert_eq!(english.status.code(), Some(0));
    let english = stdout(&english);
    for root in [
        "clean", "software", "optimize", "analyze", "status", "history",
    ] {
        assert!(english.contains(root), "English help omits {root}");
    }
    for removed in ["tui", "scan [ROOT]", "inventory [ROOT]", "protect add"] {
        assert!(!english.contains(removed), "English help retains {removed}");
    }

    let chinese = devsweep(&["--language", "zh-CN", "--help"]);
    assert_eq!(chinese.status.code(), Some(0));
    let chinese = stdout(&chinese);
    assert!(chinese.contains("检查、规划"));
    assert!(chinese.contains("直接运行 devsweep"));
    for root in [
        "clean", "software", "optimize", "analyze", "status", "history",
    ] {
        assert!(chinese.contains(root), "Chinese help omits {root}");
    }

    for (path, expected) in [
        (
            ["clean", "execute"].as_slice(),
            [
                "上下文：devsweep clean execute",
                "--language <LANGUAGE>",
                "--preview-digest",
                "sha256:",
            ]
            .as_slice(),
        ),
        (
            ["status", "snapshot"].as_slice(),
            [
                "上下文：devsweep status snapshot",
                "--process-limit",
                "默认 15",
                "范围 1..100",
            ]
            .as_slice(),
        ),
        (
            ["history", "show"].as_slice(),
            ["上下文：devsweep history show", "--operation-id", "必需"].as_slice(),
        ),
    ] {
        let mut args = vec!["--language", "zh-CN"];
        args.extend_from_slice(path);
        args.push("--help");
        let nested = devsweep(&args);
        assert_eq!(
            nested.status.code(),
            Some(0),
            "Chinese nested help {path:?}"
        );
        let nested = stdout(&nested);
        for token in expected {
            assert!(
                nested.contains(token),
                "Chinese help {path:?} omits {token}"
            );
        }
    }

    let digest = format!("sha256:{}", "a".repeat(64));
    let invalid_flag_value = devsweep(&[
        "clean",
        "execute",
        "--plan",
        "plan.json",
        "--preview-digest",
        &digest,
        "--confirm",
        "true",
    ]);
    assert_eq!(invalid_flag_value.status.code(), Some(2));
    assert!(stderr(&invalid_flag_value).contains("unexpected argument 'true'"));
}

#[test]
fn explicit_chinese_language_localizes_human_errors_only() {
    let output = devsweep(&[
        "--language",
        "zh-CN",
        "clean",
        "protect",
        "add",
        "--path",
        "C:/devsweep-missing-protect-path-xyz",
        "--confirm",
    ]);
    assert_eq!(output.status.code(), Some(6));
    assert!(output.stdout.is_empty());
    assert!(stderr(&output).contains("添加保护要求路径已经存在"));
}

#[test]
fn removed_roots_and_authority_omissions_are_usage_exit_two() {
    for root in ["tui", "scan", "inventory", "protect", "rules"] {
        assert_eq!(
            devsweep(&[root]).status.code(),
            Some(2),
            "removed root {root}"
        );
    }
    assert_eq!(
        devsweep(&["clean", "execute", "--plan", "plan.json"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        devsweep(&["software", "uninstall", "--plan", "plan.json"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        devsweep(&["optimize", "run", "--plan", "plan.json"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn every_legacy_migration_fixture_is_rejected_without_conversion() {
    let cases: Vec<Vec<String>> =
        serde_json::from_str(include_str!("fixtures/cli/migration-cases.json")).unwrap();
    for case in cases {
        let args = case.iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(devsweep(&args).status.code(), Some(2), "legacy {case:?}");
    }

    let directory = TempDir::new().unwrap();
    let plan = directory.path().join("legacy-plan.json");
    let bytes = br#"{"version":1,"targets":[]}"#;
    fs::write(&plan, bytes).unwrap();
    let output = devsweep(&["clean", "--plan", plan.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(fs::read(plan).unwrap(), bytes);
}

#[test]
fn bare_redirected_invocation_and_human_live_name_the_tty_contract() {
    let bare = devsweep(&[]);
    assert_eq!(bare.status.code(), Some(2));
    assert!(stderr(&bare).contains("tty_required"));
    let english = devsweep(&["--language", "en"]);
    assert_eq!(english.status.code(), Some(2));
    assert!(stderr(&english).contains("explicit command"));

    let live = devsweep(&["status", "live"]);
    assert_eq!(live.status.code(), Some(2));
    assert!(stderr(&live).contains("--format ndjson"));
}

#[test]
fn json_and_ndjson_are_locale_neutral_and_keep_diagnostics_off_stderr() {
    let first = devsweep(&["status", "snapshot", "--format", "json"]);
    let second = devsweep(&["status", "snapshot", "--format", "json"]);
    let first_code = first.status.code();
    let second_code = second.status.code();
    assert!(
        first_code == Some(0) || first_code == Some(5),
        "snapshot exit {first_code:?}"
    );
    assert!(
        second_code == Some(0) || second_code == Some(5),
        "snapshot exit {second_code:?}"
    );
    assert!(first.stderr.is_empty());
    assert!(second.stderr.is_empty());
    let envelope: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(envelope["schema_version"], 1);
    assert_eq!(envelope["command"], "status.snapshot");
    assert!(envelope["error"].is_null());
    status_v1_contract::decode_snapshot_envelope(&envelope).expect("live snapshot is closed V1");

    let mut child = Command::new(env!("CARGO_BIN_EXE_devsweep"))
        .args(["status", "live", "--format", "ndjson", "--interval", "1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("status live starts");
    let mut stdout = child.stdout.take().expect("live stdout");
    let mut buffer = [0_u8; 4096];
    let _ = stdout.read(&mut buffer);
    drop(stdout);
    let status = child.wait().expect("live exits after pipe close");
    assert_eq!(status.code(), Some(0));
}

#[test]
fn language_is_rejected_for_machine_and_plan_outputs() {
    let machine = devsweep(&[
        "--language",
        "zh-CN",
        "status",
        "snapshot",
        "--format",
        "json",
    ]);
    assert_eq!(machine.status.code(), Some(2));
    assert!(machine.stderr.is_empty());
    let document: serde_json::Value = serde_json::from_slice(&machine.stdout).unwrap();
    assert_eq!(document["error"]["code"], "invalid_cli");

    let plan = devsweep(&[
        "--language",
        "en",
        "optimize",
        "plan",
        "--operation",
        "dns.flush",
        "--output",
        "plan.json",
    ]);
    assert_eq!(plan.status.code(), Some(2));
}

#[test]
fn create_new_refuses_collisions_without_changing_existing_bytes() {
    let directory = TempDir::new().unwrap();
    let output_path = directory.path().join("result.json");
    fs::write(&output_path, b"original bytes").unwrap();
    let output = devsweep(&[
        "status",
        "snapshot",
        "--format",
        "json",
        "--output",
        output_path.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(6));
    assert!(stderr(&output).contains("output_exists"));
    assert_eq!(fs::read(output_path).unwrap(), b"original bytes");
}

#[test]
fn dash_file_sentinels_and_same_input_output_are_rejected() {
    for args in [
        vec!["status", "snapshot", "--output", "-"],
        vec!["clean", "preview", "--plan", "-"],
        vec![
            "clean",
            "preview",
            "--plan",
            "same.json",
            "--output",
            "same.json",
        ],
    ] {
        assert_eq!(devsweep(&args).status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn legacy_audit_paths_are_not_accepted_discovered_or_modified() {
    let directory = TempDir::new().unwrap();
    let arbitrary = directory.path().join("old-audit.jsonl");
    let legacy_default = directory.path().join("devsweep").join("audit.jsonl");
    fs::create_dir_all(legacy_default.parent().unwrap()).unwrap();
    fs::write(&arbitrary, b"arbitrary legacy bytes\n").unwrap();
    fs::write(&legacy_default, b"default legacy bytes\n").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_devsweep"))
        .args(["clean", "--audit-log", arbitrary.to_str().unwrap()])
        .env("APPDATA", directory.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(fs::read(arbitrary).unwrap(), b"arbitrary legacy bytes\n");
    assert_eq!(fs::read(legacy_default).unwrap(), b"default legacy bytes\n");
}

#[test]
fn status_wire_fixtures_are_closed_and_typed() {
    status_v1_contract::verify_canonical_fixtures();
    status_v1_contract::verify_closed_schema_rejections();
}

#[test]
fn status_outcome_excludes_optional_probes_but_requires_supported_groups() {
    let mut envelope: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/cli/status-snapshot.json")).unwrap();
    for group in ["memory", "processes"] {
        envelope["data"][group]["state"] = "available".into();
        envelope["data"][group]
            .as_object_mut()
            .unwrap()
            .remove("reason_codes");
    }
    envelope["data"]["processes"]["value"]["enumerated_count"] = 1.into();
    envelope["data"]["processes"]["value"]["truncated_by_limit"] = false.into();
    envelope["data"]["processes"]["value"]["budget_exhausted"] = false.into();
    envelope["data"]["gpu"] = serde_json::json!({
        "state": "permission_denied",
        "sampled_at_unix_ms": null,
        "reason_code": "access_denied"
    });
    let capabilities = envelope["data"]["unsupported_capabilities"]
        .as_array_mut()
        .unwrap();
    capabilities.insert(
        0,
        serde_json::json!({
            "code": "gpu_utilization",
            "state": "unsupported",
            "reason_code": "not_supported_v1"
        }),
    );
    capabilities.push(serde_json::json!({
        "code": "gpu_name",
        "state": "unsupported",
        "reason_code": "not_supported_v1"
    }));
    envelope["warnings"] = serde_json::json!([]);
    envelope["outcome"] = "success".into();
    status_v1_contract::decode_snapshot_envelope(&envelope)
        .expect("optional GPU and thermal failures do not degrade success");

    let mut identity_missing = envelope.clone();
    identity_missing["data"]["host"] = serde_json::json!({
        "state": "unavailable",
        "sampled_at_unix_ms": null,
        "reason_code": "api_unavailable"
    });
    identity_missing["data"]["disk_activity"] = serde_json::json!({
        "state": "unavailable",
        "sampled_at_unix_ms": null,
        "reason_code": "counter_missing"
    });
    identity_missing["data"]["unsupported_capabilities"]
        .as_array_mut()
        .unwrap()
        .insert(
            5,
            serde_json::json!({
                "code": "physical_disk_activity",
                "state": "unsupported",
                "reason_code": "not_supported_v1"
            }),
        );
    status_v1_contract::decode_snapshot_envelope(&identity_missing)
        .expect("missing host identity or disk activity does not degrade success");
    envelope["outcome"] = "partial".into();
    assert!(status_v1_contract::decode_snapshot_envelope(&envelope).is_err());

    envelope["data"]["cpu"] = serde_json::json!({
        "state": "unavailable",
        "sampled_at_unix_ms": null,
        "reason_code": "api_unavailable"
    });
    envelope["data"]["unsupported_capabilities"]
        .as_array_mut()
        .unwrap()
        .insert(
            5,
            serde_json::json!({
                "code": "cpu_frequency",
                "state": "unsupported",
                "reason_code": "not_supported_v1"
            }),
        );
    status_v1_contract::decode_snapshot_envelope(&envelope)
        .expect("supported CPU failure requires partial");
    envelope["outcome"] = "success".into();
    assert!(status_v1_contract::decode_snapshot_envelope(&envelope).is_err());
}

#[test]
fn reference_and_migration_documents_cover_the_breaking_surface() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let english = fs::read_to_string(root.join("docs/reference/cli.md")).unwrap();
    let chinese = fs::read_to_string(root.join("docs/zh/reference/cli.md")).unwrap();
    let migration = fs::read_to_string(root.join("docs/guide/cli-migration.md")).unwrap();
    for command in [
        "clean scan",
        "clean plan",
        "software inventory",
        "software uninstall",
        "optimize run",
        "analyze scan",
        "status snapshot",
        "status live",
        "history show",
    ] {
        assert!(
            english.contains(command),
            "English reference omits {command}"
        );
        assert!(
            chinese.contains(command),
            "Chinese reference omits {command}"
        );
    }
    for legacy in [
        "devsweep tui",
        "devsweep scan",
        "devsweep inventory",
        "--audit-log",
        "devsweep protect",
        "devsweep rules",
        "%APPDATA%\\devsweep\\audit.jsonl",
    ] {
        assert!(migration.contains(legacy), "migration guide omits {legacy}");
    }
    assert!(migration.contains("no automatic discovery, import, conversion, or replay"));
}

mod status_v1_contract {
    #![allow(dead_code)]

    use serde_json::{Map, Value};

    type DecodeResult<T> = Result<T, String>;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct SnapshotEnvelopeV1 {
        outcome: Outcome,
        data: StatusSnapshotV1,
        warnings: Vec<String>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Outcome {
        Success,
        Partial,
        Failed,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct StatusSnapshotV1 {
        snapshot_id: String,
        sampled_at_unix_ms: u64,
        sample_window_ms: u32,
        logical_processor_count: u32,
        host: AvailabilityV1<HostV1>,
        cpu: AvailabilityV1<CpuV1>,
        memory: AvailabilityV1<MemoryV1>,
        volumes: AvailabilityV1<VolumesV1>,
        network: AvailabilityV1<NetworkV1>,
        disk_activity: AvailabilityV1<DiskActivityV1>,
        power: AvailabilityV1<PowerV1>,
        gpu: AvailabilityV1<GpuV1>,
        thermal: AvailabilityV1<ThermalV1>,
        processes: AvailabilityV1<ProcessesV1>,
        unsupported_capabilities: Vec<UnsupportedCapabilityV1>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct HostV1 {
        cpu_model: Option<String>,
        os_version: Option<String>,
        boot_time_unix_ms: Option<u64>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct DiskActivityV1 {
        read_bytes_per_second: u64,
        write_bytes_per_second: u64,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GpuV1 {
        adapters: Vec<GpuAdapterV1>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct GpuAdapterV1 {
        adapter_id: String,
        utilization_basis_points: u32,
        name: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ThermalV1 {
        zones: Vec<ThermalZoneV1>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ThermalZoneV1 {
        zone_id: String,
        temperature_tenths_celsius: i32,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum AvailabilityV1<T> {
        Available {
            sampled_at_unix_ms: u64,
            age_ms: u64,
            value: T,
        },
        Partial {
            sampled_at_unix_ms: u64,
            age_ms: u64,
            value: T,
            reason_codes: Vec<String>,
        },
        Unavailable {
            sampled_at_unix_ms: Option<u64>,
            reason_code: String,
        },
        PermissionDenied {
            sampled_at_unix_ms: Option<u64>,
            reason_code: String,
        },
        Unsupported {
            reason_code: String,
        },
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct CpuV1 {
        system_utilization_basis_points: u32,
        frequency_mhz: Option<u32>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct MemoryV1 {
        total_bytes: u64,
        available_bytes: u64,
        used_bytes: u64,
        commit_used_bytes: Option<u64>,
        commit_limit_bytes: Option<u64>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct VolumesV1 {
        items: Vec<VolumeV1>,
        complete: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct VolumeV1 {
        volume_id: String,
        mount_points: Vec<String>,
        total_bytes: u64,
        available_bytes: u64,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NetworkV1 {
        interval_ms: u32,
        interfaces: Vec<NetworkInterfaceV1>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct NetworkInterfaceV1 {
        interface_luid: String,
        name: String,
        rx_bytes_per_second: u64,
        tx_bytes_per_second: u64,
        kind: Option<NetworkKind>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum NetworkKind {
        Ethernet,
        Wireless,
        Other,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum AcState {
        Online,
        Offline,
        Unknown,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct PowerV1 {
        battery_present: bool,
        ac_state: AcState,
        charge_basis_points: Option<u32>,
        remaining_seconds: Option<u64>,
        full_charge_basis_points: Option<u32>,
        cycle_count: Option<u32>,
        rate_milliwatts: Option<i32>,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ProcessesV1 {
        items: Vec<ProcessV1>,
        enumerated_count: u32,
        returned_count: u32,
        requested_limit: u32,
        enumeration_ceiling: u32,
        detail_budget_ms: u32,
        truncated_by_limit: bool,
        budget_exhausted: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ProcessV1 {
        pid: u32,
        name: String,
        cpu_basis_points_of_one_logical_core: u32,
        sustained_cpu_since_unix_ms: Option<u64>,
        private_bytes: u64,
        read_bytes_per_second: u64,
        write_bytes_per_second: u64,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum UnsupportedCode {
        GpuUtilization,
        Vram,
        Thermal,
        Fan,
        Smart,
        PhysicalDiskActivity,
        CpuFrequency,
        BatteryHealth,
        BatteryCycleCount,
        BatteryRate,
        GpuName,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct UnsupportedCapabilityV1 {
        code: UnsupportedCode,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum StatusEventV1 {
        Started {
            common: EventCommon,
            interval_ms: u32,
            process_limit: u32,
        },
        Snapshot {
            common: EventCommon,
            data: Box<StatusSnapshotV1>,
        },
        TickSkipped {
            common: EventCommon,
            skipped_total: u64,
        },
        Terminal {
            common: EventCommon,
            reason: TerminalReason,
            error_code: Option<String>,
        },
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct EventCommon {
        operation_id: String,
        sequence: u64,
        emitted_at_unix_ms: u64,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum TerminalReason {
        Completed,
        Canceled,
        BrokenPipe,
        ProducerError,
    }

    struct ClosedObject {
        context: String,
        fields: Map<String, Value>,
    }

    impl ClosedObject {
        fn decode(value: Value, context: impl Into<String>) -> DecodeResult<Self> {
            let context = context.into();
            let fields = value
                .as_object()
                .cloned()
                .ok_or_else(|| format!("{context} must be an object"))?;
            Ok(Self { context, fields })
        }

        fn take(&mut self, key: &str) -> DecodeResult<Value> {
            self.fields
                .remove(key)
                .ok_or_else(|| format!("{} missing {key}", self.context))
        }

        fn take_string(&mut self, key: &str) -> DecodeResult<String> {
            self.take(key)?
                .as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("{}.{} must be a string", self.context, key))
        }

        fn take_nonempty_string(&mut self, key: &str) -> DecodeResult<String> {
            let value = self.take_string(key)?;
            if value.is_empty() {
                return Err(format!("{}.{} must not be empty", self.context, key));
            }
            Ok(value)
        }

        fn take_identifier(&mut self, key: &str) -> DecodeResult<String> {
            let value = self.take_nonempty_string(key)?;
            if !value
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
            {
                return Err(format!(
                    "{}.{} must be a closed ASCII identifier",
                    self.context, key
                ));
            }
            Ok(value)
        }

        fn take_u64(&mut self, key: &str) -> DecodeResult<u64> {
            self.take(key)?.as_u64().ok_or_else(|| {
                format!("{}.{} must be a nonnegative u64 integer", self.context, key)
            })
        }

        fn take_u32(&mut self, key: &str) -> DecodeResult<u32> {
            u32::try_from(self.take_u64(key)?)
                .map_err(|_| format!("{}.{} must fit u32", self.context, key))
        }

        fn take_bool(&mut self, key: &str) -> DecodeResult<bool> {
            self.take(key)?
                .as_bool()
                .ok_or_else(|| format!("{}.{} must be a boolean", self.context, key))
        }

        fn take_nullable_u64(&mut self, key: &str) -> DecodeResult<Option<u64>> {
            let value = self.take(key)?;
            if value.is_null() {
                Ok(None)
            } else {
                value.as_u64().map(Some).ok_or_else(|| {
                    format!(
                        "{}.{} must be null or a nonnegative u64 integer",
                        self.context, key
                    )
                })
            }
        }

        fn take_nullable_u32(&mut self, key: &str) -> DecodeResult<Option<u32>> {
            self.take_nullable_u64(key)?
                .map(|value| {
                    u32::try_from(value)
                        .map_err(|_| format!("{}.{} must fit u32", self.context, key))
                })
                .transpose()
        }

        fn take_nullable_i32(&mut self, key: &str) -> DecodeResult<Option<i32>> {
            let value = self.take(key)?;
            if value.is_null() {
                return Ok(None);
            }
            value
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .map(Some)
                .ok_or_else(|| format!("{}.{} must be null or an i32 integer", self.context, key))
        }

        fn take_nullable_nonempty_string(&mut self, key: &str) -> DecodeResult<Option<String>> {
            match self.take(key)? {
                Value::Null => Ok(None),
                Value::String(text) if !text.is_empty() => Ok(Some(text)),
                _ => Err(format!(
                    "{}.{} must be null or a nonempty string",
                    self.context, key
                )),
            }
        }

        fn take_null(&mut self, key: &str) -> DecodeResult<()> {
            if self.take(key)?.is_null() {
                Ok(())
            } else {
                Err(format!("{}.{} must be null", self.context, key))
            }
        }

        fn take_array<T, F>(&mut self, key: &str, mut decode: F) -> DecodeResult<Vec<T>>
        where
            F: FnMut(Value, usize) -> DecodeResult<T>,
        {
            self.take(key)?
                .as_array()
                .cloned()
                .ok_or_else(|| format!("{}.{} must be an array", self.context, key))?
                .into_iter()
                .enumerate()
                .map(|(index, value)| decode(value, index))
                .collect()
        }

        fn finish(self) -> DecodeResult<()> {
            if self.fields.is_empty() {
                Ok(())
            } else {
                Err(format!(
                    "{} has unknown fields {:?}",
                    self.context,
                    self.fields.keys().collect::<Vec<_>>()
                ))
            }
        }
    }

    impl SnapshotEnvelopeV1 {
        fn decode(value: Value) -> DecodeResult<Self> {
            let mut object = ClosedObject::decode(value, "status snapshot envelope")?;
            if object.take_u32("schema_version")? != 1 {
                return Err("status snapshot schema_version must be 1".to_string());
            }
            if object.take_string("command")? != "status.snapshot" {
                return Err("status snapshot command must be status.snapshot".to_string());
            }
            let outcome = match object.take_string("outcome")?.as_str() {
                "success" => Outcome::Success,
                "partial" => Outcome::Partial,
                "failed" => Outcome::Failed,
                other => return Err(format!("unsupported snapshot outcome {other}")),
            };
            let data = StatusSnapshotV1::decode(object.take("data")?)?;
            let expected_outcome = if data.supported_group_is_degraded() {
                Outcome::Partial
            } else {
                Outcome::Success
            };
            if outcome != expected_outcome {
                return Err(
                    "status snapshot outcome must reflect supported-group availability".to_string(),
                );
            }
            let warnings = object.take_array("warnings", |value, index| {
                let warning = value
                    .as_str()
                    .ok_or_else(|| format!("warning {index} must be a string"))?
                    .to_string();
                require_identifier(&warning, &format!("warning {index}"))?;
                Ok(warning)
            })?;
            object.take_null("error")?;
            object.finish()?;
            Ok(Self {
                outcome,
                data,
                warnings,
            })
        }
    }

    impl StatusSnapshotV1 {
        fn supported_group_is_degraded(&self) -> bool {
            self.cpu.is_degraded()
                || self.memory.is_degraded()
                || self.volumes.is_degraded()
                || self.network.is_degraded()
                || self.power.is_degraded()
                || self.processes.is_degraded()
        }

        fn decode(value: Value) -> DecodeResult<Self> {
            let mut object = ClosedObject::decode(value, "StatusSnapshotV1")?;
            let snapshot_id = object.take_nonempty_string("snapshot_id")?;
            let sampled_at_unix_ms = object.take_u64("sampled_at_unix_ms")?;
            let sample_window_ms = object.take_u32("sample_window_ms")?;
            let logical_processor_count = object.take_u32("logical_processor_count")?;
            if logical_processor_count == 0 {
                return Err("logical_processor_count must be positive".to_string());
            }
            let host = decode_availability(object.take("host")?, "host", decode_host)?;
            let cpu = decode_availability(object.take("cpu")?, "cpu", decode_cpu)?;
            let memory = decode_availability(object.take("memory")?, "memory", decode_memory)?;
            let volumes = decode_availability(object.take("volumes")?, "volumes", decode_volumes)?;
            let network = decode_availability(object.take("network")?, "network", decode_network)?;
            let disk_activity = decode_availability(
                object.take("disk_activity")?,
                "disk_activity",
                decode_disk_activity,
            )?;
            let power = decode_availability(object.take("power")?, "power", decode_power)?;
            let gpu = decode_availability(object.take("gpu")?, "gpu", decode_gpu)?;
            let thermal = decode_availability(object.take("thermal")?, "thermal", decode_thermal)?;
            let processes =
                decode_availability(object.take("processes")?, "processes", decode_processes)?;
            validate_process_availability(&processes)?;
            let unsupported_capabilities = object
                .take_array("unsupported_capabilities", |value, index| {
                    decode_unsupported(value, index)
                })?;
            let actual = unsupported_capabilities
                .iter()
                .map(|capability| capability.code)
                .collect::<Vec<_>>();
            let frequency = cpu.value().and_then(|cpu| cpu.frequency_mhz);
            let battery = power.value();
            let gpu_named = gpu
                .value()
                .is_some_and(|gpu| gpu.adapters.iter().all(|adapter| adapter.name.is_some()));
            let expected = [
                (UnsupportedCode::GpuUtilization, !gpu.has_value()),
                (UnsupportedCode::Vram, true),
                (UnsupportedCode::Thermal, !thermal.has_value()),
                (UnsupportedCode::Fan, true),
                (UnsupportedCode::Smart, true),
                (
                    UnsupportedCode::PhysicalDiskActivity,
                    !disk_activity.has_value(),
                ),
                (UnsupportedCode::CpuFrequency, frequency.is_none()),
                (
                    UnsupportedCode::BatteryHealth,
                    battery
                        .and_then(|power| power.full_charge_basis_points)
                        .is_none(),
                ),
                (
                    UnsupportedCode::BatteryCycleCount,
                    battery.and_then(|power| power.cycle_count).is_none(),
                ),
                (
                    UnsupportedCode::BatteryRate,
                    battery.and_then(|power| power.rate_milliwatts).is_none(),
                ),
                (UnsupportedCode::GpuName, !gpu_named),
            ]
            .into_iter()
            .filter_map(|(code, listed)| listed.then_some(code))
            .collect::<Vec<_>>();
            if actual != expected {
                return Err(
                    "Status V1 unsupported capabilities must list each static code once and every probed code only without a value"
                        .to_string(),
                );
            }
            object.finish()?;
            Ok(Self {
                snapshot_id,
                sampled_at_unix_ms,
                sample_window_ms,
                logical_processor_count,
                host,
                cpu,
                memory,
                volumes,
                network,
                disk_activity,
                power,
                gpu,
                thermal,
                processes,
                unsupported_capabilities,
            })
        }
    }

    impl<T> AvailabilityV1<T> {
        fn has_value(&self) -> bool {
            matches!(self, Self::Available { .. } | Self::Partial { .. })
        }

        fn value(&self) -> Option<&T> {
            match self {
                Self::Available { value, .. } | Self::Partial { value, .. } => Some(value),
                _ => None,
            }
        }

        fn is_degraded(&self) -> bool {
            matches!(
                self,
                Self::Partial { .. } | Self::Unavailable { .. } | Self::PermissionDenied { .. }
            )
        }
    }

    fn validate_process_availability(processes: &AvailabilityV1<ProcessesV1>) -> DecodeResult<()> {
        match processes {
            AvailabilityV1::Available { value, .. } => {
                if value.truncated_by_limit || value.budget_exhausted {
                    return Err(
                        "truncated or budget-exhausted processes must be partial".to_string()
                    );
                }
            }
            AvailabilityV1::Partial {
                value,
                reason_codes,
                ..
            } => {
                if value.truncated_by_limit
                    && !reason_codes.iter().any(|code| code == "process_limit")
                {
                    return Err("process_limit reason is required for limit truncation".to_string());
                }
                if value.budget_exhausted
                    && !reason_codes
                        .iter()
                        .any(|code| code == "detail_budget_exhausted")
                {
                    return Err(
                        "detail_budget_exhausted reason is required for budget truncation"
                            .to_string(),
                    );
                }
            }
            AvailabilityV1::Unavailable { .. }
            | AvailabilityV1::PermissionDenied { .. }
            | AvailabilityV1::Unsupported { .. } => {}
        }
        Ok(())
    }

    fn decode_availability<T, F>(
        value: Value,
        context: &str,
        decode_value: F,
    ) -> DecodeResult<AvailabilityV1<T>>
    where
        F: FnOnce(Value) -> DecodeResult<T>,
    {
        let mut object = ClosedObject::decode(value, format!("AvailabilityV1<{context}>"))?;
        let state = object.take_string("state")?;
        let result = match state.as_str() {
            "available" => AvailabilityV1::Available {
                sampled_at_unix_ms: object.take_u64("sampled_at_unix_ms")?,
                age_ms: object.take_u64("age_ms")?,
                value: decode_value(object.take("value")?)?,
            },
            "partial" => {
                let reason_codes = object.take_array("reason_codes", |value, index| {
                    let reason = value
                        .as_str()
                        .ok_or_else(|| format!("{context} reason {index} must be a string"))?
                        .to_string();
                    require_identifier(&reason, &format!("{context} reason {index}"))?;
                    Ok(reason)
                })?;
                if reason_codes.is_empty() {
                    return Err(format!("{context} partial reason_codes must not be empty"));
                }
                AvailabilityV1::Partial {
                    sampled_at_unix_ms: object.take_u64("sampled_at_unix_ms")?,
                    age_ms: object.take_u64("age_ms")?,
                    value: decode_value(object.take("value")?)?,
                    reason_codes,
                }
            }
            "unavailable" => AvailabilityV1::Unavailable {
                sampled_at_unix_ms: object.take_nullable_u64("sampled_at_unix_ms")?,
                reason_code: take_reason_code(&mut object)?,
            },
            "permission_denied" => AvailabilityV1::PermissionDenied {
                sampled_at_unix_ms: object.take_nullable_u64("sampled_at_unix_ms")?,
                reason_code: take_reason_code(&mut object)?,
            },
            "unsupported" => {
                object.take_null("sampled_at_unix_ms")?;
                AvailabilityV1::Unsupported {
                    reason_code: take_reason_code(&mut object)?,
                }
            }
            other => {
                return Err(format!(
                    "{context} has unsupported availability state {other}"
                ));
            }
        };
        object.finish()?;
        Ok(result)
    }

    fn take_reason_code(object: &mut ClosedObject) -> DecodeResult<String> {
        let reason = object.take_identifier("reason_code")?;
        Ok(reason)
    }

    fn decode_host(value: Value) -> DecodeResult<HostV1> {
        let mut object = ClosedObject::decode(value, "HostV1")?;
        let host = HostV1 {
            cpu_model: object.take_nullable_nonempty_string("cpu_model")?,
            os_version: object.take_nullable_nonempty_string("os_version")?,
            boot_time_unix_ms: object.take_nullable_u64("boot_time_unix_ms")?,
        };
        object.finish()?;
        Ok(host)
    }

    fn decode_disk_activity(value: Value) -> DecodeResult<DiskActivityV1> {
        let mut object = ClosedObject::decode(value, "DiskActivityV1")?;
        let disk = DiskActivityV1 {
            read_bytes_per_second: object.take_u64("read_bytes_per_second")?,
            write_bytes_per_second: object.take_u64("write_bytes_per_second")?,
        };
        object.finish()?;
        Ok(disk)
    }

    fn decode_cpu(value: Value) -> DecodeResult<CpuV1> {
        let mut object = ClosedObject::decode(value, "CpuV1")?;
        let system_utilization_basis_points = object.take_u32("system_utilization_basis_points")?;
        if system_utilization_basis_points > 10_000 {
            return Err("system CPU basis points must be 0..10000".to_string());
        }
        let frequency_mhz = object.take_nullable_u32("frequency_mhz")?;
        if frequency_mhz == Some(0) {
            return Err("CPU frequency must be positive or null, never 0".to_string());
        }
        object.finish()?;
        Ok(CpuV1 {
            system_utilization_basis_points,
            frequency_mhz,
        })
    }

    fn decode_memory(value: Value) -> DecodeResult<MemoryV1> {
        let mut object = ClosedObject::decode(value, "MemoryV1")?;
        let total_bytes = object.take_u64("total_bytes")?;
        let available_bytes = object.take_u64("available_bytes")?;
        let used_bytes = object.take_u64("used_bytes")?;
        if available_bytes > total_bytes || used_bytes != total_bytes - available_bytes {
            return Err("memory byte fields must be internally consistent".to_string());
        }
        let commit_used_bytes = object.take_nullable_u64("commit_used_bytes")?;
        let commit_limit_bytes = object.take_nullable_u64("commit_limit_bytes")?;
        match (commit_used_bytes, commit_limit_bytes) {
            (Some(used), Some(limit)) if used <= limit && limit > 0 => {}
            (None, None) => {}
            _ => {
                return Err("commit fields must both be null or used <= positive limit".to_string());
            }
        }
        object.finish()?;
        Ok(MemoryV1 {
            total_bytes,
            available_bytes,
            used_bytes,
            commit_used_bytes,
            commit_limit_bytes,
        })
    }

    fn decode_volumes(value: Value) -> DecodeResult<VolumesV1> {
        let mut object = ClosedObject::decode(value, "VolumesV1")?;
        let items = object.take_array("items", |value, index| {
            let mut item = ClosedObject::decode(value, format!("VolumeV1[{index}]"))?;
            let volume_id = item.take_nonempty_string("volume_id")?;
            let mount_points = item.take_array("mount_points", |value, mount_index| {
                value
                    .as_str()
                    .filter(|mount| !mount.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| format!("mount point {mount_index} must be a nonempty string"))
            })?;
            let total_bytes = item.take_u64("total_bytes")?;
            let available_bytes = item.take_u64("available_bytes")?;
            if available_bytes > total_bytes {
                return Err(format!(
                    "VolumeV1[{index}] available_bytes exceeds total_bytes"
                ));
            }
            item.finish()?;
            Ok(VolumeV1 {
                volume_id,
                mount_points,
                total_bytes,
                available_bytes,
            })
        })?;
        let complete = object.take_bool("complete")?;
        object.finish()?;
        Ok(VolumesV1 { items, complete })
    }

    fn decode_network(value: Value) -> DecodeResult<NetworkV1> {
        let mut object = ClosedObject::decode(value, "NetworkV1")?;
        let interval_ms = object.take_u32("interval_ms")?;
        if interval_ms == 0 {
            return Err("network interval_ms must be positive".to_string());
        }
        let interfaces = object.take_array("interfaces", |value, index| {
            let mut item = ClosedObject::decode(value, format!("NetworkInterfaceV1[{index}]"))?;
            let interface_luid = item.take_nonempty_string("interface_luid")?;
            interface_luid.parse::<u64>().map_err(|_| {
                format!("NetworkInterfaceV1[{index}] interface_luid must be decimal u64")
            })?;
            let name = item.take_nonempty_string("name")?;
            let rx_bytes_per_second = item.take_u64("rx_bytes_per_second")?;
            let tx_bytes_per_second = item.take_u64("tx_bytes_per_second")?;
            let kind = match item.take("kind")? {
                Value::Null => None,
                Value::String(kind) => Some(match kind.as_str() {
                    "ethernet" => NetworkKind::Ethernet,
                    "wireless" => NetworkKind::Wireless,
                    "other" => NetworkKind::Other,
                    other => return Err(format!("unsupported network kind {other}")),
                }),
                _ => return Err("network kind must be a string or null".to_string()),
            };
            item.finish()?;
            Ok(NetworkInterfaceV1 {
                interface_luid,
                name,
                rx_bytes_per_second,
                tx_bytes_per_second,
                kind,
            })
        })?;
        object.finish()?;
        Ok(NetworkV1 {
            interval_ms,
            interfaces,
        })
    }

    fn decode_power(value: Value) -> DecodeResult<PowerV1> {
        let mut object = ClosedObject::decode(value, "PowerV1")?;
        let battery_present = object.take_bool("battery_present")?;
        let ac_state = match object.take_string("ac_state")?.as_str() {
            "online" => AcState::Online,
            "offline" => AcState::Offline,
            "unknown" => AcState::Unknown,
            other => return Err(format!("unsupported ac_state {other}")),
        };
        let charge_basis_points = object.take_nullable_u32("charge_basis_points")?;
        if charge_basis_points.is_some_and(|charge| charge > 10_000) {
            return Err("charge_basis_points must be 0..10000 or null".to_string());
        }
        let remaining_seconds = object.take_nullable_u64("remaining_seconds")?;
        let full_charge_basis_points = object.take_nullable_u32("full_charge_basis_points")?;
        let cycle_count = object.take_nullable_u32("cycle_count")?;
        let rate_milliwatts = object.take_nullable_i32("rate_milliwatts")?;
        if !battery_present
            && (charge_basis_points.is_some()
                || remaining_seconds.is_some()
                || full_charge_basis_points.is_some()
                || cycle_count.is_some()
                || rate_milliwatts.is_some())
        {
            return Err("battery-absent power values must use null battery fields".to_string());
        }
        if cycle_count == Some(0) {
            return Err("an untracked cycle count is null, never 0".to_string());
        }
        object.finish()?;
        Ok(PowerV1 {
            battery_present,
            ac_state,
            charge_basis_points,
            remaining_seconds,
            full_charge_basis_points,
            cycle_count,
            rate_milliwatts,
        })
    }

    fn decode_gpu(value: Value) -> DecodeResult<GpuV1> {
        let mut object = ClosedObject::decode(value, "GpuV1")?;
        let adapters = object.take_array("adapters", |value, index| {
            let mut item = ClosedObject::decode(value, format!("GpuAdapterV1[{index}]"))?;
            let adapter_id = item.take_nonempty_string("adapter_id")?;
            let utilization_basis_points = item.take_u32("utilization_basis_points")?;
            if utilization_basis_points > 10_000 {
                return Err("GPU basis points must be 0..10000".to_string());
            }
            let name = item.take_nullable_nonempty_string("name")?;
            item.finish()?;
            Ok(GpuAdapterV1 {
                adapter_id,
                utilization_basis_points,
                name,
            })
        })?;
        object.finish()?;
        Ok(GpuV1 { adapters })
    }

    fn decode_thermal(value: Value) -> DecodeResult<ThermalV1> {
        let mut object = ClosedObject::decode(value, "ThermalV1")?;
        let zones = object.take_array("zones", |value, index| {
            let mut item = ClosedObject::decode(value, format!("ThermalZoneV1[{index}]"))?;
            let zone_id = item.take_nonempty_string("zone_id")?;
            let temperature_tenths_celsius = item
                .take("temperature_tenths_celsius")?
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .ok_or_else(|| {
                    format!("ThermalZoneV1[{index}] temperature must be an i32 integer")
                })?;
            item.finish()?;
            Ok(ThermalZoneV1 {
                zone_id,
                temperature_tenths_celsius,
            })
        })?;
        object.finish()?;
        Ok(ThermalV1 { zones })
    }

    fn decode_processes(value: Value) -> DecodeResult<ProcessesV1> {
        let mut object = ClosedObject::decode(value, "ProcessesV1")?;
        let items = object.take_array("items", |value, index| {
            let mut item = ClosedObject::decode(value, format!("ProcessV1[{index}]"))?;
            let process = ProcessV1 {
                pid: item.take_u32("pid")?,
                name: item.take_nonempty_string("name")?,
                cpu_basis_points_of_one_logical_core: item
                    .take_u32("cpu_basis_points_of_one_logical_core")?,
                sustained_cpu_since_unix_ms: item
                    .take_nullable_u64("sustained_cpu_since_unix_ms")?,
                private_bytes: item.take_u64("private_bytes")?,
                read_bytes_per_second: item.take_u64("read_bytes_per_second")?,
                write_bytes_per_second: item.take_u64("write_bytes_per_second")?,
            };
            item.finish()?;
            Ok(process)
        })?;
        let enumerated_count = object.take_u32("enumerated_count")?;
        let returned_count = object.take_u32("returned_count")?;
        let requested_limit = object.take_u32("requested_limit")?;
        let enumeration_ceiling = object.take_u32("enumeration_ceiling")?;
        let detail_budget_ms = object.take_u32("detail_budget_ms")?;
        let truncated_by_limit = object.take_bool("truncated_by_limit")?;
        let budget_exhausted = object.take_bool("budget_exhausted")?;
        if enumeration_ceiling != 4096 || detail_budget_ms != 150 {
            return Err("process V1 ceiling/budget constants drifted".to_string());
        }
        if returned_count as usize != items.len() || returned_count > requested_limit {
            return Err("process returned_count must match rows and requested_limit".to_string());
        }
        if enumerated_count > enumeration_ceiling {
            return Err("process enumerated_count must not exceed the V1 ceiling".to_string());
        }
        if truncated_by_limit != (enumerated_count > requested_limit) {
            return Err(
                "truncated_by_limit must exactly reflect enumerated rows beyond requested_limit"
                    .to_string(),
            );
        }
        object.finish()?;
        Ok(ProcessesV1 {
            items,
            enumerated_count,
            returned_count,
            requested_limit,
            enumeration_ceiling,
            detail_budget_ms,
            truncated_by_limit,
            budget_exhausted,
        })
    }

    fn decode_unsupported(value: Value, index: usize) -> DecodeResult<UnsupportedCapabilityV1> {
        let mut object = ClosedObject::decode(value, format!("UnsupportedCapabilityV1[{index}]"))?;
        let code = match object.take_string("code")?.as_str() {
            "gpu_utilization" => UnsupportedCode::GpuUtilization,
            "vram" => UnsupportedCode::Vram,
            "thermal" => UnsupportedCode::Thermal,
            "fan" => UnsupportedCode::Fan,
            "smart" => UnsupportedCode::Smart,
            "physical_disk_activity" => UnsupportedCode::PhysicalDiskActivity,
            "cpu_frequency" => UnsupportedCode::CpuFrequency,
            "battery_health" => UnsupportedCode::BatteryHealth,
            "battery_cycle_count" => UnsupportedCode::BatteryCycleCount,
            "battery_rate" => UnsupportedCode::BatteryRate,
            "gpu_name" => UnsupportedCode::GpuName,
            other => return Err(format!("unsupported static capability code {other}")),
        };
        if object.take_string("state")? != "unsupported"
            || object.take_string("reason_code")? != "not_supported_v1"
        {
            return Err("static capability must be unsupported/not_supported_v1".to_string());
        }
        object.finish()?;
        Ok(UnsupportedCapabilityV1 { code })
    }

    impl StatusEventV1 {
        fn decode(value: Value) -> DecodeResult<Self> {
            let mut object = ClosedObject::decode(value, "StatusEventV1")?;
            if object.take_u32("schema_version")? != 1 {
                return Err("status event schema_version must be 1".to_string());
            }
            let event = object.take_string("event")?;
            let common = EventCommon {
                operation_id: object.take_nonempty_string("operation_id")?,
                sequence: object.take_u64("sequence")?,
                emitted_at_unix_ms: object.take_u64("emitted_at_unix_ms")?,
            };
            let data = object.take("data")?;
            object.finish()?;
            match event.as_str() {
                "status_started" => {
                    let mut data = ClosedObject::decode(data, "StatusStartedV1.data")?;
                    let interval_ms = data.take_u32("interval_ms")?;
                    let process_limit = data.take_u32("process_limit")?;
                    if !(1_000..=60_000).contains(&interval_ms)
                        || interval_ms % 1_000 != 0
                        || !(1..=100).contains(&process_limit)
                    {
                        return Err("status_started interval/limit outside V1 bounds".to_string());
                    }
                    data.finish()?;
                    Ok(Self::Started {
                        common,
                        interval_ms,
                        process_limit,
                    })
                }
                "status_snapshot" => Ok(Self::Snapshot {
                    common,
                    data: Box::new(StatusSnapshotV1::decode(data)?),
                }),
                "tick_skipped" => {
                    let mut data = ClosedObject::decode(data, "TickSkippedV1.data")?;
                    if data.take_string("reason")? != "sample_in_flight" {
                        return Err("tick_skipped reason must be sample_in_flight".to_string());
                    }
                    let skipped_total = data.take_u64("skipped_total")?;
                    data.finish()?;
                    Ok(Self::TickSkipped {
                        common,
                        skipped_total,
                    })
                }
                "status_terminal" => {
                    let mut data = ClosedObject::decode(data, "StatusTerminalV1.data")?;
                    let reason = decode_terminal_reason(&data.take_string("reason")?)?;
                    let error_code = match data.take("error_code")? {
                        Value::Null => None,
                        Value::String(code) => {
                            require_identifier(&code, "terminal error_code")?;
                            Some(code)
                        }
                        _ => return Err("terminal error_code must be string or null".to_string()),
                    };
                    if (reason == TerminalReason::ProducerError) != error_code.is_some() {
                        return Err(
                            "only producer_error terminals carry a non-null error_code".to_string()
                        );
                    }
                    data.finish()?;
                    Ok(Self::Terminal {
                        common,
                        reason,
                        error_code,
                    })
                }
                other => Err(format!("unsupported status event {other}")),
            }
        }

        fn common(&self) -> &EventCommon {
            match self {
                Self::Started { common, .. }
                | Self::Snapshot { common, .. }
                | Self::TickSkipped { common, .. }
                | Self::Terminal { common, .. } => common,
            }
        }
    }

    fn decode_terminal_reason(value: &str) -> DecodeResult<TerminalReason> {
        match value {
            "completed" => Ok(TerminalReason::Completed),
            "canceled" => Ok(TerminalReason::Canceled),
            "broken_pipe" => Ok(TerminalReason::BrokenPipe),
            "producer_error" => Ok(TerminalReason::ProducerError),
            other => Err(format!("unsupported terminal reason {other}")),
        }
    }

    fn require_identifier(value: &str, context: &str) -> DecodeResult<()> {
        if !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        {
            Ok(())
        } else {
            Err(format!("{context} must be a closed ASCII identifier"))
        }
    }

    fn decode_stream(source: &str) -> DecodeResult<Vec<StatusEventV1>> {
        let events = source
            .lines()
            .enumerate()
            .map(|(line, source)| {
                serde_json::from_str::<Value>(source)
                    .map_err(|error| format!("NDJSON line {} is invalid: {error}", line + 1))
                    .and_then(StatusEventV1::decode)
            })
            .collect::<DecodeResult<Vec<_>>>()?;
        if events.is_empty() {
            return Err("status stream must not be empty".to_string());
        }
        let operation_id = events[0].common().operation_id.clone();
        for (sequence, event) in events.iter().enumerate() {
            if event.common().operation_id != operation_id
                || event.common().sequence != sequence as u64
            {
                return Err("status stream operation_id/sequence is not exact".to_string());
            }
        }
        if !matches!(events.first(), Some(StatusEventV1::Started { .. })) {
            return Err("status stream must start with status_started".to_string());
        }
        if !matches!(events.last(), Some(StatusEventV1::Terminal { .. })) {
            return Err("status stream must end with exactly one terminal".to_string());
        }
        if events
            .iter()
            .filter(|event| matches!(event, StatusEventV1::Terminal { .. }))
            .count()
            != 1
        {
            return Err("status stream must contain exactly one terminal".to_string());
        }
        Ok(events)
    }

    pub(super) fn decode_snapshot_envelope(value: &Value) -> DecodeResult<()> {
        SnapshotEnvelopeV1::decode(value.clone()).map(|_| ())
    }

    pub(super) fn verify_canonical_fixtures() {
        let cli_snapshot_source = include_str!("fixtures/cli/status-snapshot.json");
        let cli_snapshot = SnapshotEnvelopeV1::decode(
            serde_json::from_str(cli_snapshot_source).expect("CLI snapshot fixture JSON"),
        )
        .expect("CLI snapshot satisfies closed Status V1");
        assert_eq!(cli_snapshot.data.sample_window_ms, 1000);
        assert_eq!(cli_snapshot.data.logical_processor_count, 16);
        let AvailabilityV1::Available { value: network, .. } = &cli_snapshot.data.network else {
            panic!("network fixture must be available");
        };
        assert_eq!(network.interval_ms, 1000);
        assert_eq!(network.interfaces[0].interface_luid, "18446744073709551615");
        let AvailabilityV1::Partial {
            value: processes,
            reason_codes,
            ..
        } = &cli_snapshot.data.processes
        else {
            panic!("process fixture must be partial");
        };
        assert_eq!(processes.enumeration_ceiling, 4096);
        assert_eq!(processes.detail_budget_ms, 150);
        assert_eq!(processes.enumerated_count, 4096);
        assert_eq!(processes.returned_count, 1);
        assert_eq!(processes.requested_limit, 15);
        assert!(processes.truncated_by_limit);
        assert!(processes.budget_exhausted);
        assert_eq!(reason_codes, &["process_limit", "detail_budget_exhausted"]);
        assert_eq!(
            cli_snapshot
                .data
                .unsupported_capabilities
                .iter()
                .map(|capability| capability.code)
                .collect::<Vec<_>>(),
            [
                UnsupportedCode::Vram,
                UnsupportedCode::Thermal,
                UnsupportedCode::Fan,
                UnsupportedCode::Smart,
                UnsupportedCode::BatteryHealth,
                UnsupportedCode::BatteryCycleCount,
                UnsupportedCode::BatteryRate,
            ]
        );
        let AvailabilityV1::Available { value: gpu, .. } = &cli_snapshot.data.gpu else {
            panic!("GPU fixture must be available");
        };
        assert_eq!(gpu.adapters[0].utilization_basis_points, 1250);
        assert_eq!(gpu.adapters[0].name.as_deref(), Some("Fixture GPU"));
        let AvailabilityV1::Available { value: host, .. } = &cli_snapshot.data.host else {
            panic!("host fixture must be available");
        };
        assert_eq!(host.os_version.as_deref(), Some("10.0.26300.9974 (26H2)"));
        let AvailabilityV1::Available { value: disk, .. } = &cli_snapshot.data.disk_activity else {
            panic!("disk activity fixture must be available");
        };
        assert_eq!(disk.write_bytes_per_second, 8_388_608);
        let AvailabilityV1::Available { value: cpu, .. } = &cli_snapshot.data.cpu else {
            panic!("CPU fixture must be available");
        };
        assert_eq!(cpu.frequency_mhz, Some(4_520));
        assert_eq!(network.interfaces[0].kind, Some(NetworkKind::Ethernet));
        assert!(matches!(
            &cli_snapshot.data.thermal,
            AvailabilityV1::Unavailable { reason_code, .. } if reason_code == "counter_missing"
        ));

        let cli_stream_source = include_str!("fixtures/cli/status-live.ndjson");
        let cli_stream = decode_stream(cli_stream_source).expect("CLI NDJSON satisfies closed V1");
        assert_eq!(cli_stream.len(), 4);
        let StatusEventV1::Started {
            interval_ms,
            process_limit,
            ..
        } = &cli_stream[0]
        else {
            panic!("canonical stream must begin with status_started");
        };
        assert_eq!(
            *interval_ms,
            2 * 1_000,
            "CLI seconds convert exactly to wire ms"
        );
        assert_eq!(*process_limit, 15);
        let StatusEventV1::Snapshot { data, .. } = &cli_stream[1] else {
            panic!("canonical stream second event must be status_snapshot");
        };
        assert_eq!(data.unsupported_capabilities.len(), 11);
        assert!(matches!(
            cli_stream.last(),
            Some(StatusEventV1::Terminal {
                reason: TerminalReason::Completed,
                error_code: None,
                ..
            })
        ));

        verify_availability_fixture();
        verify_terminal_reason_fixture();
    }

    fn verify_availability_fixture() {
        let mut variants = ClosedObject::decode(
            serde_json::from_str(include_str!(
                "fixtures/cli/status-availability-variants.json"
            ))
            .expect("availability fixture JSON"),
            "availability variants",
        )
        .unwrap();
        fn decode_fixture_value(value: Value) -> DecodeResult<u32> {
            let mut object = ClosedObject::decode(value, "fixture value")?;
            let fixture = object.take_u32("fixture")?;
            object.finish()?;
            Ok(fixture)
        }
        assert!(matches!(
            decode_availability(
                variants.take("available").unwrap(),
                "fixture",
                decode_fixture_value
            )
            .unwrap(),
            AvailabilityV1::Available { .. }
        ));
        assert!(matches!(
            decode_availability(
                variants.take("partial").unwrap(),
                "fixture",
                decode_fixture_value
            )
            .unwrap(),
            AvailabilityV1::Partial { .. }
        ));
        assert!(matches!(
            decode_availability(
                variants.take("unavailable").unwrap(),
                "fixture",
                decode_fixture_value
            )
            .unwrap(),
            AvailabilityV1::Unavailable { .. }
        ));
        assert!(matches!(
            decode_availability(
                variants.take("permission_denied").unwrap(),
                "fixture",
                decode_fixture_value,
            )
            .unwrap(),
            AvailabilityV1::PermissionDenied { .. }
        ));
        assert!(matches!(
            decode_availability(
                variants.take("unsupported").unwrap(),
                "fixture",
                decode_fixture_value
            )
            .unwrap(),
            AvailabilityV1::Unsupported { .. }
        ));
        variants.finish().unwrap();
    }

    fn verify_terminal_reason_fixture() {
        let values: Vec<Value> =
            serde_json::from_str(include_str!("fixtures/cli/status-terminal-reasons.json"))
                .expect("terminal reason fixture JSON");
        let reasons = values
            .into_iter()
            .enumerate()
            .map(|(index, value)| {
                let mut object = ClosedObject::decode(value, format!("terminal reason {index}"))?;
                let reason = decode_terminal_reason(&object.take_string("reason")?)?;
                let error_code = match object.take("error_code")? {
                    Value::Null => None,
                    Value::String(code) => {
                        require_identifier(&code, "terminal reason error_code")?;
                        Some(code)
                    }
                    _ => {
                        return Err("terminal reason error_code must be string or null".to_string());
                    }
                };
                if (reason == TerminalReason::ProducerError) != error_code.is_some() {
                    return Err("terminal reason/error_code pairing drifted".to_string());
                }
                object.finish()?;
                Ok(reason)
            })
            .collect::<DecodeResult<Vec<_>>>()
            .unwrap();
        assert_eq!(
            reasons,
            [
                TerminalReason::Completed,
                TerminalReason::Canceled,
                TerminalReason::BrokenPipe,
                TerminalReason::ProducerError,
            ]
        );
    }

    pub(super) fn verify_closed_schema_rejections() {
        let source = include_str!("fixtures/cli/status-snapshot.json");
        let canonical: Value = serde_json::from_str(source).unwrap();

        let mut extra = canonical.clone();
        extra.as_object_mut().unwrap().insert(
            "localized_message".to_string(),
            Value::String("no".to_string()),
        );
        assert!(SnapshotEnvelopeV1::decode(extra).is_err());

        let mut missing = canonical.clone();
        missing["data"].as_object_mut().unwrap().remove("cpu");
        assert!(SnapshotEnvelopeV1::decode(missing).is_err());

        let mut floating = canonical.clone();
        floating["data"]["sample_window_ms"] = serde_json::json!(1.5);
        assert!(SnapshotEnvelopeV1::decode(floating).is_err());

        let mut widened_cpu = canonical.clone();
        widened_cpu["data"]["cpu"]["value"]["system_utilization_basis_points"] =
            serde_json::json!(10001);
        assert!(SnapshotEnvelopeV1::decode(widened_cpu).is_err());

        let mut constants = canonical.clone();
        constants["data"]["processes"]["value"]["enumeration_ceiling"] = serde_json::json!(4097);
        assert!(SnapshotEnvelopeV1::decode(constants).is_err());

        let mut inconsistent_outcome = canonical.clone();
        inconsistent_outcome["outcome"] = Value::String("success".to_string());
        assert!(SnapshotEnvelopeV1::decode(inconsistent_outcome).is_err());

        let mut available_truncation = canonical.clone();
        available_truncation["data"]["processes"]["state"] = Value::String("available".to_string());
        available_truncation["data"]["processes"]
            .as_object_mut()
            .unwrap()
            .remove("reason_codes");
        assert!(SnapshotEnvelopeV1::decode(available_truncation).is_err());

        let mut missing_truncation_reason = canonical.clone();
        missing_truncation_reason["data"]["processes"]["reason_codes"] =
            serde_json::json!(["detail_budget_exhausted"]);
        assert!(SnapshotEnvelopeV1::decode(missing_truncation_reason).is_err());

        let mut nested_extra = canonical.clone();
        nested_extra["data"]["network"]["value"]
            .as_object_mut()
            .unwrap()
            .insert(
                "localized_unit".to_string(),
                Value::String("字节".to_string()),
            );
        assert!(SnapshotEnvelopeV1::decode(nested_extra).is_err());

        let mut missing_thermal = canonical.clone();
        missing_thermal["data"]
            .as_object_mut()
            .unwrap()
            .remove("thermal");
        assert!(SnapshotEnvelopeV1::decode(missing_thermal).is_err());

        let mut widened_gpu = canonical.clone();
        widened_gpu["data"]["gpu"]["value"]["adapters"][0]["utilization_basis_points"] =
            serde_json::json!(10001);
        assert!(SnapshotEnvelopeV1::decode(widened_gpu).is_err());

        let mut gpu_extra = canonical.clone();
        gpu_extra["data"]["gpu"]["value"]["adapters"][0]
            .as_object_mut()
            .unwrap()
            .insert("vram_bytes".to_string(), serde_json::json!(0));
        assert!(SnapshotEnvelopeV1::decode(gpu_extra).is_err());

        let mut gpu_listed_with_value = canonical.clone();
        gpu_listed_with_value["data"]["unsupported_capabilities"]
            .as_array_mut()
            .unwrap()
            .insert(
                0,
                serde_json::json!({
                    "code": "gpu_utilization",
                    "state": "unsupported",
                    "reason_code": "not_supported_v1"
                }),
            );
        assert!(SnapshotEnvelopeV1::decode(gpu_listed_with_value).is_err());

        let mut thermal_unlisted_without_value = canonical.clone();
        thermal_unlisted_without_value["data"]["unsupported_capabilities"]
            .as_array_mut()
            .unwrap()
            .retain(|capability| capability["code"] != "thermal");
        assert!(SnapshotEnvelopeV1::decode(thermal_unlisted_without_value).is_err());

        let mut fake_zero_gpu = canonical.clone();
        fake_zero_gpu["data"]["gpu"] = serde_json::json!({
            "state": "unavailable",
            "sampled_at_unix_ms": null,
            "reason_code": "counter_missing",
            "value": { "adapters": [] }
        });
        assert!(SnapshotEnvelopeV1::decode(fake_zero_gpu).is_err());

        let mut luid = canonical.clone();
        luid["data"]["network"]["value"]["interfaces"][0]["interface_luid"] =
            Value::String("1.5".to_string());
        assert!(SnapshotEnvelopeV1::decode(luid).is_err());

        for group in ["host", "disk_activity"] {
            let mut missing_group = canonical.clone();
            missing_group["data"].as_object_mut().unwrap().remove(group);
            assert!(
                SnapshotEnvelopeV1::decode(missing_group).is_err(),
                "{group}"
            );
        }
        for (path, field) in [
            (&["cpu", "value"][..], "frequency_mhz"),
            (&["memory", "value"][..], "commit_used_bytes"),
            (&["power", "value"][..], "cycle_count"),
            (&["host", "value"][..], "cpu_model"),
        ] {
            let mut missing_field = canonical.clone();
            let mut target = &mut missing_field["data"];
            for segment in path {
                target = &mut target[*segment];
            }
            target.as_object_mut().unwrap().remove(field);
            assert!(
                SnapshotEnvelopeV1::decode(missing_field).is_err(),
                "{field}"
            );
        }

        let mut host_extra = canonical.clone();
        host_extra["data"]["host"]["value"]
            .as_object_mut()
            .unwrap()
            .insert(
                "product_name".to_string(),
                Value::String("Windows 11".into()),
            );
        assert!(SnapshotEnvelopeV1::decode(host_extra).is_err());

        let mut zero_frequency = canonical.clone();
        zero_frequency["data"]["cpu"]["value"]["frequency_mhz"] = serde_json::json!(0);
        assert!(SnapshotEnvelopeV1::decode(zero_frequency).is_err());

        let mut absent_battery_rate = canonical.clone();
        absent_battery_rate["data"]["power"]["value"]["rate_milliwatts"] = serde_json::json!(0);
        assert!(SnapshotEnvelopeV1::decode(absent_battery_rate).is_err());

        let mut commit_over_limit = canonical.clone();
        commit_over_limit["data"]["memory"]["value"]["commit_used_bytes"] =
            serde_json::json!(42_949_672_961_u64);
        assert!(SnapshotEnvelopeV1::decode(commit_over_limit).is_err());

        let mut unknown_kind = canonical.clone();
        unknown_kind["data"]["network"]["value"]["interfaces"][0]["kind"] =
            Value::String("virtual".to_string());
        assert!(SnapshotEnvelopeV1::decode(unknown_kind).is_err());

        let mut disk_listed_with_value = canonical.clone();
        disk_listed_with_value["data"]["unsupported_capabilities"]
            .as_array_mut()
            .unwrap()
            .insert(
                4,
                serde_json::json!({
                    "code": "physical_disk_activity",
                    "state": "unsupported",
                    "reason_code": "not_supported_v1"
                }),
            );
        assert!(SnapshotEnvelopeV1::decode(disk_listed_with_value).is_err());

        let mut unnamed_gpu_unlisted = canonical.clone();
        unnamed_gpu_unlisted["data"]["gpu"]["value"]["adapters"][0]["name"] = Value::Null;
        assert!(SnapshotEnvelopeV1::decode(unnamed_gpu_unlisted.clone()).is_err());
        unnamed_gpu_unlisted["data"]["unsupported_capabilities"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "code": "gpu_name",
                "state": "unsupported",
                "reason_code": "not_supported_v1"
            }));
        SnapshotEnvelopeV1::decode(unnamed_gpu_unlisted)
            .expect("an unnamed adapter is listed as gpu_name");

        let mut missing_disk = canonical;
        missing_disk["data"]["disk_activity"] = serde_json::json!({
            "state": "unavailable",
            "sampled_at_unix_ms": null,
            "reason_code": "counter_missing"
        });
        missing_disk["data"]["unsupported_capabilities"]
            .as_array_mut()
            .unwrap()
            .insert(
                4,
                serde_json::json!({
                    "code": "physical_disk_activity",
                    "state": "unsupported",
                    "reason_code": "not_supported_v1"
                }),
            );
        SnapshotEnvelopeV1::decode(missing_disk)
            .expect("missing disk activity is listed and does not change the outcome");

        let stream = include_str!("fixtures/cli/status-live.ndjson");
        let canonical_lines = stream.lines().map(str::to_string).collect::<Vec<_>>();
        for valid_interval_ms in [1_000, 60_000] {
            let mut lines = canonical_lines.clone();
            let mut started: Value = serde_json::from_str(&lines[0]).unwrap();
            started["data"]["interval_ms"] = serde_json::json!(valid_interval_ms);
            lines[0] = serde_json::to_string(&started).unwrap();
            decode_stream(&lines.join("\n")).expect("whole-second interval within CLI range");
        }
        for invalid_interval_ms in [2, 999, 1_500, 60_001] {
            let mut lines = canonical_lines.clone();
            let mut started: Value = serde_json::from_str(&lines[0]).unwrap();
            started["data"]["interval_ms"] = serde_json::json!(invalid_interval_ms);
            lines[0] = serde_json::to_string(&started).unwrap();
            assert!(
                decode_stream(&lines.join("\n")).is_err(),
                "wire interval {invalid_interval_ms} must not be accepted"
            );
        }

        let mut lines = canonical_lines.clone();
        let mut second: Value = serde_json::from_str(&lines[1]).unwrap();
        second["sequence"] = serde_json::json!(0);
        lines[1] = serde_json::to_string(&second).unwrap();
        assert!(decode_stream(&lines.join("\n")).is_err());

        let mut lines = canonical_lines.clone();
        let mut second: Value = serde_json::from_str(&lines[1]).unwrap();
        second["data"]["unsupported_capabilities"]
            .as_array_mut()
            .unwrap()
            .pop();
        lines[1] = serde_json::to_string(&second).unwrap();
        assert!(decode_stream(&lines.join("\n")).is_err());

        let mut lines = canonical_lines.clone();
        let mut second: Value = serde_json::from_str(&lines[1]).unwrap();
        let duplicate = second["data"]["unsupported_capabilities"][0].clone();
        second["data"]["unsupported_capabilities"]
            .as_array_mut()
            .unwrap()
            .push(duplicate);
        lines[1] = serde_json::to_string(&second).unwrap();
        assert!(decode_stream(&lines.join("\n")).is_err());

        let mut lines = canonical_lines;
        let mut second: Value = serde_json::from_str(&lines[1]).unwrap();
        second["data"]["unsupported_capabilities"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "code": "localized_extra",
                "state": "unsupported",
                "reason_code": "not_supported_v1"
            }));
        lines[1] = serde_json::to_string(&second).unwrap();
        assert!(decode_stream(&lines.join("\n")).is_err());
    }
}
#[test]
fn status_live_rejects_invalid_sustained_cpu_thresholds_before_sampling() {
    for (option, value) in [
        ("--high-cpu-percent", "0"),
        ("--high-cpu-percent", "6401"),
        ("--high-cpu-seconds", "0"),
        ("--high-cpu-seconds", "3601"),
    ] {
        let r = devsweep(&["status", "live", option, value, "--format", "ndjson"]);
        assert_eq!(r.status.code(), Some(2), "{option} {value}");
    }
}

#[test]
fn compare_saved_snapshots_reports_exact_changes_and_refuses_unknown_identity() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("root");
    fs::create_dir(&root).unwrap();
    let a = tmp.path().join("before.json");
    let b = tmp.path().join("after.json");
    let scan = |output: &Path| {
        let r = devsweep(&[
            "analyze",
            "scan",
            "--root",
            root.to_str().unwrap(),
            "--format",
            "json",
            "--output",
            output.to_str().unwrap(),
        ]);
        assert!(r.status.success(), "{}", stderr(&r));
    };
    fs::write(root.join("shared.bin"), b"x").unwrap();
    scan(&a);
    fs::write(root.join("shared.bin"), b"xxxxx").unwrap();
    scan(&b);
    let run = |options: &[&str]| {
        let mut args = vec![
            "analyze",
            "compare",
            "--before",
            a.to_str().unwrap(),
            "--after",
            b.to_str().unwrap(),
        ];
        args.extend_from_slice(options);
        devsweep(&args)
    };
    let result = run(&["--format", "json"]);
    assert!(result.status.success(), "{}", stderr(&result));
    let data: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(data["data"]["rows"][0]["path"], "shared.bin");
    assert_eq!(data["data"]["rows"][0]["delta_bytes"], "4");
    for (locale, word) in [("en", "Changed"), ("zh-CN", "大小变化")] {
        let r = run(&["--language", locale]);
        assert!(
            r.status.success() && stdout(&r).contains(word) && stdout(&r).contains("+4 B"),
            "{} {}",
            stdout(&r),
            stderr(&r)
        );
    }
    let original: serde_json::Value = serde_json::from_slice(&fs::read(&b).unwrap()).unwrap();
    for (field, value, reason) in [
        ("volume", "unknown", "analyze_unknown_volume"),
        ("volume", "another-volume", "analyze_different_volumes"),
        (
            "normalized",
            tmp.path().to_str().unwrap(),
            "analyze_different_roots",
        ),
    ] {
        let mut doc = original.clone();
        doc["data"]["root"][field] = serde_json::json!(value);
        fs::write(&b, serde_json::to_vec(&doc).unwrap()).unwrap();
        let r = run(&["--format", "json"]);
        assert_eq!(r.status.code(), Some(2));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&r.stdout).unwrap()["error"]["code"],
            reason
        );
    }
}
