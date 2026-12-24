//! Interactive Clean receipts use the production page, worker and confirmation ticket,
//! with a fresh project report, no persisted state and a counting executor only.
use super::*;
use crate::preferences::DesktopTheme;
use std::sync::mpsc;

#[derive(Clone)]
pub(super) struct Receipt {
    calls: mpsc::Sender<Vec<String>>,
    hold: bool,
}

#[test]
fn clean_receipt_isolates_navigation_shortcuts_and_dispatch() {
    let mut session = Session::unbacked();
    let (calls, recorded) = mpsc::channel();
    session.clean_receipt = Some(Receipt { calls, hold: false });
    session.apply_key(NavKey::Right);
    session.show_mode(Mode::Status);
    session.toggle_menu();
    session.open_menu_item(0);
    session.open_settings();
    session.clean_choose_scope(CleanScope::Global);
    assert_eq!(session.clean.selected_scope(), CleanScope::Project);
    assert!(!session.clean_ai_open());
    assert_eq!(session.shell().mode(), Mode::Clean);
    assert_eq!(session.shell().surface(), Surface::Mode);
    assert!(!session.shell().menu_open());
    assert!(!session.request_project_rows());
    assert!(!session.clean_confirm_execute());
    assert!(recorded.try_recv().is_err());
}

impl Receipt {
    pub(super) fn execute(
        &self,
        start: CleanExecutionStart,
        cancel: &FlagCancelObserver,
    ) -> CleanExecutePayload {
        use devsweep_core::execution::{
            ActionKind, CapacityEstimate, ExecutionReport, OutcomeStatus, TargetOutcome,
        };
        let plan = devsweep_core::plan::validate_plan(&start.saved_plan).unwrap();
        let digest = devsweep_core::execution::confirmation_digest(&plan, &start.selected).unwrap();
        assert_eq!(format!("sha256:{}", digest.as_str()), start.digest);
        assert!(
            start
                .saved_plan
                .targets
                .iter()
                .map(|target| &target.id)
                .eq(start.selected.iter())
        );
        self.calls
            .send(
                start
                    .selected
                    .iter()
                    .map(|id| id.as_str().to_string())
                    .collect(),
            )
            .unwrap();
        if self.hold {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
            while !cancel.is_cancel_requested() && std::time::Instant::now() < deadline {
                std::thread::park_timeout(std::time::Duration::from_millis(50));
            }
        }
        let canceled = cancel.is_cancel_requested();
        let count = start.selected.len();
        let outcomes = start
            .selected
            .into_iter()
            .map(|target_id| TargetOutcome {
                target_id,
                action: ActionKind::MoveToTrash,
                status: if canceled {
                    OutcomeStatus::canceled_before_start()
                } else {
                    OutcomeStatus::Skipped {
                        reason: "Synthetic: counting only / 演练只计数，未移动文件".into(),
                    }
                },
                estimated_recoverable: CapacityEstimate::Unknown,
            })
            .collect();
        CleanExecutePayload {
            report: Some(ExecutionReport {
                dry_run: true,
                selected: count,
                attempted: 0,
                succeeded: 0,
                failed: 0,
                skipped: count,
                failures: Vec::new(),
                outcomes,
                notes: Vec::new(),
                estimated_recoverable: Default::default(),
                confirmation_digest: digest,
                audit_log: None,
            }),
            failure: None,
            canceled,
        }
    }
}

struct Projects(PathBuf);

impl Drop for Projects {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn fixture(hold: bool) -> (Projects, Session, mpsc::Receiver<Vec<String>>) {
    let temp = std::env::temp_dir().join(format!("devsweep-clean-review-{}", std::process::id()));
    std::fs::create_dir(&temp).unwrap();
    let projects = Projects(temp);
    let mut roots = Vec::new();
    for group in ["first", "second"] {
        let root = projects
            .0
            .join(group)
            .join("workspace-long-component-for-keyboard-review")
            .join("api");
        std::fs::create_dir_all(root.join(".pytest_cache")).unwrap();
        std::fs::write(root.join("pyproject.toml"), "[project]\nname = 'demo'\n").unwrap();
        for i in 0..26 {
            let path = root.join(format!("pkg{i:02}/__pycache__"));
            std::fs::create_dir_all(&path).unwrap();
            if i == 0 {
                std::fs::write(path.join("stub.pyc"), b"review").unwrap();
            }
        }
        roots.push(root);
    }
    let mut session = Session::unbacked();
    let (calls, recorded) = mpsc::channel();
    session.clean_receipt = Some(Receipt { calls, hold });
    session.shell.set_scan_roots(
        roots
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
    );
    let options =
        crate::clean_workbench::clean_scan_options(CleanScope::Project, false, roots).unwrap();
    let payload = scan_clean_rows(&options, &Arc::new(FlagCancelObserver::new()), &mut |_| {});
    session.clean.on_scan_started(CleanScope::Project);
    session.accept_clean_scan(payload);
    assert_eq!(session.shell.review(Mode::Clean), Review::Valid);
    assert!(session.clean.by_project());
    assert!(session.clean.rows().len() > 48);
    assert_eq!(session.clean.selected_count(), 0);
    (projects, session, recorded)
}

#[test]
fn clean_receipt_counts_only_a_confirmed_real_project_selection() {
    let (_projects, mut session, recorded) = fixture(false);
    session.clean_begin_review();
    session.clean_select_matching();
    let ids: Vec<_> = session
        .clean
        .rows()
        .iter()
        .filter(|row| session.clean.is_selected(&row.id))
        .map(|row| row.id.clone())
        .collect();
    assert!(ids.len() > 48);
    assert!(session.clean_preview_selection());
    let wait = |session: &mut Session| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while session.clean.validating().is_some() || session.shell.operation_id().is_some() {
            session.drain_mail();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    };
    wait(&mut session);
    assert!(recorded.try_recv().is_err());
    let ticket = session.confirmation().expect("current reviewed selection");
    session.clean_show_selected(false);
    assert!(session.confirmation().is_none());
    assert!(!session.clean_confirm_execute());
    session.clean_show_selected(true);
    assert_eq!(session.confirmation(), Some(ticket));
    assert!(session.clean_confirm_execute());
    assert!(!session.clean_confirm_execute());
    wait(&mut session);
    assert_eq!(recorded.try_recv().unwrap(), ids);
    assert!(recorded.try_recv().is_err());
    let results = session.clean.execution().unwrap();
    assert_eq!(results.moved_count, 0);
    assert_eq!(results.skipped, ids.len());
    assert!(
        session
            .clean
            .rows()
            .iter()
            .filter_map(|row| row.path.as_ref())
            .all(|path| PathBuf::from(path).exists())
    );
}

#[test]
#[ignore = "interactive isolated Clean window with a counting executor"]
fn native_project_clean_receipt() {
    let scene = std::env::var("DEVSWEEP_CLEAN_RECEIPT").unwrap();
    let parts: Vec<_> = scene.split(':').collect();
    let [language, theme, scale, state, expected] = parts.as_slice() else {
        panic!("en|zh:light|dark:100|110|125:overview|review|hold:0|1");
    };
    assert!(matches!(*expected, "0" | "1"));
    assert!(matches!(*scale, "100" | "110" | "125"));
    assert!(matches!(*state, "overview" | "review" | "hold"));
    let (_projects, mut session, calls) = fixture(*state == "hold");
    session.set_locale(match *language {
        "en" => Locale::En,
        "zh" => Locale::ZhCn,
        _ => panic!("invalid locale"),
    });
    session.set_theme(match *theme {
        "light" => DesktopTheme::Light,
        "dark" => DesktopTheme::Dark,
        _ => panic!("invalid theme"),
    });
    session.set_text_scale(scale.parse().unwrap());
    if *state != "overview" {
        session.clean_begin_review();
    }
    crate::view::run(session);
    let calls: Vec<_> = calls.try_iter().collect();
    eprintln!(
        "Clean counting executor calls={} IDs={calls:?}",
        calls.len()
    );
    assert_eq!(calls.len(), expected.parse::<usize>().unwrap());
}
