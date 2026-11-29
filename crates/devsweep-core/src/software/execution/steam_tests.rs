//! Exercise the normal saved plan, journal and restart boundary without launching Steam.
use super::*;
use SoftwareExecutionOutcome as Outcome;
use SoftwareInstalledState as State;

struct Client {
    digest: String,
    launches: Arc<Mutex<Vec<String>>>,
    audit: PathBuf,
}
impl steam::SteamClient for Client {
    fn digest(&self) -> &str {
        &self.digest
    }
    fn spawn(&self, uri: &str) -> Result<(), ()> {
        assert!(
            fs::read_to_string(&self.audit)
                .unwrap()
                .lines()
                .last()
                .unwrap()
                .contains("dispatch_started")
        );
        self.launches.lock().unwrap().push(uri.into());
        Ok(())
    }
}
struct Host {
    client: Option<String>,
    identity: SoftwareIdentity,
    launches: Arc<Mutex<Vec<String>>>,
    audit: PathBuf,
    states: Mutex<VecDeque<State>>,
    last: State,
    waits: AtomicUsize,
    cancel: Option<Arc<FlagCancelObserver>>,
}
impl steam::SteamHost for Host {
    fn bind(&self) -> Option<Box<dyn steam::SteamClient>> {
        Some(Box::new(Client {
            digest: self.client.clone()?,
            launches: self.launches.clone(),
            audit: self.audit.clone(),
        }))
    }
    fn query(&self, identity: &SoftwareIdentity, game: &str) -> State {
        assert_eq!(identity, &self.identity);
        assert!(game.starts_with("sha256:"));
        self.states.lock().unwrap().pop_front().unwrap_or(self.last)
    }
    fn wait(&self, duration: Duration) {
        assert_eq!(duration, Duration::from_secs(2));
        self.waits.fetch_add(1, Ordering::SeqCst);
        if let Some(cancel) = &self.cancel {
            cancel.request_cancel()
        }
    }
}
struct Scene {
    _dir: TempDir,
    executor: SoftwareExecutor,
    host: Arc<Host>,
    plan: SoftwareSelectionPlanV1,
    digest: String,
    msix_calls: Arc<AtomicUsize>,
}
impl Scene {
    fn new(
        client: Option<char>,
        states: &[State],
        cancel: Option<Arc<FlagCancelObserver>>,
    ) -> Self {
        let dir = TempDir::new().unwrap();
        let audit = dir.path().join("software.jsonl");
        let identity = SoftwareIdentity::Arp {
            hive: RegistryHive::CurrentUser,
            view: RegistryView::Registry32,
            subkey: "Steam App 00042".into(),
        };
        let mut inventory = fixture_inventory();
        let mut game = entry(identity.clone());
        game.eligibility.reason = SoftwareEligibilityReason::EligibleSteamGame;
        game.steam_client_digest = Some(format!("sha256:{}", "a".repeat(64)));
        inventory.entries = vec![game];
        refresh_fingerprint(&mut inventory);
        let (plan, digest) = plan_and_digest(&inventory);
        let (mut executor, msix_calls, _) = test_executor_with_inventory(
            audit.clone(),
            AdapterEvidence::success(),
            State::Absent,
            inventory,
        );
        let host = Arc::new(Host {
            client: client.map(|c| format!("sha256:{}", c.to_string().repeat(64))),
            identity,
            launches: Arc::default(),
            audit,
            states: Mutex::new(states.iter().copied().collect()),
            last: *states.last().unwrap(),
            waits: AtomicUsize::default(),
            cancel,
        });
        executor.steam = host.clone();
        Self {
            _dir: dir,
            executor,
            host,
            plan,
            digest,
            msix_calls,
        }
    }
    fn execute(&self) -> Result<SoftwareExecutionReportV1, SoftwareExecutionError> {
        execute_fixture(
            &self.executor,
            &self.plan,
            &self.digest,
            self.host.cancel.clone(),
        )
    }
}

#[test]
fn steam_exact_game_handoff_timeout_cancel_and_read_errors() {
    for (states, cancel, outcome, waits) in [
        (
            vec![State::Present, State::Absent],
            false,
            Outcome::Removed,
            1,
        ),
        (vec![State::Present], false, Outcome::StillPresent, 300),
        (vec![State::Present], true, Outcome::StillPresent, 1),
        (
            vec![State::Present, State::Unavailable],
            false,
            Outcome::UnknownAfterDispatch,
            1,
        ),
        (
            vec![State::Present, State::Conflicting],
            false,
            Outcome::UnknownAfterDispatch,
            1,
        ),
    ] {
        let scene = Scene::new(Some('a'), &states, cancel.then(Arc::default));
        let result = scene.execute().unwrap().outcomes.remove(0);
        assert_eq!(result.outcome, outcome);
        assert_eq!(scene.host.waits.load(Ordering::SeqCst), waits);
        assert_eq!(
            *scene.host.launches.lock().unwrap(),
            ["steam://uninstall/42"]
        );
        assert_eq!(scene.msix_calls.load(Ordering::SeqCst), 0);
        assert!(
            !SoftwareAuditJournal::open(&scene.host.audit)
                .unwrap()
                .uninstall_removed(&result.operation_id, &scene.host.identity)
        );
    }
}
#[test]
fn steam_replacement_missing_client_and_replaced_game_never_dispatch() {
    for (client, state) in [
        (Some('b'), State::Present),
        (None, State::Present),
        (Some('a'), State::Conflicting),
        (Some('a'), State::Absent),
    ] {
        let scene = Scene::new(client, &[state], None);
        assert_eq!(
            scene.execute().unwrap().outcomes[0].outcome,
            Outcome::Failed
        );
        assert!(scene.host.launches.lock().unwrap().is_empty());
        assert_eq!(scene.host.waits.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn steam_restart_recovers_exact_registration_and_resume_does_not_relaunch() {
    for (state, outcome) in [
        (State::Absent, Outcome::Removed),
        (State::Present, Outcome::StillPresent),
        (State::Unavailable, Outcome::UnknownAfterDispatch),
    ] {
        let mut scene = Scene::new(Some('a'), &[State::Present, state], None);
        scene.executor.crash_point = CrashPoint::AfterAdapterCompleted;
        assert!(matches!(
            scene.execute(),
            Err(SoftwareExecutionError::CrashInjected(_))
        ));
        scene.executor.crash_point = CrashPoint::None;
        assert_eq!(scene.execute().unwrap().outcomes[0].outcome, outcome);
        assert_eq!(scene.host.launches.lock().unwrap().len(), 1);
        assert_eq!(scene.host.waits.load(Ordering::SeqCst), 0);
        assert!(scene.executor.recover_startup().unwrap().is_empty());
    }
}
