use std::{
    fs, io,
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};

use devsweep_core::status::{
    BackendCall, FakeClock, KeepAwakeAudit, KeepAwakeError, KeepAwakeService, KeepAwakeSession,
    RecordingBackend, RecordingKeepAwakeAudit, StatusActionAuditAction, StatusActionAuditCode,
    StatusActionAuditRecordV1,
};
use serde_json::{Value, json};

fn cli(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_devsweep"));
    cmd.current_dir(home);
    for var in [
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "HOME",
        "XDG_CONFIG_HOME",
        "ProgramData",
    ] {
        cmd.env(var, home);
    }
    cmd
}

fn isolated() -> tempfile::TempDir {
    #[cfg(target_os = "macos")]
    let base = std::env::temp_dir().canonicalize().unwrap();
    #[cfg(not(target_os = "macos"))]
    let base = std::env::temp_dir();
    tempfile::tempdir_in(base).unwrap()
}

fn closed_pipe() -> Stdio {
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    writer.into()
}

#[test]
fn root_edit_requires_a_viable_result_channel_before_creating_the_store() {
    let temp = isolated();
    let home = temp.path();
    let store = home.join("DevSweep/settings/clean-scan-roots-v1.json");
    let add = || {
        let mut cmd = cli(home);
        cmd.args(["clean", "roots", "add", "--path"])
            .arg(home)
            .arg("--confirm");
        cmd
    };
    refused_outputs(home, || {
        let mut cmd = add();
        cmd.args(["--format", "json"]);
        cmd
    });
    assert!(
        !store.exists(),
        "preflight must precede the first configuration write"
    );
    let malformed = add().args(["--output", "file/"]).output().unwrap();
    assert_eq!(malformed.status.code(), Some(6));
    assert!(!store.exists());
    let out = add()
        .args(["--format", "json", "--output", "new"])
        .stdout(closed_pipe())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    let doc: Value = serde_json::from_slice(&fs::read(home.join("new")).unwrap()).unwrap();
    assert_eq!(doc["command"], "clean.roots.add");
    assert_eq!(doc["data"]["roots"].as_array().unwrap().len(), 1);
    assert!(store.exists());
}

fn refused_files(home: &Path, command: impl Fn() -> Command) {
    let sentinel = home.join("existing");
    fs::write(&sentinel, b"\0sentinel\xff").unwrap();
    for (destination, code) in [
        ("existing", "output_exists"),
        ("missing/result", "output_open_failed"),
        ("existing/result", "output_open_failed"),
    ] {
        let mut cmd = command();
        let out = cmd.args(["--output", destination]).output().unwrap();
        assert_eq!(out.status.code(), Some(6), "{cmd:?}: {out:?}");
        assert!(out.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(code),
            "{cmd:?}: {out:?}"
        );
        assert_eq!(fs::read(&sentinel).unwrap(), b"\0sentinel\xff");
    }
}

fn refused_outputs(home: &Path, command: impl Fn() -> Command) {
    refused_files(home, &command);
    #[cfg(windows)]
    {
        let mut cmd = command();
        let out = cmd.stdout(closed_pipe()).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{cmd:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("broken_pipe"),
            "{cmd:?}: {out:?}"
        );
    }
}

#[test]
fn closed_merged_streams_preserve_preflight_exit_without_dispatch() {
    let temp = isolated();
    let home = temp.path();
    let sentinel = home.join("existing");
    fs::write(&sentinel, b"keep").unwrap();
    for format in ["human", "json"] {
        let run = |output: &[&str]| {
            let (reader, writer) = io::pipe().unwrap();
            drop(reader);
            cli(home)
                .args(["clean", "protect", "add", "--confirm", "--path"])
                .arg(home)
                .args(["--format", format])
                .args(output)
                .stdout(writer.try_clone().unwrap())
                .stderr(writer)
                .status()
                .unwrap()
                .code()
        };
        #[cfg(windows)]
        assert_eq!(run(&[]), Some(0), "{format}: known closed stdout");
        assert_eq!(run(&["--output", "existing"]), Some(6), "{format}");
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
        assert!(!home.join("DevSweep/audit").exists());
        let listed = cli(home)
            .args(["clean", "protect", "list", "--format", "json"])
            .output()
            .unwrap();
        assert!(listed.status.success());
        let doc: Value = serde_json::from_slice(&listed.stdout).unwrap();
        assert_eq!(doc["data"]["count"], 0);
    }
}

fn protection_store() -> &'static Path {
    if cfg!(target_os = "macos") {
        Path::new("Library/Application Support/devsweep/protected-paths.json")
    } else {
        Path::new("devsweep/protected-paths.json")
    }
}

#[test]
fn protection_load_error_does_not_create_the_missing_lock() {
    let temp = isolated();
    let home = temp.path();
    let store = home.join(protection_store());
    fs::create_dir_all(store.parent().unwrap()).unwrap();
    fs::write(&store, b"{").unwrap();
    let lock = store.with_extension("lock");
    let remove = |output: &Path| {
        let out = cli(home)
            .args(["clean", "protect", "remove", "--path"])
            .arg(home)
            .args(["--confirm", "--format", "json", "--output"])
            .arg(output)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(4), "{out:?}");
        assert!(out.stdout.is_empty());
        out
    };
    let report = home.join("error.json");
    assert!(remove(&report).stderr.is_empty());
    let doc: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(doc["error"]["code"], "protection_store_unavailable");
    let out = remove(&lock);
    assert!(!lock.exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("protection_store_unavailable"));
    assert_eq!(fs::read(store).unwrap(), b"{");
    assert!(!home.join("DevSweep/audit").exists());
}

#[test]
fn configuration_edits_cannot_use_their_own_files_as_results() {
    let roots = Path::new("DevSweep/settings/clean-scan-roots-v1.json");
    let protections = protection_store();
    let audit = Path::new("DevSweep/audit/v1/clean.jsonl");
    let protection_lock = protections.with_extension("lock");
    let audit_lock = audit.with_extension("lock");
    for (group, store, result) in [
        ("protect", protections, protections),
        ("roots", roots, roots),
        ("protect", protections, &protection_lock),
        ("protect", protections, audit),
        ("protect", protections, &audit_lock),
    ] {
        let temp = isolated();
        let home = temp.path();
        let destination = home.join(result);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        let command = |verb: &str, output: &Path| {
            let mut cmd = cli(home);
            cmd.args(["clean", group, verb, "--path"])
                .arg(home)
                .args(["--confirm", "--format", "json", "--output"])
                .arg(output);
            cmd
        };
        let edit = |verb: &str, output: &Path| command(verb, output).output().unwrap();
        let invalid = |verb: &str, output: &Path| {
            let out = command(verb, output)
                .args(["--language", "en"])
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(2), "{result:?}: {out:?}");
            assert!(out.stdout.is_empty());
            out
        };
        let report = home.join("error.json");
        assert!(invalid("remove", &report).stderr.is_empty());
        let doc: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        assert_eq!(doc["error"]["code"], "invalid_cli");

        for (verb, output) in [("remove", result), ("add", destination.as_path())] {
            let out = invalid(verb, output);
            assert!(!destination.exists(), "{group} {verb} created {result:?}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("invalid_cli"));
            let out = edit(verb, output);
            assert_eq!(out.status.code(), Some(6), "{result:?}: {out:?}");
            assert!(out.stdout.is_empty());
            for path in [store, audit, &protection_lock, &audit_lock] {
                assert!(!home.join(path).exists(), "{group} {verb} created {path:?}");
            }
            assert!(String::from_utf8_lossy(&out.stderr).contains("output_open_failed"));
        }
        #[cfg(windows)]
        {
            let alias = destination.as_os_str().to_ascii_uppercase();
            let out = edit("add", Path::new(&alias));
            assert_eq!(out.status.code(), Some(6), "{out:?}");
            assert!(!home.join(store).exists());
            assert!(!home.join(audit).exists());
        }

        let other = home.join(result.file_name().unwrap());
        let out = edit("add", &other);
        assert!(out.status.success(), "{out:?}");
        assert!(other.is_file());
        let before = fs::read(&destination).unwrap();
        let out = edit("remove", &destination);
        assert_eq!(out.status.code(), Some(6));
        assert!(String::from_utf8_lossy(&out.stderr).contains("output_exists"));
        assert_eq!(fs::read(&destination).unwrap(), before);
    }
}

#[test]
fn configuration_edits_do_not_change_the_list_or_append_audit_on_refusal() {
    for group in ["protect", "roots"] {
        let dir = isolated();
        let home = dir.path();
        let target = home.join("target");
        fs::create_dir(&target).unwrap();
        let audit = home.join("DevSweep/audit/v1/clean.jsonl");
        let list = || {
            let out = cli(home)
                .args(["clean", group, "list", "--format", "json"])
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["data"].clone()
        };
        let empty = list();
        for verb in ["add", "remove"] {
            let edit = || {
                let mut cmd = cli(home);
                cmd.args(["clean", group, verb, "--path"])
                    .arg(&target)
                    .arg("--confirm");
                cmd
            };
            let before = list();
            let journal = fs::read(&audit).ok();
            refused_outputs(home, edit);
            assert_eq!(list(), before);
            assert_eq!(fs::read(&audit).ok(), journal);
            let out = edit()
                .args(["--output", verb])
                .stdout(closed_pipe())
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            assert!(out.stderr.is_empty());
            assert!(!fs::read(home.join(verb)).unwrap().is_empty());
            assert_ne!(list(), before);
        }
        assert_eq!(list(), empty);
        if group == "protect" {
            assert_eq!(fs::read_to_string(audit).unwrap().lines().count(), 4);
        }
    }
}

fn refuses_action_file(command: &mut Command, output: &Path) {
    let out = command.arg("--output").arg(output).output().unwrap();
    assert_eq!(out.status.code(), Some(6), "{command:?}: {out:?}");
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("output_open_failed"),
        "{command:?}: {out:?}"
    );
    assert!(!command.get_current_dir().unwrap().join(output).exists());
}

#[test]
fn action_preflight_localizes_human_diagnostics_and_escapes_output_paths() {
    let temp = isolated();
    let home = temp.path();
    fs::write(home.join("plan"), br#"{"version":2,"targets":[]}"#).unwrap();
    fs::write(home.join("existing"), b"sentinel").unwrap();
    let execute = || unconfirmed_digest_action(home, "clean execute");
    for (language, conflict, inspection, existing) in [
        (
            "zh-CN",
            "输出路径与本次操作所需的路径冲突",
            "无法检查输出路径",
            "输出文件已存在",
        ),
        (
            "en",
            "output conflicts with a path required by the action",
            "failed to inspect output",
            "Output already exists",
        ),
    ] {
        for (path, code, message) in [
            ("DevSweep", "output_open_failed", conflict),
            ("missing/\u{202e}file", "output_open_failed", inspection),
            ("existing", "output_exists", existing),
        ] {
            let out = execute()
                .args(["--language", language, "--output", path])
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(6), "{out:?}");
            assert!(out.stdout.is_empty());
            let diagnostic = String::from_utf8(out.stderr).unwrap();
            assert!(
                diagnostic.contains(&format!("{code}: {message}")),
                "{diagnostic}"
            );
            assert!(diagnostic.contains(&path.replace('\u{202e}', "\\u{202e}")));
            assert!(!diagnostic.contains('\u{202e}'));
        }
    }
    let machine = execute()
        .args(["--format", "json", "--output", "DevSweep"])
        .output()
        .unwrap();
    assert_eq!(machine.status.code(), Some(6));
    assert!(machine.stdout.is_empty());
    assert_eq!(
        String::from_utf8(machine.stderr).unwrap().trim(),
        "output_open_failed: output conflicts with a path required by the action: DevSweep"
    );
    assert_eq!(fs::read(home.join("existing")).unwrap(), b"sentinel");
    assert!(!home.join("DevSweep").exists());
}

#[test]
fn clean_execute_reserves_its_journal_lock_and_required_directories() {
    let temp = isolated();
    let home = temp.path();
    let project = home.join("project");
    let cache = project.join("node_modules");
    fs::create_dir_all(&cache).unwrap();
    fs::write(project.join("package.json"), "{}").unwrap();
    fs::write(cache.join("keep"), b"fixture").unwrap();
    let scan = cli(home)
        .args(["clean", "scan", "--scope", "projects", "--root"])
        .arg(&project)
        .args(["--format", "json"])
        .output()
        .unwrap();
    let mut doc: Value = serde_json::from_slice(&scan.stdout).unwrap();
    let plan = &mut doc["data"]["plan"];
    assert_eq!(plan["targets"][0]["rule_id"], "node.node_modules");
    plan["targets"][0]["selected_by_default"] = true.into();
    fs::write(home.join("plan"), serde_json::to_vec(plan).unwrap()).unwrap();

    let execute = || unconfirmed_digest_action(home, "clean execute");
    refuses_action_file(&mut execute(), Path::new("DevSweep"));
    let audit = home.join("DevSweep/audit/v1");
    fs::create_dir_all(&audit).unwrap();
    refuses_action_file(
        execute().args(["--format", "json"]),
        &audit.join("clean.jsonl"),
    );
    refuses_action_file(&mut execute(), Path::new("DevSweep/audit/v1/clean.lock"));
    let other = execute()
        .args(["--output", "clean.jsonl"])
        .output()
        .unwrap();
    assert_eq!(other.status.code(), Some(3), "{other:?}");
    assert!(String::from_utf8_lossy(&other.stderr).contains("stale_confirmation"));
    fs::write(home.join("plan"), b"{").unwrap();
    let invalid = execute()
        .args(["--format", "json", "--output"])
        .arg(audit.join("clean.jsonl"))
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("invalid_plan"));
    assert!(invalid.stdout.is_empty());
    assert!(audit.read_dir().unwrap().next().is_none());
    assert_eq!(fs::read(cache.join("keep")).unwrap(), b"fixture");
}

#[test]
fn clean_execute_keeps_results_outside_selected_sources_only() {
    let dir = isolated();
    let home = dir.path();
    let project = home.join("project");
    let selected = project.join("node_modules");
    let nested = selected.join("pkg");
    let sibling = project.join("node_modules-old");
    let unselected = project.join(".pytest_cache");
    for path in [&nested, &sibling, &unselected] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(project.join("package.json"), "{}").unwrap();
    fs::write(project.join("pyproject.toml"), "").unwrap();
    let keep = nested.join("keep");
    fs::write(&keep, b"fixture").unwrap();
    let link = sibling.join("linked");
    fs::hard_link(&keep, &link).unwrap();
    let scan = cli(home)
        .args(["clean", "scan", "--scope", "projects", "--root"])
        .arg(&project)
        .args(["--format", "json"])
        .output()
        .unwrap();
    let mut doc: Value = serde_json::from_slice(&scan.stdout).unwrap();
    let plan = &mut doc["data"]["plan"];
    let targets = plan["targets"].as_array_mut().unwrap();
    assert_eq!(targets.len(), 2, "{targets:?}");
    for target in targets {
        target["selected_by_default"] = (target["rule_id"] == "node.node_modules").into();
    }
    fs::write(home.join("plan"), serde_json::to_vec(plan).unwrap()).unwrap();
    let execute = || unconfirmed_digest_action(home, "clean execute");
    refuses_action_file(&mut execute(), &selected.join("result"));
    refuses_action_file(execute().args(["--format", "json"]), &nested.join("result"));
    #[cfg(windows)]
    refuses_action_file(&mut execute(), Path::new("project/NODE_MODULES/pkg/result"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&nested, home.join("alias")).unwrap();
        refuses_action_file(&mut execute(), Path::new("alias/result"));
    }
    // The final parent is outside the selection, but the path to it can
    // disappear with the selected directory.
    #[cfg(unix)]
    refuses_action_file(&mut execute(), &selected.join("../receipt"));
    let escape = selected.join("outside");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&sibling, &escape).unwrap();
    #[cfg(windows)]
    assert!(
        Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(&escape)
            .arg(&sibling)
            .output()
            .unwrap()
            .status
            .success()
    );
    refuses_action_file(&mut execute(), &escape.join("receipt"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&escape, home.join("indirect")).unwrap();
        refuses_action_file(&mut execute(), Path::new("indirect/receipt"));
    }
    for existing in [&selected, &keep, &link] {
        let out = execute().arg("--output").arg(existing).output().unwrap();
        assert_eq!(out.status.code(), Some(6), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("output_exists"));
    }
    #[cfg(windows)]
    let indirect = selected.join(".."); // Win32 collapses ".." before traversal.
    #[cfg(unix)]
    let indirect = sibling.join("..");
    for other in [sibling, unselected, indirect] {
        let output = other.join("result");
        let out = execute().arg("--output").arg(&output).output().unwrap();
        assert_eq!(out.status.code(), Some(3), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("stale_confirmation"));
        assert!(!output.exists());
    }
    assert_eq!(fs::read(&keep).unwrap(), b"fixture");
    assert_eq!(fs::read(&link).unwrap(), b"fixture");
    assert!(!home.join("DevSweep/audit").exists());
}

// Never supply a matching digest, even when testing preflight on a valid plan.
fn unconfirmed_digest_action(home: &Path, args: &str) -> Command {
    let mut cmd = cli(home);
    cmd.args(args.split_ascii_whitespace())
        .args(["--plan", "plan", "--confirm", "--preview-digest"])
        .arg(format!("sha256:{}", "0".repeat(64)));
    cmd
}

#[test]
fn ai_output_cannot_take_the_recovery_directory() {
    use devsweep_core::{
        ai::{AiClass, AiProvider, AiScanRequest, plan_ai, scan_ai},
        process::FlagCancelObserver,
    };

    let temp = isolated();
    let home = temp.path();
    fs::create_dir(home.join("cache")).unwrap();
    let cache = home.join("cache/regen-test");
    fs::create_dir(&cache).unwrap();
    fs::write(cache.join("keep"), b"fixture").unwrap();
    let observation = scan_ai(
        &AiScanRequest {
            provider: Some(AiProvider::Codex),
            home: Some(home.to_owned()),
        },
        &FlagCancelObserver::new(),
    )
    .unwrap();
    let cleanup = plan_ai(&observation, AiClass::RegenerableCache).unwrap();
    assert_eq!(cleanup.targets[0].relative_path, "cache/regen-test");
    fs::write(home.join("plan"), serde_json::to_vec(&cleanup).unwrap()).unwrap();
    refuses_action_file(
        &mut unconfirmed_digest_action(home, "clean ai execute"),
        Path::new(".devsweep-recovery"),
    );
    refuses_action_file(
        &mut unconfirmed_digest_action(home, "clean ai execute"),
        &cache.join("result"),
    );
    assert!(!home.join(".devsweep-recovery").exists());
    assert_eq!(fs::read(cache.join("keep")).unwrap(), b"fixture");
}

#[test]
fn ai_output_cannot_take_a_restore_destination() {
    use devsweep_core::ai::{preview_ai, restore_plan};

    let temp = isolated();
    let home = temp.path();
    let execute = || unconfirmed_digest_action(home, "clean ai execute");
    let hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    let id = "1234567890abcdef1234567890abcdef";
    let bundle = home.join(".devsweep-recovery").join(id);
    fs::create_dir_all(&bundle).unwrap();
    fs::write(bundle.join("payload"), b"abc").unwrap();
    let manifest = json!({
        "schema":"devsweep.ai.recovery.v1","version":1,"id":id,"provider":"codex",
        "class":"session_archive","relative_path":"sessions/s2.json",
        "content_sha256":hash,"kind":"file"
    });
    fs::write(bundle.join("manifest.json"), manifest.to_string()).unwrap();
    let restore = restore_plan(home, id).unwrap();
    assert_ne!(
        preview_ai(&restore).unwrap().digest,
        format!("sha256:{}", "0".repeat(64))
    );
    fs::write(home.join("plan"), serde_json::to_vec(&restore).unwrap()).unwrap();
    refuses_action_file(&mut execute(), Path::new("sessions"));
    fs::create_dir(home.join("sessions")).unwrap();
    refuses_action_file(
        execute().args(["--format", "json"]),
        &home.join("sessions/s2.json"),
    );
    let other = execute().args(["--output", "s2.json"]).output().unwrap();
    assert_eq!(other.status.code(), Some(3), "{other:?}");
    assert!(String::from_utf8_lossy(&other.stderr).contains("stale_confirmation"));
    assert!(!home.join("sessions/s2.json").exists());
    assert_eq!(fs::read(bundle.join("payload")).unwrap(), b"abc");
}

fn leftover_plan() -> Value {
    json!({"version":1,"software_id":"fixture",
        "identity":{"source":"msix","package_full_name":"Example_1.0.0.0_x64__publisher"},
        "uninstall_operation_id":"fixture","selected_candidate_ids":["fixture"]})
}

fn write_inventory(home: &Path) {
    let inventory = json!({
        "version":1, "observed_at_unix_ms":1, "sources":[], "entries":[],
        "fingerprint":format!("sha256:{}", "0".repeat(64))
    });
    fs::write(home.join("inventory"), inventory.to_string()).unwrap();
}

#[test]
fn software_support_output_cannot_take_either_journal_or_the_shared_lock() {
    let dir = isolated();
    let home = dir.path();
    let audit = home.join("DevSweep/audit/v1");
    fs::create_dir_all(&audit).unwrap();
    fs::write(home.join("plan"), leftover_plan().to_string()).unwrap();
    write_inventory(home);
    let args = "software leftovers execute --inventory inventory";
    let execute = || unconfirmed_digest_action(home, args);
    for name in ["software.jsonl", "software.lock", "software-support.jsonl"] {
        refuses_action_file(&mut execute(), &audit.join(name));
    }
    assert!(audit.read_dir().unwrap().next().is_none());
}

#[test]
fn registry_result_cannot_take_the_offline_backup() {
    let dir = isolated();
    let home = dir.path();
    let key = home.join("DevSweepResidue");
    fs::write(&key, b"before").unwrap();
    let plan = devsweep_core::software::plan_registry_residue(&key).unwrap();
    fs::write(home.join("plan"), serde_json::to_vec(&plan).unwrap()).unwrap();
    let execute = || {
        unconfirmed_digest_action(
            home,
            "software leftovers registry-execute --key DevSweepResidue --backup backup",
        )
    };
    // An exact duplicate is already a CLI usage error. Its JSON error must not
    // create the very backup that validation refused as an output.
    let out = execute()
        .args(["--format", "json", "--output", "backup"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid_cli"));
    assert!(!home.join("backup").exists());
    #[cfg(windows)]
    let alias = home.join("BACKUP");
    #[cfg(unix)]
    let alias = {
        std::os::unix::fs::symlink(home, home.join("alias")).unwrap();
        home.join("alias/backup")
    };
    #[cfg(any(windows, unix))]
    refuses_action_file(execute().args(["--format", "json"]), &alias);
    #[cfg(windows)]
    refuses_action_file(
        unconfirmed_digest_action(
            home,
            "software leftovers registry-execute --key DevSweepResidue --backup résumé.json",
        )
        .args(["--format", "json"]),
        Path::new("RÉSUMÉ.JSON"),
    );
    #[cfg(target_os = "macos")]
    refuses_action_file(
        unconfirmed_digest_action(
            home,
            "software leftovers registry-execute --key DevSweepResidue --backup café.json",
        )
        .args(["--format", "json"]),
        Path::new("cafe\u{301}.json"),
    );
    assert_eq!(fs::read(key).unwrap(), b"before");
}

#[test]
fn audited_actions_reject_their_own_missing_journal_before_opening_the_lock() {
    use devsweep_core::optimize::{MaintenancePlanV2, plan_operation};
    let dir = isolated();
    let home = dir.path();
    let audit = home.join("DevSweep/audit/v1");
    fs::create_dir_all(&audit).unwrap();
    // Directories in place of locks block live probes even on a regression.
    for lock in ["software.lock", "optimize.lock"] {
        fs::create_dir(audit.join(lock)).unwrap();
    }
    let digest = format!("sha256:{}", "0".repeat(64));
    for (args, plan, name) in [
        (
            "software uninstall",
            json!({"version":1,"inventory_fingerprint":digest,"inventory_observed_at_unix_ms":1,
            "expires_at_unix_ms":2,"selected_ids":["software:v1:msi:fixture"]}),
            "software.jsonl",
        ),
        (
            "optimize run",
            json!(plan_operation("dns.flush").unwrap()),
            "optimize.jsonl",
        ),
        (
            "optimize run",
            json!(MaintenancePlanV2::new(&["dns.flush".into()]).unwrap()),
            "optimize.jsonl",
        ),
        (
            "status process terminate",
            json!(
                devsweep_core::status::bind_process_termination_plan(42, 1000, "fixture.exe")
                    .unwrap()
            ),
            "status.jsonl",
        ),
    ] {
        fs::write(home.join("plan"), plan.to_string()).unwrap();
        refuses_action_file(
            &mut unconfirmed_digest_action(home, args),
            &audit.join(name),
        );
    }
    assert!(!audit.join("status.lock").exists());
}

#[cfg(windows)]
#[test]
fn optimize_startup_backup_and_directory_are_not_result_files() {
    use devsweep_core::optimize::{MaintenancePlanV2, plan_operation};
    let dir = isolated();
    let home = dir.path();
    fs::create_dir_all(home.join("DevSweep/audit/v1/optimize.lock")).unwrap();
    let operation = "maintenance.dead_startup";
    for plan in [
        json!(plan_operation(operation).unwrap()),
        json!(MaintenancePlanV2::new(&["dns.flush".into(), operation.into()]).unwrap()),
    ] {
        fs::write(home.join("plan"), plan.to_string()).unwrap();
        let temp = isolated();
        let backup = temp.path().join("devsweep-dead-startup");
        let execute = || {
            let mut cmd = unconfirmed_digest_action(home, "optimize run");
            cmd.env("TMP", temp.path()).env("TEMP", temp.path());
            cmd
        };
        refuses_action_file(&mut execute(), &backup);
        fs::create_dir(&backup).unwrap();
        refuses_action_file(&mut execute(), &backup.join("dead-startup.reg"));
    }
    assert!(!home.join("DevSweep/audit/v1/optimize.jsonl").exists());
}

#[test]
fn leftover_preflight_follows_confirmation_plan_and_inventory_decoding() {
    let dir = isolated();
    let home = dir.path();
    let digest = format!("sha256:{}", "0".repeat(64));
    let action = || {
        let mut cmd = cli(home);
        cmd.args([
            "software",
            "leftovers",
            "execute",
            "--inventory",
            "inventory",
            "--plan",
            "plan",
            "--preview-digest",
            &digest,
        ]);
        cmd
    };
    let plan = home.join("plan");
    fs::write(&plan, serde_json::to_vec(&leftover_plan()).unwrap()).unwrap();
    let unauthorized = action().args(["--output", "new"]).output().unwrap();
    assert_eq!(unauthorized.status.code(), Some(2));
    assert!(!home.join("new").exists());

    let confirmed = || {
        let mut cmd = action();
        cmd.arg("--confirm");
        cmd
    };
    let missing = confirmed().args(["--output", "new"]).output().unwrap();
    assert_eq!(missing.status.code(), Some(6));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("inventory_read_failed"));
    assert!(!home.join("new").exists());
    for code in ["inventory_read_failed", "invalid_software_inventory"] {
        if code == "invalid_software_inventory" {
            fs::write(home.join("inventory"), b"{").unwrap();
        }
        refused_files(home, confirmed);
        for format in ["human", "json"] {
            let out = confirmed()
                .args(["--format", format])
                .stdout(closed_pipe())
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(6), "{format}: {out:?}");
            if format == "human" {
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains(code),
                    "{out:?}"
                );
            }
        }
    }
    write_inventory(home);
    refused_outputs(home, confirmed);

    fs::write(&plan, b"{").unwrap();
    let invalid = confirmed().args(["--output", "existing"]).output().unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("invalid_plan"));
    assert_eq!(fs::read(home.join("existing")).unwrap(), b"\0sentinel\xff");
    assert!(!home.join("DevSweep/audit").exists());
}

#[test]
fn action_inputs_are_decoded_before_preflight_but_no_executor_or_audit_starts() {
    use devsweep_core::optimize::{MaintenancePlanV2, plan_operation};
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let digest = format!("sha256:{}", "0".repeat(64));
    let plan = home.join("plan");
    fs::write(home.join("existing"), b"\0sentinel\xff").unwrap();
    let key = home.join("DevSweepResidue");
    fs::write(&key, b"before").unwrap();
    fs::write(home.join("hive"), b"fixture").unwrap();
    write_inventory(home);
    let action = |args: &str| unconfirmed_digest_action(home, args);
    let package = |id| json!({"package_id":id, "source":"winget", "installed_version":"1", "available_version":"2"});
    let toggle = json!({"version":1,"entry_id":"fixture", "requested_enabled":false,
        "expected_entry_identity_sha256":"0".repeat(64), "expected_approval_identity_sha256":"1".repeat(64)});
    // The digest deliberately cannot authorize any host operation. The provider,
    // process name, inventory, and saved identities all belong to this fixture.
    for (args, document) in [
        ("clean execute", json!({"version":2,"targets":[]})),
        (
            "clean ai execute",
            json!({"schema":"devsweep.ai.plan.v1","version":1,"kind":"cleanup","provider":"codex",
            "home":home,"class":"regenerable_cache","targets":[],"refused":[]}),
        ),
        (
            "software uninstall",
            json!({"version":1,"inventory_fingerprint":digest,"inventory_observed_at_unix_ms":1,
            "expires_at_unix_ms":2,"selected_ids":["software:v1:msi:fixture"]}),
        ),
        (
            "software updates execute --provider missing-double",
            json!({"version":1,"provider_fingerprint":digest,
            "package_id":"Example.One","source":"winget","installed_version":"1","available_version":"2"}),
        ),
        (
            "software updates execute --provider missing-double",
            json!({"version":2,"provider_fingerprint":digest,
            "packages":[package("Example.One"),package("Example.Two")]}),
        ),
        ("software startup execute", toggle.clone()),
        ("software startup hive-execute --hive hive", toggle),
        (
            "software startup restore-execute --hive hive",
            json!({"version":1,"entry_id":"fixture",
            "post_change_approval_identity_sha256":"1".repeat(64)}),
        ),
        (
            "software leftovers execute --inventory inventory",
            leftover_plan(),
        ),
        (
            "software leftovers registry-execute --key DevSweepResidue --backup backup",
            json!({"version":1,"key_name":"DevSweepResidue","before_sha256":digest}),
        ),
        (
            "software leftovers registry-restore-execute --key DevSweepResidue --backup backup",
            json!({"version":1,"key_name":"DevSweepResidue","backup_sha256":digest,"post_change_sha256":digest}),
        ),
        ("optimize run", json!(plan_operation("dns.flush").unwrap())),
        (
            "optimize run",
            json!(
                MaintenancePlanV2::new(&["maintenance.clock_probe".into(), "dns.flush".into()])
                    .unwrap()
            ),
        ),
        (
            "status process terminate",
            json!(
                devsweep_core::status::bind_process_termination_plan(42, 1000, "fixture.exe")
                    .unwrap()
            ),
        ),
    ] {
        fs::write(&plan, b"{").unwrap();
        let out = action(args)
            .args(["--output", "existing"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert!(
            !String::from_utf8_lossy(&out.stderr).contains("output_exists"),
            "{args}"
        );
        fs::write(&plan, serde_json::to_vec(&document).unwrap()).unwrap();
        refused_outputs(home, || action(args));
        assert!(!home.join("DevSweep/audit").exists(), "{args}");
        assert_eq!(fs::read(&key).unwrap(), b"before");
        assert_eq!(fs::read(home.join("hive")).unwrap(), b"fixture");
        assert!(!home.join("backup").exists());
        assert!(!home.join(".devsweep-recovery").exists());
    }
}

#[cfg(unix)]
#[test]
fn dangling_destinations_and_uninspectable_parents_do_not_create_a_store() {
    use std::os::unix::fs::symlink;
    let dir = isolated();
    let home = dir.path();
    symlink("missing", home.join("dangling")).unwrap();
    symlink("loop", home.join("loop")).unwrap();
    for (path, code) in [
        ("dangling", "output_exists"),
        ("loop/out", "output_open_failed"),
    ] {
        let out = cli(home)
            .args(["clean", "roots", "add", "--confirm", "--path"])
            .arg(home)
            .args(["--output", path])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(6));
        assert!(String::from_utf8_lossy(&out.stderr).contains(code));
        assert!(
            !home
                .join("DevSweep/settings/clean-scan-roots-v1.json")
                .exists()
        );
    }
}

#[cfg(windows)]
#[test]
fn analyze_result_cannot_move_with_a_selected_directory() {
    let dir = isolated();
    let home = dir.path();
    let root = home.join("root");
    let source = root.join("docs");
    fs::create_dir_all(&source).unwrap();
    let node = |id, parent: Option<u32>, name, count| {
        json!({
            "id":id, "parent_id":parent, "kind":"directory", "name":name,
            "bytes":0, "immediate_count":count, "recursive_count":count,
            "evidence":"complete", "warnings":[], "mtime_ms":1
        })
    };
    // Deliberately unbound: even a preflight regression cannot reach a move
    // or discover live providers through a successful identity check.
    let plan = json!({
        "version":2, "operation_id":"test", "selected_node_ids":[1],
        "root_identity_sha256":"0".repeat(64),
        "selected_bindings":[{"node_id":1,"kind":"directory","mtime_ms":1,
            "identity_sha256":"0".repeat(64)}],
        "snapshot":{
            "version":1, "warnings":[], "completeness":"complete","accounted_owned_bytes":0,
            "root":{"input":root, "volume":"unknown",
                "normalized":devsweep_core::filesystem::project_root_key(&root).unwrap()},
            "nodes":[node(0, None, "root", 1), node(1, Some(0), "docs", 0)]
        }
    });
    fs::write(home.join("plan"), plan.to_string()).unwrap();
    let execute = || unconfirmed_digest_action(home, "analyze trash-execute");
    refuses_action_file(&mut execute(), &source.join("receipt"));
    let sibling = execute()
        .arg("--output")
        .arg(root.join("receipt"))
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&sibling.stderr).contains("identity_unavailable"));
    assert!(source.is_dir());
    assert!(!home.join("DevSweep/audit").exists());
}

#[cfg(windows)]
#[test]
fn analyze_rejects_unavailable_channels_before_trash_or_explorer() {
    use devsweep_core::analysis::{analyze_path, plan_analyze_trash};
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let root = home.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("keep"), b"example").unwrap();
    let observed = analyze_path(&root, None, None).unwrap();
    let snapshot = observed.snapshot();
    let node = snapshot.nodes.iter().find(|n| n.name == "keep").unwrap();
    let plan = plan_analyze_trash(snapshot, &[node.id]).unwrap();
    fs::write(home.join("plan"), serde_json::to_vec(&plan).unwrap()).unwrap();
    fs::write(home.join("snapshot"), serde_json::to_vec(snapshot).unwrap()).unwrap();
    let digest = format!("sha256:{}", "0".repeat(64));
    for args in [
        vec![
            "analyze",
            "trash-execute",
            "--plan",
            "plan",
            "--confirm",
            "--preview-digest",
            &digest,
        ],
        // A nonexistent node cannot launch Explorer even on regression.
        vec![
            "analyze",
            "reveal",
            "--snapshot",
            "snapshot",
            "--node",
            "4294967295",
        ],
    ] {
        refused_outputs(home, || {
            let mut cmd = cli(home);
            cmd.args(&args);
            cmd
        });
        assert_eq!(fs::read(root.join("keep")).unwrap(), b"example");
        assert!(!home.join("DevSweep/audit").exists());
    }
    let audit = home.join("DevSweep/audit/v1");
    fs::create_dir_all(&audit).unwrap();
    for name in ["clean.jsonl", "clean.lock"] {
        refuses_action_file(
            &mut unconfirmed_digest_action(home, "analyze trash-execute"),
            &audit.join(name),
        );
    }
    assert!(audit.read_dir().unwrap().next().is_none());
    assert_eq!(fs::read(root.join("keep")).unwrap(), b"example");
}

// Alter the channel only *after* the recording backend has released the lease.
// No scheduling assumptions or real power API are involved.
struct OnStop {
    records: RecordingKeepAwakeAudit,
    on_terminal: Option<Box<dyn FnOnce() -> Result<(), KeepAwakeError> + Send>>,
}

impl KeepAwakeAudit for OnStop {
    fn append(&mut self, record: StatusActionAuditRecordV1) -> Result<(), KeepAwakeError> {
        if record.action == StatusActionAuditAction::Stop
            && record.status_code == StatusActionAuditCode::Succeeded
        {
            self.on_terminal.take().unwrap()()?;
        }
        self.records.append(record)
    }
}

#[test]
fn invalid_keep_awake_inputs_take_precedence_over_a_closed_pipe() {
    let temp = isolated();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = listener.local_addr().unwrap().to_string();
    let stop = |endpoint, token, owner| {
        [
            "stop",
            "--endpoint",
            endpoint,
            "--token",
            token,
            "--owner",
            owner,
        ]
    };
    let run = [
        "run",
        "--owner",
        "invalid owner",
        "--duration-ms",
        "1000",
        "--confirm",
    ];
    for (args, code) in [
        (stop("bad", "t", "o").as_slice(), "invalid_endpoint"),
        (stop(&endpoint, "bad token", "o").as_slice(), "invalid_plan"),
        (stop(&endpoint, "t", "bad owner").as_slice(), "invalid_plan"),
        (run.as_slice(), "invalid_plan"),
    ] {
        for format in ["human", "json"] {
            let out = cli(temp.path())
                .args(["status", "keep-awake"])
                .args(args)
                .args(["--format", format])
                .stdout(closed_pipe())
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
            if format == "human" {
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains(code),
                    "{out:?}"
                );
            }
        }
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert!(!temp.path().join("DevSweep/audit").exists());
}

#[test]
fn stop_is_not_sent_if_the_channel_is_known_closed() {
    let temp = tempfile::tempdir().unwrap();
    let (backend, calls) = RecordingBackend::pair();
    let audit = RecordingKeepAwakeAudit::default();
    let service = KeepAwakeService::new_with_audit(
        Arc::new(FakeClock::new()),
        Box::new(backend),
        true,
        Box::new(audit.clone()),
    );
    let session =
        KeepAwakeSession::open(service, "fixture", Duration::from_secs(30), true).unwrap();
    let stop = || {
        let mut cmd = cli(temp.path());
        cmd.args([
            "status",
            "keep-awake",
            "stop",
            "--owner",
            "fixture",
            "--endpoint",
            session.endpoint(),
            "--token",
            session.token(),
        ]);
        cmd
    };
    refused_outputs(temp.path(), stop);
    assert_eq!(session.status().unwrap().state, "active");
    assert_eq!(calls.lock().unwrap().len(), 1);
    assert_eq!(audit.0.lock().unwrap().len(), 2);
    let out = stop()
        .args(["--format", "json", "--output", "new"])
        .stdout(closed_pipe())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(session.status().unwrap().state, "stopped");
    assert_eq!(calls.lock().unwrap().len(), 2);
    assert_eq!(audit.0.lock().unwrap().len(), 4);
}

#[test]
fn late_pipe_close_preserves_success_or_unknown_and_a_file_race_never_replays_stop() {
    for format in ["json", "human"] {
        for (race, lost_audit, exit) in [(false, false, 0), (false, true, 6), (true, false, 6)] {
            let temp = tempfile::tempdir().unwrap();
            let output = temp.path().join("result");
            let competitor = output.clone();
            let (reader, writer) = io::pipe().unwrap();
            let (backend, calls) = RecordingBackend::pair();
            let records = RecordingKeepAwakeAudit::default();
            let audit = OnStop {
                records: records.clone(),
                on_terminal: Some(Box::new(move || {
                    drop(reader);
                    if race {
                        fs::File::create_new(&competitor).unwrap();
                        fs::write(competitor, b"competitor").unwrap();
                    }
                    if lost_audit {
                        return Err(KeepAwakeError::AuditFailed {
                            after_dispatch: true,
                            message: "terminal unavailable".into(),
                        });
                    }
                    Ok(())
                })),
            };
            let service = KeepAwakeService::new_with_audit(
                Arc::new(FakeClock::new()),
                Box::new(backend),
                true,
                Box::new(audit),
            );
            let session =
                KeepAwakeSession::open(service, "fixture", Duration::from_secs(30), true).unwrap();
            let mut cmd = cli(temp.path());
            cmd.args([
                "status",
                "keep-awake",
                "stop",
                "--owner",
                "fixture",
                "--endpoint",
                session.endpoint(),
                "--token",
                session.token(),
                "--format",
                format,
            ]);
            if race {
                cmd.arg("--output").arg(&output);
            }
            let out = cmd.stdout(writer).output().unwrap();
            assert_eq!(
                out.status.code(),
                Some(exit),
                "{format} race={race} lost_audit={lost_audit}: {out:?}"
            );
            assert!(matches!(
                calls.lock().unwrap().as_slice(),
                [BackendCall::Acquire(_), BackendCall::Release(_)]
            ));
            let journal = records.0.lock().unwrap();
            assert_eq!(journal.len(), if lost_audit { 3 } else { 4 });
            assert_eq!(
                journal[2].status_code,
                StatusActionAuditCode::DispatchStarted
            );
            if !lost_audit {
                assert_eq!(journal[3].status_code, StatusActionAuditCode::Succeeded);
            }
            if race {
                assert!(String::from_utf8_lossy(&out.stderr).contains("output_exists"));
                assert_eq!(fs::read(&output).unwrap(), b"competitor");
            }
        }
    }
}
