//! Test-only replacement for the live input, not for session publication.
use super::*;
use crate::status_panel::TrendMetric;
use devsweep_core::status::AvailabilityV1;

pub(super) struct Replay {
    pub(super) sample: StatusSnapshotV1,
    ticking: bool,
    end: bool,
    tick: usize,
    polls: usize,
    deliveries: usize,
    changes: usize,
    main_updates: usize,
    tray_only_updates: usize,
}

impl Replay {
    fn advance(&mut self) {
        self.tick += 1;
        self.sample.sampled_at_unix_ms += 1000;
        self.sample.snapshot_id = format!("fixture-{}", self.tick);
        if let AvailabilityV1::Available {
            value,
            sampled_at_unix_ms,
            ..
        } = &mut self.sample.cpu
        {
            *sampled_at_unix_ms = self.sample.sampled_at_unix_ms;
            value.system_utilization_basis_points = [9100, 1250, 3000, 7250][(self.tick - 1) % 4];
        }
    }

    pub(super) fn record(&mut self, refresh: StatusRefresh) {
        match refresh {
            StatusRefresh::Main => self.main_updates += 1,
            StatusRefresh::Tray => self.tray_only_updates += 1,
            StatusRefresh::None => {}
        }
    }
}

impl Session {
    pub(crate) fn install_status_replay(&mut self, sample: StatusSnapshotV1, ticking: bool) {
        assert!(!self.background_jobs && !self.status_subscribed);
        self.status_fixture = Some(Replay {
            sample,
            ticking,
            end: false,
            tick: 0,
            polls: 0,
            deliveries: 0,
            changes: 0,
            main_updates: 0,
            tray_only_updates: 0,
        });
    }

    pub(crate) fn status_replay_step(&mut self) {
        self.status_fixture
            .as_mut()
            .expect("synthetic session")
            .advance();
    }

    #[cfg(windows)]
    pub(crate) fn status_replay_tick(&mut self, ticking: bool) {
        self.status_fixture
            .as_mut()
            .expect("synthetic session")
            .ticking = ticking;
    }

    pub(crate) fn status_replay_end(&mut self) {
        self.status_fixture.as_mut().expect("synthetic session").end = true;
    }

    pub(super) fn poll_replay(&mut self) -> bool {
        let replay = self.status_fixture.as_mut().expect("synthetic session");
        replay.polls += 1;
        if std::mem::take(&mut replay.end) {
            self.status_ended();
            return true;
        }
        // A changing source publishes once per four 250 ms polls. The frozen
        // source deliberately replays the identical observation on every poll.
        if replay.ticking && replay.polls > 1 {
            if !(replay.polls - 1).is_multiple_of(4) && self.status_received {
                return false;
            }
            replay.advance();
        }
        replay.deliveries += 1;
        let sample = replay.sample.clone();
        let changed = self.status_receive_live(sample);
        if changed {
            self.status_fixture.as_mut().unwrap().changes += 1;
        }
        changed
    }

    pub(crate) fn status_replay_report(&self) {
        let Some(replay) = &self.status_fixture else {
            return;
        };
        let trend = self
            .status_trends()
            .map(|trends| trends.get(TrendMetric::Cpu));
        let cpu = |sample: &StatusSnapshotV1| TrendMetric::Cpu.reading(sample);
        println!(
            "tray-stats starts={} stops={} active={} paused={} main_visible={} wakes={} samples={} changes={} main_updates={} tray_only_updates={} trend_count={} peak={:?} main_cpu={:?} latest_cpu={:?}",
            self.status_subscription_starts(),
            self.status_subscription_stops(),
            self.status_subscribed,
            self.status_paused(),
            self.status_main_visible(),
            replay.polls,
            replay.deliveries,
            replay.changes,
            replay.main_updates,
            replay.tray_only_updates,
            trend.map_or(0, |t| t.len()),
            trend.and_then(|t| t.peak()),
            self.status_main_snapshot().and_then(cpu),
            self.status_snapshot().and_then(cpu)
        );
    }
}
