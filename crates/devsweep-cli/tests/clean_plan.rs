use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use devsweep_core::model::{
    CleanupIntent, Ecosystem, Evidence, RiskLevel, ScanHealth, ScanReport, Scope, TargetId,
    TargetKind, UntrustedPlan, UntrustedTarget,
};
use serde_json::{Value, json};
use tempfile::TempDir;

fn devsweep(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_devsweep"));
    for key in ["LOCALAPPDATA", "APPDATA", "XDG_CONFIG_HOME", "HOME"] {
        command.env(key, root);
    }
    command.current_dir(root);
    command
}

fn report(root: &Path, count: usize) -> ScanReport {
    let mut plan = UntrustedPlan::empty();
    for i in 0..count {
        let project = root.join(format!("project-{i}"));
        let rule = "node.next_cache";
        plan.targets.push(UntrustedTarget {
            id: TargetId::new(format!("cache-{i}")),
            rule_id: rule.into(),
            path: Some(project.join(".next/cache")),
            scope: Scope::Project { root: project },
            ecosystem: Ecosystem::Node,
            kind: TargetKind::BuildArtifacts,
            estimated_bytes: i as u64,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::Low,
            reversible: true,
            selected_by_default: false,
            evidence: vec![Evidence::RuleMatched {
                rule_id: rule.into(),
            }],
            intent: CleanupIntent::TrashProjectArtifact {
                rule_id: rule.into(),
            },
        });
    }
    ScanReport::new(plan, ScanHealth::complete())
}

fn scan(root: &Path) -> Value {
    json!({
        "schema_version": 1, "command": "clean.scan", "outcome": "succeeded",
        "data": report(root, 3), "warnings": [], "error": null
    })
}

fn plan(root: &Path, observation: &[u8], ids: &[&str]) -> Output {
    fs::write(root.join("scan.json"), observation).unwrap();
    let mut command = devsweep(root);
    command.args([
        "clean",
        "plan",
        "--observation",
        "scan.json",
        "--output",
        "plan.json",
    ]);
    for id in ids {
        command.args(["--select", id]);
    }
    command.output().unwrap()
}

fn refused(root: &Path, observation: &[u8], ids: &[&str], code: &str) {
    let output = plan(root, observation, ids);
    assert_eq!(output.status.code(), Some(6), "{ids:?}: {output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).starts_with(code),
        "{output:?}"
    );
    assert!(!root.join("plan.json").exists());
}

#[test]
fn clean_plan_requires_a_scan_document_and_all_supported_versions() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let envelope = scan(root);
    let report = &envelope["data"];
    let ids = [report["plan"]["targets"][0]["id"].as_str().unwrap()];
    for (pointer, replacement) in [
        ("/command", json!("clean.review")),
        ("/command", json!("analyze.scan")),
        ("/schema_version", json!(2)),
        ("/data/version", json!(2)),
        ("/data", Value::Null),
        ("/data", report["plan"].clone()),
    ] {
        let mut bad = envelope.clone();
        *bad.pointer_mut(pointer).unwrap() = replacement;
        refused(
            root,
            &serde_json::to_vec(&bad).unwrap(),
            &ids,
            "invalid_observation",
        );
    }
    for version in [1, 3] {
        let mut bad = envelope.clone();
        bad["data"]["plan"]["version"] = json!(version);
        refused(
            root,
            &serde_json::to_vec(&bad).unwrap(),
            &ids,
            "invalid_plan",
        );
    }
    let mut missing = envelope.clone();
    missing.as_object_mut().unwrap().remove("command");
    let mut future = report.clone();
    future["version"] = json!(2);
    let mut mixed = report.clone();
    mixed["schema_version"] = json!(1);
    mixed["command"] = json!("clean.scan");
    mixed["data"] = Value::Null;
    for bad in [missing, future, mixed, report["plan"].clone()] {
        refused(
            root,
            &serde_json::to_vec(&bad).unwrap(),
            &ids,
            "invalid_observation",
        );
    }
    refused(root, b"{", &ids, "invalid_observation");
}

fn plan_and_review(root: &Path, input: &Value) -> (Output, Output) {
    let planned = plan(root, &serde_json::to_vec(input).unwrap(), &["cache-0"]);
    let reviewed = devsweep(root)
        .args(["clean", "review", "--observation", "scan.json"])
        .output()
        .unwrap();
    (planned, reviewed)
}

fn reject_observation(root: &Path, input: &Value) {
    let (planned, reviewed) = plan_and_review(root, input);
    assert_eq!(
        (planned.status.code(), reviewed.status.code()),
        (Some(6), Some(6)),
        "{input}"
    );
    for output in [planned, reviewed] {
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("invalid_observation"));
    }
    assert!(!root.join("plan.json").exists());
}

fn require_partial_health(root: &Path, report: Value) {
    let mut envelope = json!({
        "schema_version": 1, "command": "clean.scan", "outcome": "partial",
        "data": report, "warnings": ["partial"], "error": null
    });
    for input in [&envelope["data"], &envelope] {
        let (planned, reviewed) = plan_and_review(root, input);
        assert_eq!(planned.status.code(), Some(0), "{planned:?}");
        assert_eq!(reviewed.status.code(), Some(5), "{reviewed:?}");
        fs::remove_file(root.join("plan.json")).unwrap();
    }

    envelope["data"]["health"]["completeness"] = json!("complete");
    envelope["outcome"] = json!("succeeded");
    envelope["warnings"] = json!([]);
    reject_observation(root, &envelope["data"]);
    reject_observation(root, &envelope);
}

fn review_error(root: &Path, code: &str, english: &str, chinese: &str) {
    let review = |args: &[&str]| {
        let output = devsweep(root)
            .args(["clean", "review", "--observation", "scan.json"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(6), "{output:?}");
        output
    };
    for (language, expected) in [("zh-CN", chinese), ("en", english)] {
        let output = review(&["--language", language]);
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.starts_with(&format!("{code}: ")), "{text}");
        assert!(text.contains(expected), "{text}");
        assert_eq!(text.lines().count(), 1, "{text:?}");
        assert!(!text.contains(['\x1b', '\u{202e}']), "{text:?}");
    }

    let output = review(&["--format", "json"]);
    assert!(output.stderr.is_empty());
    let envelope: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(envelope["command"], "clean.review");
    assert_eq!(envelope["outcome"], "failed");
    assert_eq!(envelope["error"], json!({"code": code, "message": null}));
}

#[test]
fn clean_review_localizes_report_read_structure_and_version_errors() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let path = root.join("scan.json");
    review_error(
        root,
        "observation_read_failed",
        "failed to read scan.json",
        "无法读取扫描报告 scan.json",
    );

    for (input, english, chinese) in [
        (
            "[]",
            "expected a scan report or a clean.scan V1 object",
            "需要扫描报告或 clean.scan V1 对象",
        ),
        (
            "{",
            "expected a scan report or a clean.scan V1 object",
            "需要扫描报告或 clean.scan V1 对象",
        ),
        (
            "{\n\"command\":}",
            "invalid JSON at line 2",
            "第 2 行第 11 列的 JSON 语法有误",
        ),
        (
            "{\"command\":false}",
            "invalid scan report structure at line 1",
            "第 1 行第 16 列的扫描报告结构有误",
        ),
    ] {
        fs::write(&path, input).unwrap();
        review_error(root, "invalid_observation", english, chinese);
    }

    for (pointer, english, chinese) in [
        (
            "/schema_version",
            "expected a matching clean.scan V1 envelope",
            "需要与报告状态一致的 clean.scan V1 信封",
        ),
        (
            "/data/version",
            "unsupported scan report version 99",
            "不支持扫描报告版本 99",
        ),
    ] {
        let mut envelope = scan(root);
        *envelope.pointer_mut(pointer).unwrap() = json!(99);
        fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
        review_error(root, "invalid_observation", english, chinese);
    }

    let mut envelope = scan(root);
    envelope["data"]["plan"]["version"] = json!(99);
    fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
    review_error(
        root,
        "invalid_plan",
        "unsupported cleanup plan version 99; re-run `devsweep clean scan` and `devsweep clean plan`",
        "不支持清理计划版本 99。请重新运行 `devsweep clean scan` 和 `devsweep clean plan`",
    );
}

#[test]
fn clean_review_localizes_report_consistency_errors() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut data = json!(report(root, 2));
    let save = |value: &Value| {
        fs::write(root.join("scan.json"), serde_json::to_vec(value).unwrap()).unwrap();
    };
    data["plan"]["targets"][1]["id"] = json!(" \t");
    save(&data);
    review_error(
        root,
        "invalid_observation",
        "cleanup target id must not be empty",
        "清理目标 ID 不能为空",
    );

    for target in data["plan"]["targets"].as_array_mut().unwrap() {
        target["id"] = json!("cache\n\x1b\u{202e}{id}");
    }
    save(&data);
    review_error(
        root,
        "ambiguous_target",
        r"multiple observations for cleanup target: cache\u{a}\u{1b}\u{202e}{id}",
        r"清理目标 ID 重复：cache\u{a}\u{1b}\u{202e}{id}",
    );

    let mut plan = report(root, 2).plan;
    plan.targets[1].size_complete = false;
    let mut incomplete = json!(ScanReport::new(plan, ScanHealth::complete()));
    incomplete["health"]["completeness"] = json!("complete");
    save(&incomplete);
    review_error(
        root,
        "invalid_observation",
        "complete scan contains incomplete measurements or diagnostics",
        "扫描标记为完整，但存在未完成的测量或诊断记录",
    );

    incomplete["health"]["totals"]["verified_bytes"] = json!(42);
    save(&incomplete);
    review_error(
        root,
        "invalid_observation",
        "scan totals do not match target measurements",
        "扫描容量汇总与目标测量结果不一致",
    );
}

#[test]
fn plan_and_review_preserve_nonblank_ids_and_reject_blank_unselected_ids() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut envelope = scan(root);
    let id = " cache-0 ";
    envelope["data"]["plan"]["targets"][2]["id"] = json!(id);
    let planned = plan(root, &serde_json::to_vec(&envelope).unwrap(), &[id]);
    assert_eq!(planned.status.code(), Some(0), "{planned:?}");
    let path = root.join("plan.json");
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["targets"][0]["id"], id);
    fs::remove_file(path).unwrap();

    let reviewed = devsweep(root)
        .args(["clean", "review", "--observation", "scan.json"])
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert_eq!(reviewed.status.code(), Some(0), "{reviewed:?}");
    let page: Value = serde_json::from_slice(&reviewed.stdout).unwrap();
    assert_eq!(page["data"]["rows"][2]["id"], id);

    for blank in ["", "   ", "\t\u{3000}\n"] {
        envelope["data"]["plan"]["targets"][2]["id"] = json!(blank);
        reject_observation(root, &envelope["data"]);
        reject_observation(root, &envelope);
    }
}

#[test]
fn plan_and_review_reject_complete_health_with_an_incomplete_unselected_target() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    for bytes in [0, 17] {
        let mut plan = report(root, 2).plan;
        plan.targets[1].estimated_bytes = bytes;
        plan.targets[1].size_complete = false;
        require_partial_health(root, json!(ScanReport::new(plan, ScanHealth::complete())));
    }
}

#[test]
fn plan_and_review_reject_complete_health_with_scan_diagnostics() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut data = json!(report(root, 1));
    data["health"]["completeness"] = json!("partial");
    data["health"]["diagnostics"] = json!([{
        "stage":"discovery", "path":root.join("missing"), "outcome":"failed",
        "detail":"unavailable project root"
    }]);
    require_partial_health(root, data);
}

#[test]
fn plan_and_review_require_health_totals_to_match_all_measurements() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut envelope = scan(root);
    let mut plan = report(root, 3).plan;
    plan.targets[2].estimated_bytes = u64::MAX;
    envelope["data"] = json!(ScanReport::new(plan, ScanHealth::complete()));
    envelope["data"]["health"]["coverage"] = json!([{
        "scope":"provider", "id":"optional", "path":null, "status":"unsupported",
        "target_count":0, "detail":"unsupported platform"
    }]);
    let (planned, reviewed) = plan_and_review(root, &envelope);
    assert_eq!(planned.status.code(), Some(0), "{planned:?}");
    assert_eq!(reviewed.status.code(), Some(0), "{reviewed:?}");
    fs::remove_file(root.join("plan.json")).unwrap();

    for field in [
        "verified_bytes",
        "partial_lower_bound_bytes",
        "unknown_target_count",
    ] {
        let mut bad = envelope.clone();
        bad["data"]["health"]["totals"][field] = json!(1);
        reject_observation(root, &bad["data"]);
        reject_observation(root, &bad);
    }
}

#[test]
fn plan_and_review_require_a_valid_scan_envelope_even_with_valid_data() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let envelope = scan(root);
    let report = &envelope["data"];
    let reject = |input: &Value| reject_observation(root, input);

    reject(&json!([null, 1, "clean.scan", report]));
    reject(&json!([1, "clean.scan", "succeeded", report, [], null]));
    reject(&json!([1, report["plan"], report["health"]]));
    for (key, value) in [
        ("outcome", json!(["succeeded"])),
        ("outcome", json!("failed")),
        ("outcome", json!("partial")),
        ("warnings", json!([1])),
        ("error", json!({"code":"scan_failed"})),
        ("data", json!([1, report["plan"], report["health"]])),
    ] {
        let mut bad = envelope.clone();
        bad[key] = value;
        reject(&bad);
    }
    for key in ["outcome", "warnings", "error"] {
        let mut bad = envelope.clone();
        bad.as_object_mut().unwrap().remove(key);
        reject(&bad);
    }

    let mut partial = envelope;
    partial["outcome"] = json!("partial");
    partial["warnings"] = json!(["partial"]);
    partial["data"]["health"]["completeness"] = json!("partial");
    let (planned, reviewed) = plan_and_review(root, &partial);
    assert_eq!(planned.status.code(), Some(0), "{planned:?}");
    assert_eq!(reviewed.status.code(), Some(5), "{reviewed:?}");
}

#[test]
fn clean_plan_distinguishes_ambiguous_observations_from_duplicate_arguments() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut envelope = scan(root);
    let targets = envelope["data"]["plan"]["targets"].as_array_mut().unwrap();
    let first = targets[0]["id"].as_str().unwrap().to_owned();
    let second = targets[1]["id"].as_str().unwrap().to_owned();
    let third = targets[2]["id"].as_str().unwrap().to_owned();
    targets[2]["intent"] = json!({"type": "inspect_only", "rule_id": "node.next_cache"});
    let bytes = serde_json::to_vec(&envelope).unwrap();
    refused(
        root,
        &bytes,
        &[&first, &first],
        "invalid_plan: duplicate cleanup target id:",
    );
    refused(
        root,
        &bytes,
        &[&first, &first, "missing", &third],
        "unknown_target:",
    );
    refused(
        root,
        &bytes,
        &[&first, &first, &third, "missing"],
        "inspect_only_target:",
    );
    envelope["data"]["plan"]["targets"][2]["id"] = json!(first);
    let conflict = serde_json::to_vec(&envelope).unwrap();
    for id in [&first, &second] {
        refused(root, &conflict, &[id], "ambiguous_target:");
    }
}

#[test]
fn clean_plan_preserves_explicit_order_and_validates_only_selected_targets() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let mut envelope = scan(root);
    let targets = envelope["data"]["plan"]["targets"]
        .as_array()
        .unwrap()
        .clone();
    envelope["outcome"] = json!("partial");
    envelope["data"]["health"]["completeness"] = json!("partial");
    assert!(envelope["data"]["health"].get("coverage").is_none());
    for (source, order) in [
        (&envelope, &[2usize, 1, 0][..]),
        (&envelope["data"], &[2, 0][..]),
        (&envelope["data"], &[1][..]),
    ] {
        let ids: Vec<_> = order
            .iter()
            .map(|&i| targets[i]["id"].as_str().unwrap())
            .collect();
        let output = plan(root, &serde_json::to_vec(source).unwrap(), &ids);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let path = root.join("plan.json");
        let saved = fs::read(&path).unwrap();
        let expected: Vec<_> = order
            .iter()
            .map(|&i| {
                let mut target = targets[i].clone();
                target["selected_by_default"] = json!(true);
                target
            })
            .collect();
        assert_eq!(
            serde_json::from_slice::<Value>(&saved).unwrap(),
            json!({"version": 2, "targets": expected})
        );
        let retry = plan(root, &serde_json::to_vec(source).unwrap(), &ids);
        assert_eq!(retry.status.code(), Some(6));
        assert!(String::from_utf8_lossy(&retry.stderr).starts_with("output_exists:"));
        assert_eq!(fs::read(&path).unwrap(), saved);
        fs::remove_file(path).unwrap();
    }

    let first = targets[0]["id"].as_str().unwrap();
    let second = targets[1]["id"].as_str().unwrap();
    for (pointer, replacement) in [
        ("/path", json!("relative")),
        ("/intent/rule_id", json!("other")),
        ("/reversible", json!(false)),
    ] {
        let mut bad = envelope.clone();
        *bad["data"]["plan"]["targets"][0]
            .pointer_mut(pointer)
            .unwrap() = replacement;
        refused(
            root,
            &serde_json::to_vec(&bad).unwrap(),
            &[first],
            "invalid_plan:",
        );
    }
    let mut alias = targets[0].clone();
    alias["id"] = json!(second);
    alias["estimated_bytes"] = targets[1]["estimated_bytes"].clone();
    envelope["data"]["plan"]["targets"][1] = alias;
    let bytes = serde_json::to_vec(&envelope).unwrap();
    refused(
        root,
        &bytes,
        &[first, second],
        "invalid_plan: duplicate canonical action fingerprint:",
    );
    assert!(plan(root, &bytes, &[first]).status.success());
}

#[test]
fn clean_plan_selects_half_of_ten_thousand_rows_in_reverse_in_process() {
    let fixture = TempDir::new().unwrap();
    let root = fixture.path();
    let input = root.join("large.json");
    let output = root.join("large-plan.json");
    fs::write(&input, serde_json::to_vec(&report(root, 10_000)).unwrap()).unwrap();

    // The public in-process dispatcher uses the real parser without a Windows argv limit.
    let mut args = vec![
        "devsweep".into(),
        "clean".into(),
        "plan".into(),
        "--observation".into(),
        input.into_os_string(),
        "--output".into(),
        output.clone().into_os_string(),
        "--select".into(),
    ];
    args.extend(
        (1..10_000)
            .step_by(2)
            .rev()
            .map(|i| format!("cache-{i}").into()),
    );
    devsweep::run_with_args(args).unwrap();
    let saved: UntrustedPlan = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
    assert_eq!(saved.targets.len(), 5_000);
    for (index, target) in saved.targets.iter().enumerate() {
        let expected = 9_999 - 2 * index;
        assert_eq!(target.id.as_str(), format!("cache-{expected}"));
        assert_eq!(target.estimated_bytes, expected as u64);
        assert!(target.selected_by_default);
    }
}
