use super::software::SoftwareServices;
use super::*;
use crate::tui::app::review::domains::{Choice, DomainRequest};
use devsweep_core::{
    ai::{AiClass, AiProvider},
    execution::TrashRunner,
    software::*,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

fn request(host: &mut ReviewHost, id: u64, req: DomainRequest) -> Result<ReviewOutput> {
    host.run(
        id,
        ReviewRequest::Domain(req),
        Locale::En,
        Arc::new(FlagCancelObserver::new()),
    )
}
fn prepare(
    host: &mut ReviewHost,
    id: u64,
    query: &ReviewOutput,
    inventory: Option<SoftwareInventoryV1>,
) -> Result<ReviewOutput> {
    request(
        host,
        id,
        DomainRequest::Prepare {
            choice: query.rows[0].choice.clone().unwrap(),
            inventory: inventory.map(Box::new),
        },
    )
}
fn confirm(host: &mut ReviewHost, id: u64, digest: &str) -> Result<ReviewOutput> {
    host.run(
        id + 1,
        ReviewRequest::Confirm {
            preview_id: id,
            digest: digest.into(),
        },
        Locale::En,
        Arc::new(FlagCancelObserver::new()),
    )
}
struct PrivateTrash(PathBuf);
impl TrashRunner for PrivateTrash {
    fn move_to_trash(&self, path: &Path) -> Result<()> {
        fs::rename(path, &self.0)?;
        Ok(())
    }
}

#[test]
fn ai_review_is_read_only_until_a_fresh_confirmation_and_restore_only_generates_a_plan() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("fixture-home");
    fs::create_dir_all(home.join("sessions")).unwrap();
    let path = home.join("sessions/inactive.json");
    let original = br#"{"id":"inactive","version":1,"active":false,"body":"fixture"}"#;
    fs::write(&path, original).unwrap();
    let recycle = temp.path().join("recycled");
    let mut host = ReviewHost::default();
    host.domains.ai_home = Some(home.clone());
    host.domains.trash = Box::new(PrivateTrash(recycle.clone()));
    let scan = || DomainRequest::Scan(AiProvider::Codex, AiClass::SessionArchive);
    let observed = request(&mut host, 1, scan()).unwrap();
    assert!(
        observed.digest.is_none()
            && observed
                .lines
                .iter()
                .any(|r| r.contains("sessions/inactive.json"))
    );
    let empty = request(&mut host, 2, DomainRequest::Bundles(AiProvider::Codex)).unwrap();
    assert!(empty.rows.is_empty() && !home.join(".devsweep-recovery").exists());
    let preview = prepare(&mut host, 3, &observed, None).unwrap();
    assert!(!recycle.exists());
    fs::write(
        &path,
        br#"{"id":"inactive","version":1,"active":false,"body":"changed"}"#,
    )
    .unwrap();
    assert!(confirm(&mut host, 3, preview.digest.as_ref().unwrap()).is_err());
    assert!(!recycle.exists() && !home.join(".devsweep-recovery").exists());
    fs::write(&path, original).unwrap();
    let observed = request(&mut host, 5, scan()).unwrap();
    let fresh = prepare(&mut host, 6, &observed, None).unwrap();
    let result = confirm(&mut host, 6, fresh.digest.as_ref().unwrap()).unwrap();
    assert!(result.lines[0].contains("succeeded") && fs::read(&recycle).unwrap() == original);
    assert!(!path.exists());
    let bundles = request(&mut host, 8, DomainRequest::Bundles(AiProvider::Codex)).unwrap();
    assert_eq!(bundles.rows.len(), 1);
    let restore = prepare(&mut host, 9, &bundles, None).unwrap();
    assert!(restore.lines.join("\n").contains("\"kind\": \"restore\""));
    assert!(restore.digest.is_none() && host.prepared.is_none());
    assert!(confirm(&mut host, 9, "unused").is_err() && !path.exists());
    host.domains.ai_home = Some(temp.path().join("missing-home"));
    assert!(request(&mut host, 11, scan()).is_err());
    assert!(request(&mut host, 12, DomainRequest::Bundles(AiProvider::Codex)).is_err());
}

struct FakeSoftware {
    hive: PathBuf,
    generation: Arc<std::sync::atomic::AtomicU64>,
    journal: Arc<Mutex<Vec<String>>>,
}
impl FakeSoftware {
    fn digest(&self) -> String {
        format!(
            "sha256:{:064x}",
            self.generation.load(std::sync::atomic::Ordering::SeqCst)
        )
    }
    fn record(&self, expected: &str, action: &str) -> Result<()> {
        ensure!(expected == self.digest(), "stale_confirmation");
        self.journal.lock().unwrap().push(action.into());
        Ok(())
    }
}

fn update_row() -> SoftwareUpdateRowV1 {
    SoftwareUpdateRowV1 {
        id: "Fixture.App".into(),
        name: "Fixture app".into(),
        name_truncated: false,
        installed_version: "1".into(),
        available_version: "2".into(),
        source: "winget".into(),
        matched_software_ids: vec![],
    }
}
fn startup_entry() -> SoftwareStartupEntryV1 {
    let loc = SoftwareStartupLocation::CurrentUserRun;
    SoftwareStartupEntryV1 {
        id: startup_fixture_entry_id(loc, "fixture"),
        location: loc,
        scope: SoftwareScope::CurrentUser,
        name: "fixture".into(),
        state: SoftwareStartupState::Enabled,
        toggle: SoftwareStartupToggle::Allowed,
    }
}
fn identity() -> SoftwareIdentity {
    SoftwareIdentity::Msix {
        package_full_name: "fixture_1.0_x64".into(),
    }
}
fn inventory() -> SoftwareInventoryV1 {
    SoftwareInventoryV1 {
        version: 1,
        observed_at_unix_ms: 1,
        sources: vec![],
        entries: vec![],
        fingerprint: "inventory-fixture".into(),
    }
}
fn candidate() -> SoftwareLeftoverCandidateV1 {
    SoftwareLeftoverCandidateV1 {
        id: "leftover-one".into(),
        path: "fixture-cache".into(),
        origin: SoftwareLeftoverOrigin::LocalAppData,
        certainty: SoftwareLeftoverCertainty::Uncertain,
        selected_by_default: false,
        size: SoftwareSizeEvidence::Unknown {
            reason_code: "not_measured".into(),
        },
    }
}
impl SoftwareServices for FakeSoftware {
    fn updates(&self, _: &Arc<FlagCancelObserver>) -> SoftwareUpdatesV1 {
        SoftwareUpdatesV1::Available {
            version: 1,
            observed_at_unix_ms: 1,
            rows: vec![update_row()],
        }
    }
    fn update_plan(&self, row: &SoftwareUpdateRowV1) -> Result<SoftwareUpdatePlanV1> {
        ensure!(row == &update_row(), "wrong package");
        Ok(SoftwareUpdatePlanV1 {
            version: 1,
            package_id: row.id.clone(),
            source: row.source.clone(),
            installed_version: row.installed_version.clone(),
            available_version: row.available_version.clone(),
            provider_fingerprint: "fixture-provider".into(),
        })
    }
    fn update_preview(&self, p: &SoftwareUpdatePlanV1) -> Result<SoftwareUpdatePreviewV1> {
        Ok(SoftwareUpdatePreviewV1 {
            version: 1,
            package_id: p.package_id.clone(),
            source: p.source.clone(),
            installed_version: p.installed_version.clone(),
            available_version: p.available_version.clone(),
            digest: self.digest(),
        })
    }
    fn update_execute(
        &self,
        p: &SoftwareUpdatePlanV1,
        d: &str,
        _: &FlagCancelObserver,
    ) -> Result<SoftwareUpdateReportV1> {
        self.record(d, &p.package_id)?;
        Ok(SoftwareUpdateReportV1 {
            version: 1,
            package_id: p.package_id.clone(),
            source: p.source.clone(),
            available_version: p.available_version.clone(),
            outcome: SoftwareUpdateOutcome::Updated,
            updated: true,
            operation_id: Some("audit-update".into()),
            error_code: None,
        })
    }
    fn startup(&self) -> SoftwareStartupListV1 {
        let mut blocked = startup_entry();
        blocked.name = "admin only".into();
        blocked.toggle = SoftwareStartupToggle::RequiresAdministrator;
        SoftwareStartupListV1 {
            version: 1,
            observed_at_unix_ms: 1,
            sources: vec![],
            entries: vec![startup_entry(), blocked],
        }
    }
    fn startup_plan(&self, id: &str, on: bool) -> Result<StartupTogglePlanV1> {
        Ok(plan_startup_hive(&self.hive, id, on)?)
    }
    fn startup_preview(&self, p: &StartupTogglePlanV1) -> Result<StartupTogglePreviewV1> {
        Ok(preview_startup_hive(&self.hive, p)?)
    }
    fn startup_execute(
        &self,
        p: &StartupTogglePlanV1,
        d: &str,
    ) -> Result<StartupToggleStrictReportV1> {
        let r = execute_startup_hive(&self.hive, p, d, true)?.toggle;
        self.journal.lock().unwrap().push(r.entry.name.clone());
        Ok(r)
    }
    fn leftovers(
        &self,
        _: &SoftwareInventoryV1,
        id: &str,
        _: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverPreviewV1> {
        Ok(SoftwareLeftoverPreviewV1 {
            version: 1,
            apps: vec![SoftwareLeftoverAppV1 {
                software_id: id.into(),
                identity: identity(),
                display_name: None,
                publisher: None,
                app_size: candidate().size,
                candidates: vec![candidate()],
                read_only: vec![],
            }],
        })
    }
    fn leftover_plan(
        &self,
        _: &SoftwareInventoryV1,
        s: &SoftwareLeftoverSelectionV1,
        _: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverPlanV1> {
        ensure!(
            s.software_id == "fixture"
                && s.uninstall_operation_id == "removed-1"
                && s.selected_candidate_ids == [candidate().id],
            "wrong uninstall receipt"
        );
        Ok(SoftwareLeftoverPlanV1 {
            version: 1,
            software_id: s.software_id.clone(),
            identity: identity(),
            display_name: None,
            publisher: None,
            uninstall_operation_id: s.uninstall_operation_id.clone(),
            selected_candidate_ids: s.selected_candidate_ids.clone(),
        })
    }
    fn leftover_preview(
        &self,
        _: &SoftwareInventoryV1,
        _: &SoftwareLeftoverPlanV1,
        _: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverStrictPreviewV1> {
        Ok(SoftwareLeftoverStrictPreviewV1 {
            version: 1,
            items: vec![candidate()],
            v1_digest: "v1".into(),
            digest: self.digest(),
            label_trust: SoftwareLeftoverLabelTrust::UntrustedHint,
        })
    }
    fn leftover_execute(
        &self,
        _: &SoftwareInventoryV1,
        p: &SoftwareLeftoverPlanV1,
        d: &str,
        _: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverStrictReportV1> {
        self.record(d, &p.uninstall_operation_id)?;
        Ok(SoftwareLeftoverStrictReportV1 {
            version: 1,
            operation_id: Some("audit-leftover".into()),
            outcome: SoftwareLeftoverStrictOutcome::Succeeded,
            error_code: None,
            outcomes: vec![],
            moved_known_bytes: 12,
            lower_bound: true,
        })
    }
}

#[test]
fn software_queries_are_read_only_and_each_confirm_uses_its_own_saved_plan() {
    let tmp = tempfile::tempdir().unwrap();
    let hive = tmp.path().join("startup.json");
    let data = StartupFixtureHiveV1 {
        version: 1,
        entries: vec![StartupFixtureEntryV1 {
            name: "fixture".into(),
            location: startup_entry().location,
            class: StartupFixtureClass::Ordinary,
            run_value: vec![3, 4],
            approval: None,
        }],
    };
    let before = serde_json::to_vec(&data).unwrap();
    fs::write(&hive, &before).unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let generation = Arc::new(std::sync::atomic::AtomicU64::new(1));
    let mut host = ReviewHost::default();
    host.domains.software = Box::new(FakeSoftware {
        hive: hive.clone(),
        generation: generation.clone(),
        journal: log.clone(),
    });
    let updates = request(&mut host, 1, DomainRequest::Updates).unwrap();
    let startup = request(&mut host, 2, DomainRequest::Startup).unwrap();
    let leftovers = request(
        &mut host,
        3,
        DomainRequest::Leftovers {
            inventory: Box::new(inventory()),
            software_id: "fixture".into(),
            operation: "removed-1".into(),
        },
    )
    .unwrap();
    assert!(updates.digest.is_none() && startup.digest.is_none() && leftovers.digest.is_none());
    assert!(startup.rows[1].choice.is_none() && log.lock().unwrap().is_empty());
    assert_eq!(fs::read(&hive).unwrap(), before);
    for (job, q, inv, audit) in [
        (4, &updates, None, "audit-update"),
        (8, &leftovers, Some(inventory()), "audit-leftover"),
    ] {
        let preview = prepare(&mut host, job, q, inv.clone()).unwrap();
        let count = log.lock().unwrap().len();
        generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert!(confirm(&mut host, job, preview.digest.as_ref().unwrap()).is_err());
        assert_eq!(log.lock().unwrap().len(), count);
        let fresh = prepare(&mut host, job + 2, q, inv).unwrap();
        let result = confirm(&mut host, job + 2, fresh.digest.as_ref().unwrap()).unwrap();
        assert!(result.lines.iter().any(|line| line.contains(audit)));
    }
    let preview = prepare(&mut host, 12, &startup, None).unwrap();
    let mut changed = data.clone();
    changed.entries[0].run_value.push(9);
    fs::write(&hive, serde_json::to_vec(&changed).unwrap()).unwrap();
    assert!(confirm(&mut host, 12, preview.digest.as_ref().unwrap()).is_err());
    assert_eq!(log.lock().unwrap().len(), 2);
    fs::write(&hive, &before).unwrap();
    let fresh = prepare(&mut host, 14, &startup, None).unwrap();
    let result = confirm(&mut host, 14, fresh.digest.as_ref().unwrap()).unwrap();
    assert!(result.lines.join(" ").contains("fixture"));
    assert_ne!(fs::read(&hive).unwrap(), before);
    assert_eq!(
        *log.lock().unwrap(),
        ["Fixture.App", "removed-1", "fixture"]
    );
    let bad = DomainRequest::Prepare {
        choice: Choice::Leftover {
            software_id: "fixture".into(),
            operation: "different-uninstall".into(),
            candidate: candidate().id,
        },
        inventory: Some(Box::new(inventory())),
    };
    assert!(request(&mut host, 16, bad).is_err());
    assert_eq!(log.lock().unwrap().len(), 3);
    let pending = prepare(&mut host, 17, &updates, None).unwrap();
    let Some((_, Prepared::Domain(domains::DomainPlan::Update(file)))) = &host.prepared else {
        panic!("saved update plan")
    };
    let path = file.path().to_owned();
    assert!(path.is_file());
    host.release().unwrap();
    assert!(!path.exists());
    assert!(confirm(&mut host, 17, pending.digest.as_ref().unwrap()).is_err());
    assert_eq!(log.lock().unwrap().len(), 3);
}

struct MissingSources;
impl SoftwareServices for MissingSources {
    fn updates(&self, _: &Arc<FlagCancelObserver>) -> SoftwareUpdatesV1 {
        SoftwareUpdatesV1::Unavailable {
            version: 1,
            observed_at_unix_ms: 1,
            reason_code: SoftwareUpdatesReason::ProviderUnsupported,
        }
    }
    fn startup(&self) -> SoftwareStartupListV1 {
        SoftwareStartupListV1 {
            version: 1,
            observed_at_unix_ms: 1,
            entries: vec![],
            sources: vec![SoftwareStartupSourceV1 {
                location: SoftwareStartupLocation::CurrentUserRun,
                state: SoftwareSourceState::Permission,
                reason_code: Some("access_denied".into()),
            }],
        }
    }
    fn leftovers(
        &self,
        _: &SoftwareInventoryV1,
        _: &str,
        _: &Arc<FlagCancelObserver>,
    ) -> Result<SoftwareLeftoverPreviewV1> {
        anyhow::bail!("uninstall_proof_unavailable")
    }
}
#[test]
fn unavailable_queries_never_leave_a_plan_or_a_confirmable_row() {
    let mut host = ReviewHost::default();
    host.domains.software = Box::new(MissingSources);
    for (id, req, word) in [
        (1, DomainRequest::Updates, "provider_unsupported"),
        (2, DomainRequest::Startup, "access_denied"),
    ] {
        let output = request(&mut host, id, req).unwrap();
        assert!(
            output.rows.is_empty()
                && output.digest.is_none()
                && output.lines.join(" ").contains(word)
        );
        assert!(host.prepared.is_none());
    }
    assert!(
        request(
            &mut host,
            3,
            DomainRequest::Leftovers {
                inventory: Box::new(inventory()),
                software_id: "fixture".into(),
                operation: "unknown".into()
            }
        )
        .is_err()
    );
    assert!(host.prepared.is_none());
}

#[test]
fn a_selected_software_row_needs_a_preview_and_a_second_explicit_key() {
    use crate::tui::{
        app::{App, Effect, UiEvent, WorkerEvent},
        shell::{ModeId, ShellComposition},
        test_support::{key, render_text_with_size},
    };
    use crossterm::event::KeyCode;
    for locale in [Locale::En, Locale::ZhCn] {
        let log = Arc::new(Mutex::new(Vec::new()));
        let tmp = tempfile::tempdir().unwrap();
        let mut host = ReviewHost::default();
        host.domains.software = Box::new(FakeSoftware {
            hive: tmp.path().join("unused"),
            generation: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            journal: log.clone(),
        });
        let mut app = App::with_shell(ShellComposition::for_locale(locale).unwrap());
        app.shell.activate(ModeId::Software);
        app.update(key(KeyCode::F(2)));
        for ch in ['u', 'p', 'Y'] {
            assert!(app.update(key(KeyCode::Enter)).is_empty());
            let effects = app.update(key(KeyCode::Char(ch)));
            let [
                Effect::Review {
                    job_id,
                    request,
                    locale,
                },
            ] = effects.as_slice()
            else {
                panic!("a single worker for {ch}")
            };
            let before = log.lock().unwrap().len();
            assert_eq!(before, 0);
            let result = host
                .run(
                    *job_id,
                    request.clone(),
                    *locale,
                    Arc::new(FlagCancelObserver::new()),
                )
                .unwrap();
            app.update(UiEvent::Worker(WorkerEvent::ReviewFinished {
                job_id: *job_id,
                output: Ok(result),
            }));
            if ch != 'Y' {
                assert!(log.lock().unwrap().is_empty());
            }
            let screen = render_text_with_size(&app, 48, 19);
            if ch == 'u' {
                assert!(
                    screen.contains("Fixture.App") && app.review.output.digest.is_none(),
                    "{screen}"
                );
            }
            if ch == 'p' {
                assert!(
                    app.review.output.digest.is_some() && screen.contains("Y"),
                    "{screen}"
                );
            }
        }
        assert_eq!(*log.lock().unwrap(), ["Fixture.App"]);
        assert!(app.update(key(KeyCode::Char('Y'))).is_empty());
    }
}
