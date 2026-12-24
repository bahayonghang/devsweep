use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::{Value, json};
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

fn review(root: &Path, options: &[&str], code: i32) -> Value {
    let mut command = vec![
        "clean",
        "review",
        "--observation",
        "scan.json",
        "--format",
        "json",
    ];
    command.extend_from_slice(options);
    let output = run(root, &command, code);
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["schema_version"], 1);
    assert_eq!(result["command"], "clean.review");
    result
}

fn mixed_report(root: &Path) -> Value {
    let owner = root.join("A/示例");
    let mut targets = Vec::new();
    for (i, project) in [
        "B/示例",
        "A/示例",
        "A/示例2",
        "A/示例",
        "A/示例/sub",
        "",
        "A/示例",
    ]
    .iter()
    .enumerate()
    {
        let scope = if project.is_empty() {
            json!({"type":"global"})
        } else {
            json!({"type":"project", "root":root.join(project)})
        };
        let intent = match i {
            3 => json!({"type":"run_built_in_action","provider_id":"test","action_id":"private"}),
            5 | 6 => json!({"type":"inspect_only","rule_id":"observed"}),
            _ => json!({"type":"trash_project_artifact","rule_id":"observed"}),
        };
        targets.push(json!({
            "id":format!("cache-{i}"), "scope":scope, "rule_id":"observed", "intent":intent,
            "ecosystem":"generic", "kind":"tool_cache", "risk":"medium",
            "path":owner.join(format!("cache-{i}")), "reversible":false, "selected_by_default":false,
            "estimated_bytes":match i {1|6=>0, 3=>17, _=>10}, "size_complete":i!=3 && i!=6,
            "sizing_warnings": if i==6 {json!([{"kind":"metadata_unavailable","detail":"missing metadata"}])} else {json!([])},
            "evidence":[{"type":"marker_file","path":owner.join("marker.toml")},
                        {"type":"official_command","command":"private command"}]
        }));
    }
    json!({
        "version":1, "plan":{"version":2,"targets":targets},
        "health":{"completeness":"partial","diagnostics":[],
            "totals":{"verified_bytes":40,"partial_lower_bound_bytes":17,"unknown_target_count":1}}
    })
}

#[test]
fn offline_review_filters_by_recorded_owner_before_paging_without_authority() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let owner = root.join(if cfg!(windows) {
        "a/extra/../示例"
    } else {
        "A/extra/../示例"
    });
    let owner = owner.to_str().unwrap();
    fs::write(root.join("scan.json"), mixed_report(root).to_string()).unwrap();
    let mut first_report = None;
    for (offset, id, bytes, confidence, action) in [
        (0, "cache-1", json!(0), "verified", "recycle"),
        (1, "cache-3", json!(17), "lower_bound", "command"),
        (2, "cache-6", Value::Null, "unknown", "inspect_only"),
    ] {
        let page = review(
            root,
            &[
                "--project",
                owner,
                "--offset",
                &offset.to_string(),
                "--limit",
                "1",
            ],
            5,
        );
        assert_eq!(page["outcome"], "partial");
        assert_eq!(page["warnings"], json!(["partial"]));
        let data = &page["data"];
        assert_eq!(data["report"]["completeness"], "partial");
        assert_eq!(data["report"]["coverage"], Value::Null);
        assert_eq!(data["report"]["count"], 7);
        assert_eq!(data["report"]["totals"]["verified_bytes"], 40);
        assert_eq!(
            data["matched"],
            json!({
                "count":3,"recycle":1,"command":1,"inspect_only":1,
                "totals":{"verified_bytes":0,"partial_lower_bound_bytes":17,"unknown_target_count":1}
            })
        );
        assert_eq!(
            first_report.get_or_insert_with(|| data["report"].clone()),
            &data["report"]
        );
        assert_eq!(data["offset"], offset);
        assert_eq!(data["limit"], 1);
        assert_eq!(data["returned"], 1);
        assert_eq!(data["rows"].as_array().unwrap().len(), 1);
        let row = &data["rows"][0];
        assert_eq!(row["id"], id);
        assert_eq!(row["action"], action);
        assert_eq!(row["scope"]["root"], json!(root.join("A/示例")));
        assert_eq!(row["path"], json!(root.join("A/示例").join(id)));
        assert_eq!(row["risk"], "medium");
        assert_eq!(row["rule_id"], "observed");
        assert_eq!(row["estimated_bytes"], bytes);
        assert_eq!(row["size_confidence"], confidence);
        assert_eq!(
            row["evidence"][0]["path"],
            json!(root.join("A/示例").join("marker.toml"))
        );
        if offset == 2 {
            assert_eq!(row["sizing_warnings"][0]["detail"], "missing metadata");
        }
        for forbidden in [
            "private",
            "intent",
            "digest",
            "selected_by_default",
            "action_id",
            "provider_id",
            "program",
            "argv",
            "cwd",
        ] {
            assert!(!data.to_string().contains(forbidden), "{forbidden}: {data}");
        }
    }
    for (project, count) in [(owner, 3), (root.to_str().unwrap(), 0)] {
        let page = review(
            root,
            &["--project", project, "--offset", &u64::MAX.to_string()],
            5,
        );
        assert_eq!(page["outcome"], "partial");
        assert_eq!(page["data"]["offset"], u64::MAX);
        assert_eq!(page["data"]["returned"], 0);
        assert_eq!(page["data"]["rows"], json!([]));
        assert_eq!(page["data"]["matched"]["count"], count);
    }
}

#[test]
fn human_review_explains_scope_evidence_and_warnings_without_command_text() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut report = mixed_report(root);
    report["plan"]["targets"][6]["sizing_warnings"] = json!([
        {"kind":"metadata_unavailable","detail":"missing metadata\u{1b}[31m"},
        {"kind":"entry_budget_exhausted","detail":"1000 entries"},
        {"kind":"max_depth_reached","detail":"depth 32"},
        {"kind":"directory_read_failed","detail":"folder A"},
        {"kind":"directory_entry_read_failed","detail":"item B"},
        {"kind":"reparse_safety_unverified","detail":"link C"},
        {"kind":"path_unresolved","detail":"path D"},
        {"kind":"canceled","detail":"scan stopped"}
    ]);
    fs::write(root.join("scan.json"), report.to_string()).unwrap();
    let page = review(root, &["--offset", "6"], 5);
    assert_eq!(
        page["data"]["rows"][0]["sizing_warnings"],
        report["plan"]["targets"][6]["sizing_warnings"]
    );
    let project = root.join("A/示例");
    for (language, labels) in [
        (
            "en",
            [
                "Whole report",
                "Matched",
                "Page: offset 2 | limit 1 | returned 1",
                "Coverage was not recorded",
                "partial evidence",
                "Unknown",
                "Marker",
                "Sizing warning (metadata unavailable): missing metadata\\u{1b}[31m",
                "entry limit reached): 1000 entries",
                "depth limit reached): depth 32",
                "cannot read directory): folder A",
                "cannot read directory entry): item B",
                "link or reparse point safety unverified): link C",
                "cannot resolve path safely): path D",
                "canceled): scan stopped",
            ],
        ),
        (
            "zh-CN",
            [
                "整份报告",
                "匹配结果",
                "本页：偏移 2 | 上限 1 | 返回 1",
                "旧报告未记录",
                "证据不完整",
                "未知",
                "标记文件",
                "测量警告（无法读取元数据）：missing metadata\\u{1b}[31m",
                "已达条目数量上限）：1000 entries",
                "已达目录深度上限）：depth 32",
                "无法读取目录）：folder A",
                "无法读取目录项）：item B",
                "无法确认链接或重解析点是否安全）：link C",
                "无法安全解析路径）：path D",
                "已取消）：scan stopped",
            ],
        ),
    ] {
        let result = run(
            root,
            &[
                "clean",
                "review",
                "--language",
                language,
                "--observation",
                "scan.json",
                "--project",
                project.to_str().unwrap(),
                "--offset",
                "2",
                "--limit",
                "1",
            ],
            5,
        );
        let text = String::from_utf8(result.stdout).unwrap();
        for expected in labels.into_iter().chain([
            "cache-6",
            "observed",
            "marker.toml",
            project.to_str().unwrap(),
            project.join("cache-6").to_str().unwrap(),
        ]) {
            assert!(text.contains(expected), "{expected}: {text}");
        }
        for forbidden in [
            "cache-1",
            "cache-3",
            "private command",
            "\u{1b}",
            "sha256:",
            "MetadataUnavailable",
            "EntryBudgetExhausted",
        ] {
            assert!(!text.contains(forbidden), "{forbidden}: {text}");
        }
    }
}

#[test]
fn review_keeps_cache_paths_without_echoing_discovery_commands() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut report = mixed_report(root);
    let store = root.join("pnpm-store");
    let legacy = root.join("old-store");
    report["plan"]["targets"][5]["evidence"] = json!([
        {"type":"known_cache_dir","source":"pnpm store path","path":store},
        {"type":"known_cache_dir","source":"legacy-probe --print-cache","path":legacy}
    ]);
    fs::write(root.join("scan.json"), report.to_string()).unwrap();

    let page = review(root, &["--offset", "5", "--limit", "1"], 5);
    let row = &page["data"]["rows"][0];
    assert_eq!(row["id"], "cache-5");
    assert_eq!(
        row["evidence"],
        json!([
            {"type":"known_cache_dir","path":store},
            {"type":"known_cache_dir","path":legacy}
        ])
    );
    for (language, label) in [("en", "Known cache"), ("zh-CN", "已知缓存")] {
        let result = run(
            root,
            &[
                "clean",
                "review",
                "--observation",
                "scan.json",
                "--language",
                language,
            ],
            5,
        );
        let text = String::from_utf8(result.stdout).unwrap();
        for expected in [label, store.to_str().unwrap(), legacy.to_str().unwrap()] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
        for command in ["pnpm store path", "legacy-probe"] {
            assert!(!text.contains(command), "{command}: {text}");
        }
    }
}

#[test]
fn review_reads_a_moved_projects_scan_but_cannot_be_reused_as_authority() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    project(&root.join("项目"));
    let raw = scan(root, "项目", &["--format", "json"], 0);
    let envelope: Value = serde_json::from_str(&raw).unwrap();
    let target = &envelope["data"]["plan"]["targets"][0];
    let id = target["id"].as_str().unwrap();
    fs::rename(root.join("项目"), root.join("moved")).unwrap();
    fs::write(root.join("scan.json"), &raw).unwrap();
    let args = [
        "clean",
        "review",
        "--observation",
        "scan.json",
        "--project",
        target["scope"]["root"].as_str().unwrap(),
        "--format",
        "json",
        "--output",
        "page.json",
    ];
    assert!(run(root, &args, 0).stdout.is_empty());
    let page = fs::read(root.join("page.json")).unwrap();
    let decoded: Value = serde_json::from_slice(&page).unwrap();
    assert_eq!(decoded["outcome"], "succeeded");
    assert_eq!(
        decoded["data"]["report"]["coverage"],
        envelope["data"]["health"]["coverage"]
    );
    assert_eq!(decoded["data"]["rows"][0]["id"], id);
    assert_eq!(decoded["data"]["rows"][0]["path"], target["path"]);
    let retry = run(root, &args, 6);
    assert!(String::from_utf8_lossy(&retry.stderr).contains("output_exists"));
    assert_eq!(fs::read(root.join("page.json")).unwrap(), page);
    for action in ["plan", "review"] {
        let mut args = vec!["clean", action, "--observation", "page.json"];
        if action == "plan" {
            args.extend(["--select", id, "--output", "plan.json"]);
        }
        let error = run(root, &args, 6);
        assert!(String::from_utf8_lossy(&error.stderr).contains("invalid_observation"));
    }
    assert!(!root.join("plan.json").exists());
    assert!(!root.join("项目").exists());
    assert_eq!(
        fs::read(root.join("moved/.next/cache/keep")).unwrap(),
        b"cache"
    );
    assert_eq!(fs::read_to_string(root.join("scan.json")).unwrap(), raw);
}

#[test]
fn review_rejects_bad_inputs_including_wrong_envelopes_and_versions() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let document = json!({"command":"clean.scan","schema_version":1,"data":mixed_report(root),"warnings":["partial"],"error":null,"outcome":"partial"});
    let input = root.join("scan.json");
    for (pointer, value, code) in [
        ("/command", json!("clean.review"), "invalid_observation"),
        ("/command", json!("analyze.scan"), "invalid_observation"),
        ("/schema_version", json!(2), "invalid_observation"),
        ("/data/version", json!(2), "invalid_observation"),
        ("/data/plan/version", json!(1), "invalid_plan"),
        ("/data/plan/version", json!(3), "invalid_plan"),
        (
            "/data/plan/targets/6/id",
            json!("cache-1"),
            "ambiguous_target",
        ),
        (
            "/data/plan/targets/6/risk",
            json!("unrecognized"),
            "invalid_observation",
        ),
        ("/data", Value::Null, "invalid_observation"),
    ] {
        let mut bad = document.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        fs::write(&input, bad.to_string()).unwrap();
        assert_eq!(review(root, &["--limit", "1"], 6)["error"]["code"], code);
    }
    for bad in [
        "{".to_owned(),
        document["data"]["plan"].to_string(),
        json!({"version":2,"plan":document["data"]["plan"],"health":document["data"]["health"]})
            .to_string(),
    ] {
        fs::write(&input, bad).unwrap();
        assert_eq!(review(root, &[], 6)["error"]["code"], "invalid_observation");
    }
    fs::write(&input, mixed_report(root).to_string()).unwrap();
    assert_eq!(
        review(root, &["--language", "zh-CN"], 2)["error"]["code"],
        "invalid_cli"
    );
    let saved = fs::read(&input).unwrap();
    let escape = if cfg!(windows) {
        r"C:\..\escape"
    } else {
        "/../escape"
    };
    for invalid in [
        &["--project", "relative"][..],
        &["--project", escape],
        &["--limit", "0"],
        &["--limit", "-1"],
        &["--limit", "1001"],
        &["--offset", "-1"],
        &["--format", "ndjson"],
        &["--output", "scan.json"],
        &["--output", "-"],
        &["--confirm"],
        &["--select", "cache-1"],
    ] {
        let mut args = vec!["clean", "review", "--observation", "scan.json"];
        args.extend_from_slice(invalid);
        run(root, &args, 2);
    }
    run(root, &["clean", "review"], 2);
    assert_eq!(fs::read(&input).unwrap(), saved);
}

#[test]
fn invalid_output_cannot_create_the_input_or_obscure_read_failures() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let args = [
        "clean",
        "review",
        "--observation",
        "scan.json",
        "--format",
        "json",
        "--output",
        "scan.json",
    ];
    let error = run(root, &args, 2);
    let result: Value = serde_json::from_slice(&error.stdout).unwrap();
    assert_eq!(result["error"]["code"], "invalid_cli");
    assert!(!root.join("scan.json").exists());
    assert_eq!(
        review(root, &[], 6)["error"]["code"],
        "observation_read_failed"
    );
    let doc = mixed_report(root).to_string();
    fs::write(root.join("scan.json"), &doc).unwrap();
    run(root, &args, 2);
    let failure = run(
        root,
        &[
            "clean",
            "review",
            "--observation",
            "scan.json",
            "--output",
            "absent/page.json",
        ],
        6,
    );
    assert!(String::from_utf8_lossy(&failure.stderr).contains("output_open_failed"));
    assert_eq!(fs::read_to_string(root.join("scan.json")).unwrap(), doc);
}

#[cfg(windows)]
#[test]
fn project_filter_cannot_climb_out_of_a_windows_share() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    fs::write(root.join("scan.json"), mixed_report(root).to_string()).unwrap();
    for path in [
        r"\\server\share\..\other",
        r"\\?\UNC\server\share\dir\..\..\other",
    ] {
        run(
            root,
            &[
                "clean",
                "review",
                "--observation",
                "scan.json",
                "--project",
                path,
            ],
            2,
        );
    }
}

#[cfg(windows)]
#[test]
fn review_does_not_bypass_a_locked_observation() {
    use std::os::windows::fs::OpenOptionsExt;

    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let input = root.join("scan.json");
    fs::write(&input, mixed_report(root).to_string()).unwrap();
    let _guard = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(input)
        .unwrap();
    assert_eq!(
        review(root, &[], 6)["error"]["code"],
        "observation_read_failed"
    );
}

#[test]
fn review_help_and_shell_completion_advertise_offline_paging() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    for (language, expected) in [("en", "offline"), ("zh-CN", "离线")] {
        let result = run(
            root,
            &["--language", language, "clean", "review", "--help"],
            0,
        );
        let help = String::from_utf8(result.stdout).unwrap();
        for part in [
            expected,
            "--observation",
            "--project",
            "--offset",
            "--limit",
            "--format",
            "--output",
            "1..1000",
            "devsweep clean review --observation scan.json",
        ] {
            assert!(help.contains(part), "{part}: {help}");
        }
    }
    for shell in ["powershell", "bash", "zsh", "fish"] {
        let script = String::from_utf8(run(root, &["completion", shell], 0).stdout).unwrap();
        assert!(
            script.contains("project")
                && script.contains("offset")
                && script
                    .split(|ch: char| !ch.is_alphabetic())
                    .any(|word| word == "review"),
            "{shell}"
        );
    }
}

#[test]
fn ten_thousand_observations_keep_the_same_totals_on_the_last_page() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut doc = mixed_report(root);
    let target = &doc["plan"]["targets"][0];
    let rows = (0..10_000)
        .map(|index| {
            let mut row = target.clone();
            row["id"] = json!(format!("cache-{index}"));
            row["path"] = json!(root.join(format!("artifact-{index}")));
            row
        })
        .collect();
    doc["plan"]["targets"] = Value::Array(rows);
    doc["health"] = json!({"completeness":"complete","diagnostics":[],"totals":{"verified_bytes":100000,"partial_lower_bound_bytes":0,"unknown_target_count":0}});
    fs::write(root.join("scan.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    let first = review(root, &[], 0);
    assert_eq!(first["data"]["limit"], 100);
    assert_eq!(first["data"]["offset"], 0);
    assert_eq!(first["data"]["returned"], 100);
    assert_eq!(first["data"]["rows"][99]["id"], "cache-99");
    let last = review(root, &["--offset", "9997", "--limit", "1000"], 0);
    assert_eq!(last["data"]["rows"][2]["id"], "cache-9999");
    assert_eq!(last["data"]["returned"], 3);
    for key in ["report", "matched"] {
        assert_eq!(first["data"][key], last["data"][key]);
        assert_eq!(last["data"][key]["count"], 10_000);
        assert_eq!(last["data"][key]["totals"]["verified_bytes"], 100_000);
    }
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
fn summary_keeps_requested_roots_distinct_from_effective_coverage() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    project(&root.join("项目"));
    let text = scan(
        root,
        "项目",
        &["--root", "项目", "--root", "not-there", "--language", "en"],
        5,
    );
    let (summary, _) = text.split_once("Target ID / rule").unwrap();
    assert!(summary.contains("Requested roots: 3"), "{summary}");
    assert!(
        summary.contains("Checked: 1 | Other outcomes: 1"),
        "{summary}"
    );
    assert!(
        summary.contains("not-there") && summary.contains("Check failed"),
        "{summary}"
    );
    assert!(
        summary.contains("Targets: 1") && summary.contains("clean plan"),
        "{summary}"
    );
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
