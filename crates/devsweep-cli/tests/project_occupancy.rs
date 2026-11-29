use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::Value;

struct Project {
    temp: tempfile::TempDir,
    root: PathBuf,
    file: PathBuf,
}

impl Project {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        let dir = root.join("node_modules/pkg/lib/generated");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(root.join(".next/cache")).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::write(root.join(".next/cache/idle"), "cache").unwrap();
        let file = dir.join("module.js");
        fs::write(&file, "module").unwrap();
        Self { temp, root, file }
    }
    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_devsweep"))
            .args(args)
            .env("LOCALAPPDATA", self.temp.path())
            .env("APPDATA", self.temp.path())
            .env("XDG_CONFIG_HOME", self.temp.path())
            .env("XDG_DATA_HOME", self.temp.path())
            .output()
            .unwrap()
    }
    fn scan(&self) -> (Output, Value) {
        let out = self.cli(&[
            "clean",
            "scan",
            "--root",
            self.root.to_str().unwrap(),
            "--scope",
            "projects",
            "--format",
            "json",
        ]);
        let observation = serde_json::from_slice(&out.stdout).unwrap();
        fs::write(self.temp.path().join("observation.json"), &out.stdout).unwrap();
        (out, observation)
    }
    fn select(&self, id: &str, dest: &Path) -> Output {
        self.cli(&[
            "clean",
            "plan",
            "--observation",
            self.temp.path().join("observation.json").to_str().unwrap(),
            "--select",
            id,
            "--output",
            dest.to_str().unwrap(),
        ])
    }
}

fn row<'a>(scan: &'a Value, rule: &str) -> &'a Value {
    scan["data"]["plan"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rule_id"] == rule)
        .unwrap()
}

#[cfg(windows)]
#[test]
fn busy_target_refused_while_idle_sibling_remains_reviewable() {
    let project = Project::new();
    let _held = fs::File::open(&project.file).unwrap();
    let (out, scan) = project.scan();
    assert_eq!(out.status.code(), Some(5), "{scan}");
    for (language, explanation) in [("en", "In use by"), ("zh-CN", "正在占用")] {
        let result = project.cli(&[
            "--language",
            language,
            "clean",
            "scan",
            "--scope",
            "projects",
            "--root",
            project.root.to_str().unwrap(),
        ]);
        let text = String::from_utf8(result.stdout).unwrap();
        assert_eq!(result.status.code(), Some(5), "{text}");
        assert!(
            text.contains(explanation) && text.contains(&format!("PID {}", std::process::id())),
            "{text}"
        );
    }
    let target = row(&scan, "node.node_modules");
    assert_eq!(target["intent"]["type"], "inspect_only");
    let evidence = target["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["type"] == "project_occupancy")
        .unwrap();
    assert_eq!(evidence["observation"]["status"], "busy");
    assert_eq!(evidence["observation"]["owner"]["pid"], std::process::id());
    assert!(
        evidence["observation"]["owner"]["name"]
            .as_str()
            .unwrap()
            .contains("project_occupancy")
    );
    let coverage = scan["data"]["health"]["coverage"].as_array().unwrap();
    assert_eq!(coverage.len(), 1);
    assert_eq!(coverage[0]["status"], "busy");
    let dest = project.temp.path().join("plan.json");
    assert!(
        !project
            .select(target["id"].as_str().unwrap(), &dest)
            .status
            .success()
    );
    assert!(!dest.exists());
    assert!(
        project
            .select(row(&scan, "node.next_cache")["id"].as_str().unwrap(), &dest)
            .status
            .success()
    );
}

#[cfg(not(windows))]
#[test]
fn unix_open_project_artifact_still_supports_explicit_selection_and_preview() {
    let project = Project::new();
    let _held = fs::File::open(&project.file).unwrap();
    let (out, scan) = project.scan();
    assert!(out.status.success(), "{scan}");
    let dest = project.temp.path().join("plan.json");
    assert!(
        project
            .select(
                row(&scan, "node.node_modules")["id"].as_str().unwrap(),
                &dest
            )
            .status
            .success()
    );
    let preview = project.cli(&[
        "clean",
        "preview",
        "--plan",
        dest.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(preview.status.success());
    assert!(project.file.exists());
}

#[cfg(windows)]
#[test]
fn newly_held_artifact_invalidates_preview_and_refuses_move() {
    let project = Project::new();
    let (out, scan) = project.scan();
    assert!(out.status.success());
    let plan = project.temp.path().join("plan.json");
    assert!(
        project
            .select(
                row(&scan, "node.node_modules")["id"].as_str().unwrap(),
                &plan
            )
            .status
            .success()
    );
    let preview = || {
        project.cli(&[
            "clean",
            "preview",
            "--plan",
            plan.to_str().unwrap(),
            "--format",
            "json",
        ])
    };
    let initial: Value = serde_json::from_slice(&preview().stdout).unwrap();
    let digest = initial["data"]["digest"].as_str().unwrap();
    let _held = fs::File::open(&project.file).unwrap();
    let denied = preview();
    let refusal: Value = serde_json::from_slice(&denied.stdout).unwrap();
    assert_eq!(denied.status.code(), Some(4), "{refusal}");
    assert_eq!(refusal["error"]["code"], "project_artifact_busy");
    let result = project.cli(&[
        "clean",
        "execute",
        "--plan",
        plan.to_str().unwrap(),
        "--preview-digest",
        digest,
        "--confirm",
        "--format",
        "json",
    ]);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result.status.code(), Some(5), "{report}");
    assert_eq!(
        report["data"]["outcomes"][0]["status"]["reason"],
        "project_artifact_busy"
    );
    assert_eq!(fs::read_to_string(project.file).unwrap(), "module");
}

#[cfg(windows)]
#[test]
fn inaccessible_subdirectory_keeps_entire_artifact_in_place() {
    use std::os::windows::fs::OpenOptionsExt;
    let project = Project::new();
    let (out, scan) = project.scan();
    assert!(out.status.success());
    let plan = project.temp.path().join("plan.json");
    let id = row(&scan, "node.node_modules")["id"].as_str().unwrap();
    assert!(project.select(id, &plan).status.success());
    let plan = plan.to_str().unwrap();
    let preview = || project.cli(&["clean", "preview", "--plan", plan, "--format", "json"]);
    let initial: Value = serde_json::from_slice(&preview().stdout).unwrap();
    let digest = initial["data"]["digest"].as_str().unwrap();
    // FILE_FLAG_BACKUP_SEMANTICS permits opening the directory itself. Deny shared directory listing.
    let exclusive = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(project.file.parent().unwrap())
        .unwrap();
    let (out, scan) = project.scan();
    assert_eq!(out.status.code(), Some(5), "{scan}");
    assert_eq!(
        row(&scan, "node.node_modules")["intent"]["type"],
        "inspect_only"
    );
    assert_eq!(
        scan["data"]["health"]["coverage"][0]["status"],
        "ownership_unknown"
    );
    let result = preview();
    let refusal: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result.status.code(), Some(4), "{refusal}");
    assert_eq!(refusal["error"]["code"], "project_occupancy_unknown");
    let result = project.cli(&[
        "clean",
        "execute",
        "--plan",
        plan,
        "--preview-digest",
        digest,
        "--confirm",
        "--format",
        "json",
    ]);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result.status.code(), Some(5), "{report}");
    assert_eq!(
        report["data"]["outcomes"][0]["status"]["reason"],
        "project_occupancy_unknown"
    );
    drop(exclusive);
    assert_eq!(fs::read_to_string(project.file).unwrap(), "module");
}

#[cfg(windows)]
#[test]
fn held_file_beyond_directory_budget_is_unknown_and_sibling_is_independent() {
    let project = Project::new();
    let mut deep = project.file.parent().unwrap().to_owned();
    for _ in 0..258 {
        deep.push("d");
    }
    fs::create_dir_all(&deep).unwrap();
    let held = deep.join("held");
    fs::write(&held, "fixture").unwrap();
    let _held = fs::File::open(held).unwrap();
    let (_, scan) = project.scan();
    let row_blocked = row(&scan, "node.node_modules");
    let evidence = row_blocked["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["type"] == "project_occupancy")
        .unwrap();
    assert_eq!(evidence["observation"]["status"], "ownership_unknown");
    assert_eq!(evidence["observation"]["reason"], "path_limit");
    assert_eq!(row_blocked["intent"]["type"], "inspect_only");
    assert!(
        project
            .select(
                row(&scan, "node.next_cache")["id"].as_str().unwrap(),
                &project.temp.path().join("plan.json")
            )
            .status
            .success()
    );
}
