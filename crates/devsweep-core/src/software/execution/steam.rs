//! A verified client receives one numeric URI. Its lifetime is independent of ours.
use super::*;
use crate::software::{SoftwareIdentity, steam::app_id};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SteamProof {
    pub game: String,
    pub client: String,
}

pub(super) trait SteamClient {
    fn digest(&self) -> &str;
    fn spawn(&self, uri: &str) -> Result<(), ()>;
}
pub(super) trait SteamHost: Send + Sync {
    fn bind(&self) -> Option<Box<dyn SteamClient>>;
    fn query(&self, identity: &SoftwareIdentity, game: &str) -> SoftwareInstalledState;
    fn wait(&self, duration: Duration) {
        std::thread::sleep(duration)
    }
}

#[derive(Default)]
pub(super) struct SystemSteam;
#[cfg(windows)]
impl SteamClient for crate::software::file_authority::BoundFile {
    fn digest(&self) -> &str {
        &self.digest
    }
    fn spawn(&self, uri: &str) -> Result<(), ()> {
        std::process::Command::new(&self.path)
            .arg(uri)
            .spawn()
            .map(drop)
            .map_err(|_| ())
    }
}
impl SteamHost for SystemSteam {
    fn bind(&self) -> Option<Box<dyn SteamClient>> {
        #[cfg(windows)]
        {
            crate::software::steam::windows::bound_client()
                .ok()
                .map(|f| Box::new(f) as _)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
    fn query(&self, identity: &SoftwareIdentity, game: &str) -> SoftwareInstalledState {
        #[cfg(windows)]
        {
            crate::software::steam::windows::query(identity, game)
        }
        #[cfg(not(windows))]
        {
            let _ = (identity, game);
            SoftwareInstalledState::Unavailable
        }
    }
}

pub(super) fn launch(
    host: &dyn SteamHost,
    action: &ValidatedSoftwareAction,
    proof: &SteamProof,
    cancel: Option<&Arc<FlagCancelObserver>>,
) -> AdapterEvidence {
    let refusal = AdapterEvidence::failure(SoftwareAuditErrorCode::AdapterDispatchFailed);
    let Some(app) = app_id(&action.identity) else {
        return refusal;
    };
    let Some(client) = host.bind() else {
        return refusal;
    };
    if client.digest() != proof.client
        || host.query(&action.identity, &proof.game) != SoftwareInstalledState::Present
        || cancel.is_some_and(|flag| flag.is_cancel_requested())
    {
        return refusal;
    }
    match client.spawn(&format!("steam://uninstall/{app}")) {
        Ok(()) => AdapterEvidence::success(),
        Err(()) => refusal,
    }
}

pub(super) fn observe(
    host: &dyn SteamHost,
    identity: &SoftwareIdentity,
    game: &str,
    wait: bool,
    cancel: Option<&Arc<FlagCancelObserver>>,
) -> RequeryObservation {
    const INTERVAL: Duration = Duration::from_secs(2);
    const TIMEOUT: Duration = Duration::from_secs(600);
    let started = Instant::now();
    let mut state = SoftwareInstalledState::Unavailable;
    for _ in 0..if wait { 300 } else { 1 } {
        if wait && !cancel.is_some_and(|flag| flag.is_cancel_requested()) {
            host.wait(INTERVAL.min(TIMEOUT.saturating_sub(started.elapsed())));
        }
        state = host.query(identity, game);
        if state != SoftwareInstalledState::Present
            || cancel.is_some_and(|flag| flag.is_cancel_requested())
            || started.elapsed() >= TIMEOUT
        {
            break;
        }
    }
    RequeryObservation {
        state,
        error_code: match state {
            SoftwareInstalledState::Conflicting => Some(SoftwareAuditErrorCode::RequeryConflicting),
            SoftwareInstalledState::Unavailable => Some(SoftwareAuditErrorCode::RequeryUnavailable),
            _ => None,
        },
    }
}

pub(in crate::software) fn classify(
    adapter: AdapterEvidence,
    state: SoftwareInstalledState,
) -> SoftwareExecutionOutcome {
    use SoftwareExecutionOutcome as Outcome;
    if adapter.outcome == AdapterOutcome::Failure {
        return Outcome::Failed;
    }
    match state {
        SoftwareInstalledState::Absent => Outcome::Removed,
        SoftwareInstalledState::Present => Outcome::StillPresent,
        _ => Outcome::UnknownAfterDispatch,
    }
}
