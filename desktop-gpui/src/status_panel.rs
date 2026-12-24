//! Shared Status main-panel and tray subscription.
//!
//! One running sampler bit. Main and tray visibility share it. This module
//! projects `AvailabilityV1` into panel text and keeps the last
//! [`TREND_CAPACITY`] live readings per trend. It does not open a sensor API.
//! A displayed PID is presentation only and is not termination authority.

use std::collections::VecDeque;
use std::fmt;

use devsweep_core::status::{
    AvailabilityV1, NetworkInterfaceV1, NetworkKind, NetworkV1, StatusSnapshotV1,
};

/// Live samples kept per trend: one minute at the one-second live interval.
pub const TREND_CAPACITY: usize = 60;

/// Why a displayed PID cannot authorize a kill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayedPidError;

impl fmt::Display for DisplayedPidError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("displayed PID is not termination authority")
    }
}

impl std::error::Error for DisplayedPidError {}

/// The five metrics drawn as a trend line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrendMetric {
    /// System CPU utilization, percent.
    Cpu,
    /// Busiest GPU adapter, percent.
    Gpu,
    /// Physical memory in use, percent.
    Memory,
    /// Received plus sent bytes per second over every interface.
    Network,
    /// Physical disk read plus write bytes per second.
    DiskActivity,
}

impl TrendMetric {
    pub const ALL: [Self; 5] = [
        Self::Cpu,
        Self::Gpu,
        Self::Memory,
        Self::Network,
        Self::DiskActivity,
    ];

    /// Percent metrics share a fixed 0..=100 scale. Throughput scales to the
    /// busiest kept sample, but never below 64 KiB/s, so idle noise stays flat.
    #[must_use]
    pub fn ceiling(self, trend: &Trend) -> f64 {
        const THROUGHPUT_FLOOR: f64 = 64.0 * 1024.0;
        match self {
            Self::Cpu | Self::Gpu | Self::Memory => 100.0,
            Self::Network | Self::DiskActivity => trend.peak().unwrap_or(0.0).max(THROUGHPUT_FLOOR),
        }
    }

    /// The reading this metric takes from one snapshot. A group with no value
    /// gives `None`: a gap in the line, never a zero.
    #[must_use]
    pub fn reading(self, snapshot: &StatusSnapshotV1) -> Option<f64> {
        match self {
            Self::Cpu => value_of(&snapshot.cpu)
                .map(|cpu| f64::from(cpu.system_utilization_basis_points) / 100.0),
            Self::Gpu => value_of(&snapshot.gpu).and_then(|gpu| {
                gpu.adapters
                    .iter()
                    .map(|adapter| adapter.utilization_basis_points)
                    .max()
                    .map(|points| f64::from(points) / 100.0)
            }),
            Self::Memory => value_of(&snapshot.memory)
                .filter(|memory| memory.total_bytes > 0)
                .map(|memory| memory.used_bytes as f64 * 100.0 / memory.total_bytes as f64),
            Self::Network => value_of(&snapshot.network)
                .filter(|network| !network.interfaces.is_empty())
                .map(|network| {
                    let (rx, tx) = traffic_totals(network);
                    rx.saturating_add(tx) as f64
                }),
            Self::DiskActivity => value_of(&snapshot.disk_activity).map(|disk| {
                disk.read_bytes_per_second
                    .saturating_add(disk.write_bytes_per_second) as f64
            }),
        }
    }
}

/// The interfaces whose counters describe the machine's own traffic: the
/// hardware Ethernet and Wi-Fi adapters, when any is listed. Windows also
/// lists each adapter's filter-driver layers (QoS, WFP, Npcap), virtual
/// switches and tunnels, which carry the same bytes again, so summing every
/// interface counts one transfer several times. Without a hardware adapter
/// every interface counts.
#[must_use]
pub fn traffic_interfaces(network: &NetworkV1) -> Vec<&NetworkInterfaceV1> {
    let hardware: Vec<&NetworkInterfaceV1> = network
        .interfaces
        .iter()
        .filter(|item| {
            matches!(
                item.kind,
                Some(NetworkKind::Ethernet | NetworkKind::Wireless)
            )
        })
        .collect();
    if hardware.is_empty() {
        network.interfaces.iter().collect()
    } else {
        hardware
    }
}

/// Received and sent bytes per second over [`traffic_interfaces`].
#[must_use]
pub fn traffic_totals(network: &NetworkV1) -> (u64, u64) {
    traffic_interfaces(network)
        .into_iter()
        .fold((0_u64, 0_u64), |(rx, tx), item| {
            (
                rx.saturating_add(item.rx_bytes_per_second),
                tx.saturating_add(item.tx_bytes_per_second),
            )
        })
}

/// The transport ID isn't a new point on any chart. Compare the sample
/// time first so ordinary deliveries never walk all the metric groups.
pub(crate) fn same_observation(a: &StatusSnapshotV1, b: &StatusSnapshotV1) -> bool {
    a.sampled_at_unix_ms == b.sampled_at_unix_ms
        && a.sample_window_ms == b.sample_window_ms
        && a.logical_processor_count == b.logical_processor_count
        && a.cpu == b.cpu
        && a.memory == b.memory
        && a.gpu == b.gpu
        && a.power == b.power
        && a.host == b.host
        && a.thermal == b.thermal
        && a.volumes == b.volumes
        && a.disk_activity == b.disk_activity
        && a.network == b.network
        && a.processes == b.processes
        && a.unsupported_capabilities == b.unsupported_capabilities
}

pub fn stale<T>(availability: &AvailabilityV1<T>) -> bool {
    matches!(
        availability,
        AvailabilityV1::Available { age_ms, .. } | AvailabilityV1::Partial { age_ms, .. }
            if *age_ms >= devsweep_core::status::STALE_SAMPLE_AGE_MS
    )
}

/// A current reading. Old counters must not become observations or peaks.
#[must_use]
pub fn value_of<T>(availability: &AvailabilityV1<T>) -> Option<&T> {
    if stale(availability) {
        return None;
    }
    match availability {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            Some(value)
        }
        AvailabilityV1::Unavailable { .. }
        | AvailabilityV1::PermissionDenied { .. }
        | AvailabilityV1::Unsupported { .. } => None,
    }
}

/// The last [`TREND_CAPACITY`] readings of one metric, oldest first. A sample
/// whose group had no value is kept as a gap so the lines stay aligned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trend {
    samples: VecDeque<Option<f64>>,
}

impl Trend {
    pub fn push(&mut self, value: Option<f64>) {
        if self.samples.len() == TREND_CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back(value);
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    #[must_use]
    pub fn samples(&self) -> Vec<Option<f64>> {
        self.samples.iter().copied().collect()
    }

    #[must_use]
    pub fn peak(&self) -> Option<f64> {
        self.samples.iter().flatten().copied().reduce(f64::max)
    }
}

/// One ring buffer per [`TrendMetric`]. Every live sample appends to all five.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusTrends {
    cpu: Trend,
    gpu: Trend,
    memory: Trend,
    network: Trend,
    disk: Trend,
}

impl StatusTrends {
    pub fn record(&mut self, snapshot: &StatusSnapshotV1) {
        for metric in TrendMetric::ALL {
            let reading = metric.reading(snapshot);
            self.trend_mut(metric).push(reading);
        }
    }

    #[must_use]
    pub fn get(&self, metric: TrendMetric) -> &Trend {
        match metric {
            TrendMetric::Cpu => &self.cpu,
            TrendMetric::Gpu => &self.gpu,
            TrendMetric::Memory => &self.memory,
            TrendMetric::Network => &self.network,
            TrendMetric::DiskActivity => &self.disk,
        }
    }

    fn trend_mut(&mut self, metric: TrendMetric) -> &mut Trend {
        match metric {
            TrendMetric::Cpu => &mut self.cpu,
            TrendMetric::Gpu => &mut self.gpu,
            TrendMetric::Memory => &mut self.memory,
            TrendMetric::Network => &mut self.network,
            TrendMetric::DiskActivity => &mut self.disk,
        }
    }

    /// Samples kept. Every trend holds the same count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cpu.len()
    }
}

/// Polyline segments for a trend drawn in a `width` x `height` box, in
/// box-local pixels. The newest sample sits on the right edge and each sample
/// takes one of [`TREND_CAPACITY`] slots, so a short history grows in from the
/// right. A gap ends a segment; a lone point between gaps is left out.
#[must_use]
pub fn trend_segments(
    samples: &[Option<f64>],
    ceiling: f64,
    width: f32,
    height: f32,
) -> Vec<Vec<(f32, f32)>> {
    const INSET: f32 = 1.0;
    let kept = &samples[samples.len().saturating_sub(TREND_CAPACITY)..];
    let slot = width / (TREND_CAPACITY - 1) as f32;
    let first = TREND_CAPACITY - kept.len();
    let span = (height - 2.0 * INSET).max(0.0);
    let ceiling = if ceiling.is_finite() && ceiling > 0.0 {
        ceiling
    } else {
        1.0
    };
    let mut segments = Vec::new();
    let mut current: Vec<(f32, f32)> = Vec::new();
    for (index, sample) in kept.iter().enumerate() {
        match sample.filter(|value| value.is_finite()) {
            Some(value) => {
                let fraction = (value / ceiling).clamp(0.0, 1.0) as f32;
                let x = (first + index) as f32 * slot;
                let y = INSET + span * (1.0 - fraction);
                current.push((x, y));
            }
            None => {
                if current.len() >= 2 {
                    segments.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            }
        }
    }
    if current.len() >= 2 {
        segments.push(current);
    }
    segments
}

/// Main/tray visibility and the single running subscription bit.
#[derive(Debug)]
pub struct StatusPanel {
    main_visible: bool,
    tray_visible: bool,
    /// Pausing belongs to the current visit, not to HWND visibility.
    paused: bool,
    running: bool,
    sensor_line: Option<String>,
    displayed_pid: Option<u32>,
    trends: StatusTrends,
}

impl StatusPanel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            main_visible: false,
            tray_visible: false,
            paused: false,
            running: false,
            sensor_line: None,
            displayed_pid: None,
            trends: StatusTrends::default(),
        }
    }

    pub fn set_main_visible(&mut self, visible: bool) {
        self.main_visible = visible;
    }

    pub fn main_visible(&self) -> bool {
        self.main_visible
    }

    pub fn set_tray_visible(&mut self, visible: bool) {
        self.tray_visible = visible;
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    #[must_use]
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Start only when nothing was running and a panel wants samples: the
    /// main panel while not paused, or the tray. Stop only when neither does
    /// and it was running.
    pub fn reconcile(&mut self, start: impl FnOnce(), stop: impl FnOnce()) {
        let want = (self.main_visible && !self.paused) || self.tray_visible;
        if want {
            if !self.running {
                start();
                self.running = true;
            }
        } else if self.running {
            stop();
            self.running = false;
        }
    }

    /// The subscription ended on its own (a failed start or a producer
    /// terminal). The next reconcile may start again.
    pub fn note_stopped(&mut self) {
        self.running = false;
    }

    /// Append one live sample to every trend. A paused panel keeps its trends
    /// unchanged and returns `false`.
    pub fn record_live_sample(&mut self, snapshot: &StatusSnapshotV1) -> bool {
        if self.paused {
            return false;
        }
        self.trends.record(snapshot);
        true
    }

    #[must_use]
    pub fn trends(&self) -> &StatusTrends {
        &self.trends
    }

    pub fn set_sensor<T>(&mut self, availability: &AvailabilityV1<T>) {
        self.sensor_line = Some(availability_line(availability));
    }

    #[must_use]
    pub fn sensor_line(&self) -> Option<&str> {
        self.sensor_line.as_deref()
    }

    pub fn set_displayed_pid(&mut self, pid: Option<u32>) {
        self.displayed_pid = pid;
    }

    #[must_use]
    pub fn displayed_pid(&self) -> Option<u32> {
        self.displayed_pid
    }

    #[must_use]
    pub fn displayed_pid_line(&self) -> Option<String> {
        self.displayed_pid.map(|pid| format!("pid {pid}"))
    }

    /// A displayed PID is not a kill plan. This never calls Status process
    /// termination.
    pub fn request_kill_displayed_pid(&self) -> Result<(), DisplayedPidError> {
        let _pid = self.displayed_pid;
        Err(DisplayedPidError)
    }
}

impl Default for StatusPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// Landing shows a snapshot. Live is the shared sampler, not a second panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusPhase {
    Landing,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessSort {
    Name,
    Cpu,
    Memory,
    Pid,
}

/// One line per status group. Missing sensors stay unavailable.
#[must_use]
pub fn snapshot_lines(snapshot: &devsweep_core::status::StatusSnapshotV1) -> Vec<String> {
    [
        ("cpu", availability_line(&snapshot.cpu)),
        ("memory", availability_line(&snapshot.memory)),
        ("volumes", availability_line(&snapshot.volumes)),
        ("network", availability_line(&snapshot.network)),
        ("power", availability_line(&snapshot.power)),
        ("gpu", availability_line(&snapshot.gpu)),
        ("thermal", availability_line(&snapshot.thermal)),
        ("processes", availability_line(&snapshot.processes)),
    ]
    .into_iter()
    .map(|(group, line)| format!("{group} {line}"))
    .collect()
}

/// First displayed process id, if the process group has a value.
#[must_use]
pub fn displayed_pid_from_snapshot(
    snapshot: &devsweep_core::status::StatusSnapshotV1,
) -> Option<u32> {
    match &snapshot.processes {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            value.items.first().map(|item| item.pid)
        }
        AvailabilityV1::Unavailable { .. }
        | AvailabilityV1::PermissionDenied { .. }
        | AvailabilityV1::Unsupported { .. } => None,
    }
}

/// Honest availability text. Missing sensors keep their reason; they are never a `0` reading.
#[must_use]
pub fn availability_line<T>(availability: &AvailabilityV1<T>) -> String {
    match availability {
        AvailabilityV1::Unavailable { reason_code, .. } => {
            format!("unavailable {reason_code}")
        }
        AvailabilityV1::PermissionDenied { reason_code, .. } => {
            format!("permission_denied {reason_code}")
        }
        AvailabilityV1::Unsupported { reason_code, .. } => {
            format!("unsupported {reason_code}")
        }
        AvailabilityV1::Available { .. } => "available".to_string(),
        AvailabilityV1::Partial { reason_codes, .. } => {
            format!("partial {}", reason_codes.join(","))
        }
    }
}

/// Health plus the closed sensor groups. Unavailable groups are not drawn as zero.
#[must_use]
pub fn group_lines(
    snapshot: &devsweep_core::status::StatusSnapshotV1,
    locale: crate::copy::Locale,
) -> Vec<String> {
    use crate::copy::{self, Locale};
    use devsweep_core::status::{
        CpuV1, GpuV1, MemoryV1, NetworkV1, PowerV1, ProcessesV1, ThermalV1, VolumesV1,
        explain_health,
    };

    let mut lines = vec![copy::status_health_title(locale).to_string()];
    for evidence in explain_health(snapshot).evidence {
        let reason = evidence.reason_code.unwrap_or_default();
        lines.push(copy::status_health_line(
            locale,
            &evidence.subject,
            &evidence.state,
            &reason,
            &evidence.text,
        ));
    }
    lines.push(metric_line(
        locale,
        "cpu",
        &snapshot.cpu,
        |value: &CpuV1| format!("{}", value.system_utilization_basis_points / 100),
    ));
    lines.push(metric_line(
        locale,
        "memory",
        &snapshot.memory,
        |value: &MemoryV1| format!("{} B", value.used_bytes),
    ));
    lines.push(metric_line(
        locale,
        "gpu",
        &snapshot.gpu,
        |value: &GpuV1| {
            value
                .adapters
                .first()
                .map(|adapter| format!("{}", adapter.utilization_basis_points / 100))
                .unwrap_or_else(|| "unavailable".to_string())
        },
    ));
    lines.push(metric_line(
        locale,
        "power",
        &snapshot.power,
        |value: &PowerV1| {
            if value.battery_present {
                value
                    .charge_basis_points
                    .map(|points| format!("{}", points / 100))
                    .unwrap_or_else(|| "unavailable".to_string())
            } else {
                copy::status_group_unavailable(Locale::En, "power", "no_battery")
            }
        },
    ));
    lines.push(metric_line(
        locale,
        "volumes",
        &snapshot.volumes,
        |value: &VolumesV1| value.items.len().to_string(),
    ));
    lines.push(metric_line(
        locale,
        "network",
        &snapshot.network,
        |value: &NetworkV1| value.interfaces.len().to_string(),
    ));
    lines.push(metric_line(
        locale,
        "thermal",
        &snapshot.thermal,
        |value: &ThermalV1| {
            value
                .zones
                .first()
                .map(|zone| format!("{}", zone.temperature_tenths_celsius))
                .unwrap_or_else(|| "unavailable".to_string())
        },
    ));
    lines.push(metric_line(
        locale,
        "processes",
        &snapshot.processes,
        |value: &ProcessesV1| value.returned_count.to_string(),
    ));
    let _ = locale;
    lines
}

fn metric_line<T>(
    locale: crate::copy::Locale,
    group: &str,
    availability: &devsweep_core::status::AvailabilityV1<T>,
    present: impl FnOnce(&T) -> String,
) -> String {
    use crate::copy;
    use devsweep_core::status::AvailabilityV1;
    match availability {
        AvailabilityV1::Unavailable { reason_code, .. } => {
            copy::status_group_unavailable(locale, group, reason_code)
        }
        AvailabilityV1::PermissionDenied { reason_code, .. } => {
            copy::status_group_permission_denied(locale, group, reason_code)
        }
        AvailabilityV1::Unsupported { reason_code, .. } => {
            copy::status_group_unsupported(locale, group, reason_code)
        }
        AvailabilityV1::Partial {
            reason_codes,
            value,
            ..
        } => {
            let detail = present(value);
            if detail
                .split_whitespace()
                .any(|token| token == "0" || token == "0%")
                && reason_codes
                    .iter()
                    .any(|code| code.contains("missing") || code.contains("unavailable"))
            {
                return copy::status_group_unavailable(locale, group, &reason_codes.join(","));
            }
            copy::status_group_partial(locale, group, &reason_codes.join(","))
        }
        AvailabilityV1::Available { value, .. } => {
            format!("{group} {}", present(value))
        }
    }
}

/// Duration of sustained activity in the published process observation.
#[must_use]
pub fn sustained_cpu_label(since: u64, sample_ms: u64, locale: crate::copy::Locale) -> String {
    let seconds = sample_ms.saturating_sub(since) / 1000;
    match locale {
        crate::copy::Locale::En => format!("High CPU for {seconds}s"),
        crate::copy::Locale::ZhCn => format!("CPU 持续高占用 {seconds} 秒"),
    }
}

/// Filtered and sorted process rows shared by the text projection and the
/// process table. A displayed PID is not a kill request.
#[must_use]
pub fn sorted_processes<'a>(
    snapshot: &'a StatusSnapshotV1,
    query: &str,
    sort: ProcessSort,
) -> Vec<&'a devsweep_core::status::ProcessV1> {
    let Some(value) = value_of(&snapshot.processes) else {
        return Vec::new();
    };
    let mut rows: Vec<_> = value.items.iter().collect();
    let query = query.to_lowercase();
    if !query.is_empty() {
        rows.retain(|row| {
            row.name.to_lowercase().contains(&query) || row.pid.to_string().contains(&query)
        });
    }
    rows.sort_by(|left, right| {
        let order = match sort {
            ProcessSort::Name => left.name.cmp(&right.name),
            ProcessSort::Cpu => right
                .cpu_basis_points_of_one_logical_core
                .cmp(&left.cpu_basis_points_of_one_logical_core),
            ProcessSort::Memory => right.private_bytes.cmp(&left.private_bytes),
            ProcessSort::Pid => left.pid.cmp(&right.pid),
        };
        order.then_with(|| left.pid.cmp(&right.pid))
    });
    rows
}

/// Searchable, sortable process rows. A displayed PID is not a kill request.
#[must_use]
pub fn process_lines(
    snapshot: &devsweep_core::status::StatusSnapshotV1,
    query: &str,
    sort: ProcessSort,
) -> Vec<String> {
    let rows = sorted_processes(snapshot, query, sort);
    rows.iter()
        .map(|row| {
            format!(
                "{} pid {}: cpu {} memory {}",
                row.name, row.pid, row.cpu_basis_points_of_one_logical_core, row.private_bytes
            )
        })
        .collect()
}

/// How many rows the table shows against what the sample enumerated. `None`
/// when the process group has no value.
#[must_use]
pub fn process_count_line(
    locale: crate::copy::Locale,
    snapshot: &devsweep_core::status::StatusSnapshotV1,
    visible: usize,
) -> Option<String> {
    use crate::copy::{Locale, pick};
    let value = value_of(&snapshot.processes)?;
    let shown = visible.min(100);
    let returned = value.returned_count;
    let enumerated = value.enumerated_count;
    let lower = if enumerated >= value.enumeration_ceiling {
        pick(locale, "at least ", "至少 ")
    } else {
        ""
    };
    Some(match locale {
        Locale::En => {
            format!("System: {lower}{enumerated} processes · Sample: {returned} · Showing: {shown}")
        }
        Locale::ZhCn => {
            format!("系统进程：{lower}{enumerated} 个 · 本次采样：{returned} 个 · 显示：{shown} 个")
        }
    })
}

/// Local class of a process name, read from the core's closed protected
/// list. `Unlisted` says only that the name is not on that list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessClass {
    Critical,
    Shared,
    System,
    Unlisted,
}

#[must_use]
pub fn process_class(name: &str) -> ProcessClass {
    use devsweep_core::status::{ProtectedClass, protected_process_class};
    protected_process_class(name).map_or(ProcessClass::Unlisted, |class| match class {
        ProtectedClass::Critical => ProcessClass::Critical,
        ProtectedClass::Shared => ProcessClass::Shared,
        ProtectedClass::System => ProcessClass::System,
    })
}

/// The row the user picked, keyed by PID and name. A PID can be reused by a
/// later process, so a sample row with the same PID and another name does not
/// match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessPick {
    pub pid: u32,
    pub name: String,
}

impl ProcessPick {
    #[must_use]
    pub fn of(row: &devsweep_core::status::ProcessV1) -> Self {
        Self {
            pid: row.pid,
            name: row.name.clone(),
        }
    }

    /// The same process in a later sample, if it is still listed.
    #[must_use]
    pub fn find<'a>(
        &self,
        snapshot: &'a StatusSnapshotV1,
    ) -> Option<&'a devsweep_core::status::ProcessV1> {
        value_of(&snapshot.processes)?
            .items
            .iter()
            .find(|row| row.pid == self.pid && row.name == self.name)
    }
}

/// Plain local explanation of one sampled process. Built only from the row,
/// the memory total in the same snapshot, and the closed protected list. It
/// does not look the program up anywhere and offers no action.
#[must_use]
pub fn process_explanation(
    locale: crate::copy::Locale,
    row: &devsweep_core::status::ProcessV1,
    snapshot: &devsweep_core::status::StatusSnapshotV1,
) -> Vec<String> {
    use crate::copy::{Locale, pick};
    use crate::ui::bytes;

    let class = match process_class(&row.name) {
        ProcessClass::Critical => pick(
            locale,
            "Core Windows process. Ending it would crash Windows or sign you out.",
            "Windows 核心进程。结束它会导致系统崩溃或注销。",
        ),
        ProcessClass::Shared => pick(
            locale,
            "Shared Windows process. The desktop or many services depend on it.",
            "Windows 共享进程。桌面或许多服务依赖它。",
        ),
        ProcessClass::System => pick(
            locale,
            "Kernel or system accounting entry, not an ordinary program.",
            "内核或系统记账条目，不是普通程序。",
        ),
        ProcessClass::Unlisted => pick(
            locale,
            "Not on DevSweep's protected list. The name alone does not say what the program does.",
            "不在 DevSweep 的受保护名单中。仅凭名称无法判断程序用途。",
        ),
    };

    let cores = row.cpu_basis_points_of_one_logical_core as f64 / 10_000.0;
    let cpu = match locale {
        Locale::En if cores >= 1.0 => {
            format!("CPU: about {cores:.1} logical cores busy in this sample.")
        }
        Locale::En => format!(
            "CPU: {:.1}% of one logical core in this sample.",
            cores * 100.0
        ),
        Locale::ZhCn if cores >= 1.0 => format!("CPU：本次采样约占 {cores:.1} 个逻辑核心。"),
        Locale::ZhCn => format!("CPU：本次采样占一个逻辑核心的 {:.1}%。", cores * 100.0),
    };

    let total = value_of(&snapshot.memory)
        .map(|memory| memory.total_bytes)
        .filter(|&bytes| bytes > 0);
    let private = bytes(row.private_bytes);
    let memory = match (locale, total) {
        (Locale::En, Some(total)) => format!(
            "Memory: {private} private, {:.1}% of {} physical memory. Shared pages are not counted.",
            row.private_bytes as f64 * 100.0 / total as f64,
            bytes(total)
        ),
        (Locale::En, None) => {
            format!("Memory: {private} private. Shared pages are not counted.")
        }
        (Locale::ZhCn, Some(total)) => format!(
            "内存：私有 {private}，占物理内存 {} 的 {:.1}%。不含共享页。",
            bytes(total),
            row.private_bytes as f64 * 100.0 / total as f64
        ),
        (Locale::ZhCn, None) => format!("内存：私有 {private}。不含共享页。"),
    };

    let io = match locale {
        Locale::En => format!(
            "Disk I/O: {}/s read, {}/s written since the previous sample.",
            bytes(row.read_bytes_per_second),
            bytes(row.write_bytes_per_second)
        ),
        Locale::ZhCn => format!(
            "磁盘 I/O：自上次采样起读取 {}/s，写入 {}/s。",
            bytes(row.read_bytes_per_second),
            bytes(row.write_bytes_per_second)
        ),
    };

    let pid = match locale {
        Locale::En => format!(
            "PID {} only labels this sample row. Ending a process requires a fresh identity check and separate confirmation.",
            row.pid
        ),
        Locale::ZhCn => format!(
            "PID {} 只标记本次采样行。结束进程前必须重新检查身份并单独确认。",
            row.pid
        ),
    };

    vec![class.to_string(), cpu, memory, io, pid]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{Mode, Presence, Session, ShellState};
    use crate::view::panel_lines;

    fn looks_like_zero_reading(line: &str) -> bool {
        line.split_whitespace()
            .any(|token| token == "0" || token == "0%" || token == "0.0" || token == "0.00")
    }

    #[test]
    fn status_tray_shares_one_subscription() {
        let mut starts = 0u32;
        let mut stops = 0u32;
        let mut panel = StatusPanel::new();

        let mut shell = ShellState::new();
        shell.set_presence(Presence::Hidden);
        assert!(!shell.request_decorative_frame());
        assert_eq!(shell.decorative_frames_scheduled(), 0);

        panel.reconcile(|| starts += 1, || stops += 1);
        assert_eq!(starts, 0, "both hidden must not start");
        assert_eq!(stops, 0);

        panel.set_main_visible(true);
        panel.reconcile(|| starts += 1, || stops += 1);
        assert_eq!(starts, 1);
        assert_eq!(stops, 0);

        panel.set_tray_visible(true);
        panel.reconcile(|| starts += 1, || stops += 1);
        assert_eq!(starts, 1, "tray while main is visible must not start again");
        assert_eq!(stops, 0);

        panel.set_main_visible(false);
        panel.reconcile(|| starts += 1, || stops += 1);
        assert_eq!(starts, 1);
        assert_eq!(stops, 0, "hiding main while tray stays must not stop");

        panel.set_tray_visible(false);
        panel.reconcile(|| starts += 1, || stops += 1);
        assert_eq!(starts, 1);
        assert_eq!(stops, 1, "hiding both must stop once");

        panel.set_main_visible(true);
        panel.reconcile(|| starts += 1, || stops += 1);
        assert_eq!(starts, 2, "a later show must start once more");
        assert_eq!(stops, 1);

        let missing = availability_line(&AvailabilityV1::<()>::unavailable("counter_missing"));
        assert!(missing.contains("counter_missing"));
        assert!(missing.contains("unavailable"));
        assert!(!looks_like_zero_reading(&missing));

        let denied = availability_line(&AvailabilityV1::<()>::permission_denied("access_denied"));
        assert!(denied.contains("access_denied"));
        assert!(denied.contains("permission_denied"));
        assert!(!looks_like_zero_reading(&denied));

        let unsupported =
            availability_line(&AvailabilityV1::<()>::unsupported("platform_unsupported"));
        assert!(unsupported.contains("platform_unsupported"));
        assert!(unsupported.contains("unsupported"));
        assert!(!looks_like_zero_reading(&unsupported));

        let mut session = Session::unbacked();
        session.show_mode(Mode::Status);
        let mut status = StatusPanel::new();
        status.set_sensor(&AvailabilityV1::<()>::unavailable("counter_missing"));
        session.set_status_panel(Some(status));
        let lines = panel_lines(&session, None);
        let sensor = lines
            .iter()
            .find(|line| line.contains("counter_missing") && line.contains("unavailable"))
            .cloned()
            .expect("Status panel_lines must append the sensor line");
        assert_eq!(
            lines.iter().filter(|line| *line == &sensor).count(),
            1,
            "append that one sensor line: {lines:?}"
        );
        assert!(
            !lines.iter().any(|line| looks_like_zero_reading(line)),
            "Status panel_lines must not append a zero: {lines:?}"
        );

        // The window starts with the tray hidden: the notification-area icon
        // has no panel yet, so it must not hold the sampler open. Showing and
        // hiding the main panel alone starts and stops it once each.
        let mut session = Session::unbacked();
        session.show_mode(Mode::Status);
        session.status_set_main_visible(true);
        assert_eq!(session.status_subscription_starts(), 1);
        assert_eq!(session.status_subscription_stops(), 0);
        session.status_set_main_visible(false);
        assert_eq!(session.status_subscription_starts(), 1);
        assert_eq!(
            session.status_subscription_stops(),
            1,
            "leaving Status stops the sampler while the tray is hidden"
        );
        assert_eq!(session.shell().decorative_frames_scheduled(), 0);
    }

    fn fixture_snapshot() -> StatusSnapshotV1 {
        serde_json::from_str(include_str!(
            "../../crates/devsweep-cli/tests/fixtures/status/snapshot.json"
        ))
        .expect("status fixture decodes")
    }

    fn set_cpu(snapshot: &mut StatusSnapshotV1, basis_points: u32) {
        match &mut snapshot.cpu {
            AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
                value.system_utilization_basis_points = basis_points;
            }
            _ => panic!("fixture CPU has a value"),
        }
    }

    #[test]
    fn trends_keep_the_last_sixty_samples_and_do_not_grow_while_paused() {
        let mut snapshot = fixture_snapshot();
        let mut panel = StatusPanel::new();
        assert!(panel.trends().get(TrendMetric::Cpu).is_empty());

        // Two minutes at one sample per second.
        for second in 0..120_u32 {
            set_cpu(&mut snapshot, second * 50);
            assert!(panel.record_live_sample(&snapshot));
        }
        assert_eq!(panel.trends().len(), TREND_CAPACITY);
        for metric in TrendMetric::ALL {
            assert_eq!(
                panel.trends().get(metric).len(),
                TREND_CAPACITY,
                "{metric:?} keeps exactly the last minute"
            );
        }
        let cpu = panel.trends().get(TrendMetric::Cpu).samples();
        assert_eq!(cpu.first(), Some(&Some(30.0)), "oldest kept is second 60");
        assert_eq!(cpu.last(), Some(&Some(59.5)), "newest is second 119");
        assert_eq!(
            panel.trends().get(TrendMetric::Memory).samples().last(),
            Some(&Some(50.0)),
            "a partial memory group still has a reading"
        );
        assert_eq!(
            panel.trends().get(TrendMetric::Network).samples().last(),
            Some(&Some(6_144.0))
        );
        assert_eq!(
            panel
                .trends()
                .get(TrendMetric::DiskActivity)
                .samples()
                .last(),
            Some(&Some(12_582_912.0))
        );

        // Paused: nothing is appended and nothing is dropped.
        let before = panel.trends().clone();
        panel.set_paused(true);
        set_cpu(&mut snapshot, 9_999);
        assert!(!panel.record_live_sample(&snapshot));
        assert_eq!(panel.trends(), &before);

        // Restoring a minimized window preserves a deliberate pause.
        panel.set_main_visible(true);
        assert!(panel.paused());
        panel.set_paused(false);
        assert!(panel.record_live_sample(&snapshot));
        assert_eq!(panel.trends().len(), TREND_CAPACITY);
        assert_eq!(
            panel.trends().get(TrendMetric::Cpu).samples().last(),
            Some(&Some(99.99))
        );

        // A group without a value is a gap, not a zero.
        let mut gaps = snapshot.clone();
        gaps.gpu = AvailabilityV1::unavailable("no_instances");
        gaps.disk_activity = AvailabilityV1::unavailable("counter_missing");
        gaps.network = AvailabilityV1::permission_denied("access_denied");
        panel.record_live_sample(&gaps);
        for metric in [
            TrendMetric::Gpu,
            TrendMetric::Network,
            TrendMetric::DiskActivity,
        ] {
            assert_eq!(
                panel.trends().get(metric).samples().last(),
                Some(&None),
                "{metric:?}"
            );
        }
    }

    #[test]
    fn trend_segments_place_the_newest_sample_on_the_right_and_break_at_gaps() {
        let width = (TREND_CAPACITY - 1) as f32 * 2.0;
        let segments = trend_segments(&[Some(0.0), Some(100.0)], 100.0, width, 12.0);
        assert_eq!(segments, vec![vec![(116.0, 11.0), (118.0, 1.0)]]);

        // A lone point between gaps is left out; a reading above the ceiling
        // is drawn at the top.
        let segments = trend_segments(
            &[Some(50.0), None, Some(50.0), Some(250.0)],
            100.0,
            width,
            12.0,
        );
        assert_eq!(segments, vec![vec![(116.0, 6.0), (118.0, 1.0)]]);

        // More than a minute: only the last sixty are drawn, from the left edge.
        let long: Vec<Option<f64>> = (0..70).map(|value| Some(f64::from(value))).collect();
        let segments = trend_segments(&long, 100.0, width, 12.0);
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].len(), TREND_CAPACITY);
        assert_eq!(segments[0][0].0, 0.0);
        assert!(trend_segments(&[], 100.0, width, 12.0).is_empty());
        assert!(trend_segments(&[None, None], 100.0, width, 12.0).is_empty());

        // Throughput scales to the busiest kept sample, with a 64 KiB/s floor.
        let mut quiet = Trend::default();
        quiet.push(Some(512.0));
        assert_eq!(TrendMetric::Network.ceiling(&quiet), 65_536.0);
        quiet.push(Some(4_000_000.0));
        assert_eq!(TrendMetric::DiskActivity.ceiling(&quiet), 4_000_000.0);
        assert_eq!(TrendMetric::Cpu.ceiling(&quiet), 100.0);
    }

    #[test]
    fn sustained_cpu_lasts_until_the_last_status_subscriber_closes() {
        let mut session = Session::unbacked();
        session.show_mode(Mode::Status);
        session.status_set_main_visible(true);
        session.status_set_tray_visible(true);
        let mut sample = fixture_snapshot();
        if let AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } =
            &mut sample.processes
        {
            value.items[0].sustained_cpu_since_unix_ms = Some(1000);
        }
        session.status_receive_live(sample);
        let since = |s: &Session| {
            sorted_processes(s.status_snapshot().unwrap(), "", ProcessSort::Cpu)
                .into_iter()
                .find_map(|p| p.sustained_cpu_since_unix_ms)
        };
        session.status_set_main_visible(false);
        assert_eq!(since(&session), Some(1000));
        assert_eq!(session.status_subscription_starts(), 1);
        assert_eq!(session.status_subscription_stops(), 0);
        session.status_set_tray_visible(false);
        assert_eq!(since(&session), None);
        session.status_set_main_visible(true);
        assert_eq!(session.status_subscription_starts(), 2);
        assert_eq!(since(&session), None);
    }

    #[test]
    fn status_replay_has_one_clock_and_only_wakes_current_readers() {
        use crate::shell::StatusRefresh::{Main, None as Idle, Tray};
        let mut session = Session::unbacked();
        session.show_mode(Mode::Status);
        session.install_status_replay(fixture_snapshot(), false);
        session.status_set_main_visible(true);
        let generation = session.take_status_poll_request().unwrap();
        assert_eq!(session.status_update(), Main);
        for _ in 0..40 {
            assert_eq!(session.status_update(), Idle);
        }
        session.status_set_tray_visible(true);
        session.status_replay_step();
        assert_eq!(session.status_update(), Main);
        session.status_pause();
        session.status_replay_step();
        assert_eq!(session.status_update(), Tray);
        assert_eq!(session.status_trends().unwrap().len(), 2);
        assert_eq!(
            TrendMetric::Cpu.reading(session.status_main_snapshot().unwrap()),
            Some(91.0)
        );
        assert_eq!(
            TrendMetric::Cpu.reading(session.status_snapshot().unwrap()),
            Some(12.5)
        );
        session.status_set_main_visible(false);
        session.status_replay_step();
        assert_eq!(session.status_update(), Tray);
        assert_eq!(session.status_subscription_starts(), 1);
        session.status_set_tray_visible(false);
        assert!(!session.status_poll_current(generation));
        assert_eq!(session.status_subscription_stops(), 1);
        session.status_set_main_visible(true);
        assert!(session.status_paused());
        assert_eq!(session.take_status_poll_request(), None);
        session.status_resume();
        let resumed = session.take_status_poll_request().unwrap();
        assert_ne!(resumed, generation);
        session.status_replay_end();
        assert_eq!(session.status_update(), Main);
        assert!(!session.status_poll_current(resumed));
        for _ in 0..10 {
            session.status_set_main_visible(true);
            assert!(session.status_live_fault().is_some());
            assert_eq!(session.take_status_poll_request(), None);
        }
        session.status_resume();
        assert!(session.status_live_fault().is_none());
        assert_eq!(session.status_update(), Main);
        session.status_set_main_visible(false);
        assert_eq!(session.status_subscription_starts(), 3);
        assert_eq!(session.status_subscription_stops(), 3);
        session.status_replay_report();
    }
    #[test]
    fn status_replay_routes_only_visible_updates_over_forty_polls() {
        use crate::shell::StatusRefresh;
        for (scene, main, tray, paused, ticking, expected) in [
            ("live", true, false, false, true, (10, 0)),
            ("fixed", true, false, false, false, (1, 0)),
            ("both", true, true, false, true, (10, 0)),
            ("tray", false, true, false, true, (0, 10)),
            ("paused+tray", true, true, true, true, (0, 10)),
            ("paused", true, false, true, true, (0, 0)),
            ("hidden", false, false, false, true, (0, 0)),
        ] {
            let mut session = Session::unbacked();
            session.show_mode(Mode::Status);
            session.install_status_replay(fixture_snapshot(), ticking);
            if paused {
                session.status_pause();
            }
            session.status_set_main_visible(main);
            session.status_set_tray_visible(tray);
            let mut counts = (0, 0);
            let started = std::time::Instant::now();
            let generation = session.take_status_poll_request();
            for _ in 0..40 {
                if generation.is_some_and(|g| session.status_poll_current(g)) {
                    match session.status_update() {
                        StatusRefresh::Main => counts.0 += 1,
                        StatusRefresh::Tray => counts.1 += 1,
                        StatusRefresh::None => {}
                    }
                }
            }
            println!(
                "scene={scene} slots=40 elapsed_ns={}",
                started.elapsed().as_nanos()
            );
            session.status_replay_report();
            assert_eq!(counts, expected, "{scene}");
            assert_eq!(
                session.status_trends().unwrap().len(),
                if paused { 0 } else { counts.0 + counts.1 }
            );
            if ticking && counts != (0, 0) {
                assert_eq!(
                    TrendMetric::Cpu.reading(session.status_snapshot().unwrap()),
                    Some(91.0)
                );
            }
            session.status_set_tray_visible(false);
            session.status_set_main_visible(false);
            assert_eq!(
                session.status_subscription_starts(),
                session.status_subscription_stops()
            );
        }
    }
    #[test]
    fn changing_only_the_observation_id_keeps_the_newest_id_without_a_frame() {
        let mut session = Session::unbacked();
        session.status_set_main_visible(true);
        let mut sample = fixture_snapshot();
        assert!(session.status_receive_live(sample.clone()));
        sample.snapshot_id = "same-observation".to_owned();
        assert!(!session.status_receive_live(sample.clone()));
        assert_eq!(
            session.status_snapshot().unwrap().snapshot_id,
            "same-observation"
        );
        assert_eq!(session.status_trends().unwrap().len(), 1);
        sample.sampled_at_unix_ms += 1000;
        assert!(session.status_receive_live(sample));
        assert_eq!(session.status_trends().unwrap().len(), 2);
    }

    #[test]
    fn repeated_delivery_does_not_wake_views_or_displace_the_peak() {
        let mut session = Session::unbacked();
        session.status_set_main_visible(true);
        session.status_set_tray_visible(true);
        let mut sample = fixture_snapshot();
        set_cpu(&mut sample, 9100);
        assert!(session.status_receive_live(sample.clone()));
        sample.sampled_at_unix_ms += 1000;
        set_cpu(&mut sample, 1250);
        assert!(session.status_receive_live(sample.clone()));
        for _ in 0..TREND_CAPACITY {
            assert!(!session.status_receive_live(sample.clone()));
        }
        let trend = session.status_trends().unwrap().get(TrendMetric::Cpu);
        assert_eq!(trend.samples(), [Some(91.0), Some(12.5)]);
        assert_eq!(trend.peak(), Some(91.0));
    }

    #[test]
    fn a_paused_status_trend_stays_frozen_while_the_tray_receives_new_readings() {
        let mut session = Session::unbacked();
        session.show_mode(Mode::Status);
        session.status_set_main_visible(true);
        session.status_set_tray_visible(true);
        session.status_receive_live(fixture_snapshot());
        session.status_pause();

        let mut next = fixture_snapshot();
        next.snapshot_id = "tray-while-paused".to_string();
        session.status_receive_live(next);
        assert_eq!(
            session.status_snapshot().unwrap().snapshot_id,
            "tray-while-paused"
        );
        assert_eq!(session.status_trends().map(StatusTrends::len), Some(1));
        assert_eq!(session.status_subscription_starts(), 1);
        assert_eq!(session.status_subscription_stops(), 0);

        session.status_set_main_visible(false);
        session.status_set_main_visible(true);
        assert!(
            session.status_paused(),
            "restoring does not unpause the page"
        );
        assert_eq!(
            session.status_main_snapshot().unwrap().snapshot_id,
            "snapshot-fixture"
        );
        session.status_resume();
        assert_eq!(
            session.status_main_snapshot().unwrap().snapshot_id,
            "tray-while-paused"
        );
        assert_eq!(session.status_subscription_starts(), 1);
        session.status_set_main_visible(false);
        session.status_set_tray_visible(false);
        assert_eq!(session.status_subscription_stops(), 1);
    }

    /// AC4 and AC5 in the session: entering samples at once, every render
    /// keeps one subscription, pause stops it and freezes the trends, leaving
    /// stops it and no later sample is read.
    #[test]
    fn status_samples_while_its_page_is_visible_and_stops_when_it_is_not() {
        let mut session = Session::unbacked();
        session.show_mode(Mode::Status);
        session.status_set_main_visible(true);
        assert_eq!(session.status_subscription_starts(), 1);
        assert_eq!(session.status_phase(), StatusPhase::Live);
        session.status_set_main_visible(true);
        assert_eq!(
            session.status_subscription_starts(),
            1,
            "a later render does not start a second sampler"
        );
        for i in 0..3 {
            let mut sample = fixture_snapshot();
            sample.sampled_at_unix_ms += i * 1000;
            session.status_receive_live(sample);
        }
        assert_eq!(session.status_trends().map(StatusTrends::len), Some(3));

        session.status_pause();
        assert!(session.status_paused());
        assert_eq!(session.status_subscription_stops(), 1);
        assert_eq!(session.status_phase(), StatusPhase::Landing);
        session.status_receive_live(fixture_snapshot());
        assert_eq!(
            session.status_trends().map(StatusTrends::len),
            Some(3),
            "a straggling sample does not extend a paused trend"
        );
        session.status_set_main_visible(true);
        assert_eq!(
            session.status_subscription_starts(),
            1,
            "rendering a paused page does not restart sampling"
        );

        session.status_resume();
        assert!(!session.status_paused());
        assert_eq!(session.status_subscription_starts(), 2);
        assert_eq!(session.status_phase(), StatusPhase::Live);

        session.show_mode(Mode::Clean);
        session.status_set_main_visible(false);
        assert_eq!(session.status_subscription_stops(), 2);
        assert!(!session.poll_status_live(), "no receiver after leaving");
        assert_eq!(session.status_trends().map(StatusTrends::len), Some(3));

        // A pause does not outlive the visit.
        session.show_mode(Mode::Status);
        session.status_set_main_visible(true);
        session.status_pause();
        session.show_mode(Mode::Clean);
        session.status_set_main_visible(false);
        assert_eq!(session.status_subscription_stops(), 3, "stopped once");
        session.show_mode(Mode::Status);
        session.status_set_main_visible(true);
        assert!(!session.status_paused());
        assert_eq!(session.status_subscription_starts(), 4);

        assert_eq!(
            session.take_status_poll_request(),
            None,
            "a session without host jobs spawns no sampler"
        );
        assert_eq!(session.shell().decorative_frames_scheduled(), 0);
    }

    /// The window path: one real sampler, a reading without a click, and a
    /// join on leave after which nothing more arrives.
    #[cfg(windows)]
    #[test]
    fn the_window_spawns_one_sampler_on_entry_and_joins_it_on_leave() {
        use std::time::{Duration, Instant};

        let mut session = Session::unbacked();
        session.enable_background_jobs();
        session.show_mode(Mode::Status);
        let entered = Instant::now();
        session.status_set_main_visible(true);
        let generation = session
            .take_status_poll_request()
            .expect("the window polls the new subscription");
        assert!(session.status_poll_current(generation));
        while session.status_snapshot().is_none() {
            assert!(
                entered.elapsed() < Duration::from_secs(10),
                "no live sample arrived"
            );
            session.poll_status_live();
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("first live sample after {:?}", entered.elapsed());
        let kept = session.status_trends().map_or(0, StatusTrends::len);
        assert!(kept >= 1);

        session.status_set_main_visible(false);
        assert_eq!(session.status_subscription_starts(), 1);
        assert_eq!(session.status_subscription_stops(), 1);
        assert!(!session.status_poll_current(generation));
        std::thread::sleep(Duration::from_millis(1_500));
        assert!(!session.poll_status_live());
        assert_eq!(
            session.status_trends().map_or(0, StatusTrends::len),
            kept,
            "no sample after leaving"
        );
    }

    #[test]
    fn missing_sensors_stay_unavailable_and_processes_can_be_searched() {
        use devsweep_core::status::{AvailabilityV1, ProcessV1, ProcessesV1, StatusSnapshotV1};

        let missing = StatusSnapshotV1 {
            snapshot_id: "missing".to_string(),
            sampled_at_unix_ms: 1,
            sample_window_ms: 500,
            logical_processor_count: 1,
            host: AvailabilityV1::unavailable("api_unavailable"),
            cpu: AvailabilityV1::unavailable("counter_missing"),
            memory: AvailabilityV1::unavailable("counter_missing"),
            volumes: AvailabilityV1::unavailable("counter_missing"),
            network: AvailabilityV1::unavailable("counter_missing"),
            disk_activity: AvailabilityV1::unavailable("counter_missing"),
            power: AvailabilityV1::unavailable("counter_missing"),
            gpu: AvailabilityV1::unavailable("sensor_missing"),
            thermal: AvailabilityV1::unsupported("platform_unsupported"),
            processes: AvailabilityV1::permission_denied("process_access_denied"),
            unsupported_capabilities: Vec::new(),
        };
        let lines = group_lines(&missing, crate::copy::Locale::En);
        assert!(
            lines
                .iter()
                .any(|line| line.contains("unavailable") && line.contains("counter_missing"))
        );
        assert!(
            lines.iter().any(
                |line| line.contains("permission denied") || line.contains("permission_denied")
            )
        );
        assert!(lines.iter().any(|line| line.contains("unsupported")));
        assert!(
            !lines.iter().any(|line| looks_like_zero_reading(line)),
            "missing sensors must not be drawn as zero: {lines:?}"
        );
        assert!(process_lines(&missing, "", ProcessSort::Name).is_empty());

        let processes = ProcessesV1 {
            items: vec![
                ProcessV1 {
                    pid: 20,
                    name: "beta".to_string(),
                    cpu_basis_points_of_one_logical_core: 10,
                    sustained_cpu_since_unix_ms: None,
                    private_bytes: 2,
                    read_bytes_per_second: 0,
                    write_bytes_per_second: 0,
                },
                ProcessV1 {
                    pid: 10,
                    name: "alpha".to_string(),
                    cpu_basis_points_of_one_logical_core: 50,
                    sustained_cpu_since_unix_ms: None,
                    private_bytes: 9,
                    read_bytes_per_second: 0,
                    write_bytes_per_second: 0,
                },
            ],
            enumerated_count: 2,
            returned_count: 2,
            requested_limit: 8,
            enumeration_ceiling: 8,
            detail_budget_ms: 150,
            truncated_by_limit: false,
            budget_exhausted: false,
        };
        let mut live = missing;
        live.processes = AvailabilityV1::available(1, 0, processes);
        let found = process_lines(&live, "alpha", ProcessSort::Name);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("pid 10"));
        let sorted = process_lines(&live, "", ProcessSort::Cpu);
        assert!(sorted[0].contains("alpha"));
        assert!(!sorted.iter().any(|line| line.contains("terminate")));
    }

    #[test]
    fn session_main_and_tray_share_one_start() {
        use crate::shell::Session;

        let mut session = Session::unbacked();
        session.status_set_tray_visible(true);
        session.status_set_main_visible(true);
        assert_eq!(session.status_subscription_starts(), 1);
        session.status_set_main_visible(false);
        assert_eq!(session.status_subscription_stops(), 0);
        session.status_set_tray_visible(false);
        assert_eq!(session.status_subscription_stops(), 1);
        assert_eq!(session.shell().decorative_frames_scheduled(), 0);
    }

    #[test]
    fn displayed_pid_does_not_kill() {
        const PID: u32 = 424242;
        let mut panel = StatusPanel::new();
        panel.set_displayed_pid(Some(PID));
        assert_eq!(panel.displayed_pid(), Some(PID));

        let error = panel
            .request_kill_displayed_pid()
            .expect_err("displayed PID is not termination authority");
        let text = error.to_string();
        assert!(
            text.contains("displayed PID is not termination authority"),
            "{text}"
        );
        let lower = text.to_ascii_lowercase();
        assert!(!lower.contains("terminated"), "{text}");
        assert!(!lower.contains("succeeded"), "{text}");
        assert!(!lower.contains("succeed"), "{text}");

        let mut session = Session::unbacked();
        session.show_mode(Mode::Status);
        session.set_status_panel(Some(panel));
        let lines = panel_lines(&session, None);
        let pid_line = format!("pid {PID}");
        assert_eq!(
            lines.iter().filter(|line| *line == &pid_line).count(),
            1,
            "Status panel_lines must append exactly one pid line: {lines:?}"
        );
        assert_eq!(
            lines.iter().filter(|line| line.starts_with("pid ")).count(),
            1,
            "no other PID line: {lines:?}"
        );

        let source = crate::source_lf(include_str!("status_panel.rs"));
        assert!(!source.contains(&["terminate", "_bound_process"].concat()));
    }

    fn snapshot_with_processes(
        items: Vec<devsweep_core::status::ProcessV1>,
    ) -> devsweep_core::status::StatusSnapshotV1 {
        use devsweep_core::status::{MemoryV1, ProcessesV1, StatusSnapshotV1};
        let count = items.len() as u32;
        StatusSnapshotV1 {
            snapshot_id: "explain".to_string(),
            sampled_at_unix_ms: 1,
            sample_window_ms: 500,
            logical_processor_count: 8,
            host: AvailabilityV1::unavailable("api_unavailable"),
            cpu: AvailabilityV1::unavailable("counter_missing"),
            memory: AvailabilityV1::available(
                1,
                0,
                MemoryV1 {
                    total_bytes: 16 * 1024 * 1024 * 1024,
                    available_bytes: 8 * 1024 * 1024 * 1024,
                    used_bytes: 8 * 1024 * 1024 * 1024,
                    commit_used_bytes: None,
                    commit_limit_bytes: None,
                },
            ),
            volumes: AvailabilityV1::unavailable("counter_missing"),
            network: AvailabilityV1::unavailable("counter_missing"),
            disk_activity: AvailabilityV1::unavailable("counter_missing"),
            power: AvailabilityV1::unavailable("counter_missing"),
            gpu: AvailabilityV1::unavailable("sensor_missing"),
            thermal: AvailabilityV1::unsupported("platform_unsupported"),
            processes: AvailabilityV1::available(
                1,
                0,
                ProcessesV1 {
                    items,
                    enumerated_count: count,
                    returned_count: count,
                    requested_limit: 8,
                    enumeration_ceiling: 8,
                    detail_budget_ms: 150,
                    truncated_by_limit: false,
                    budget_exhausted: false,
                },
            ),
            unsupported_capabilities: Vec::new(),
        }
    }

    fn process(pid: u32, name: &str, cpu: u32, private: u64) -> devsweep_core::status::ProcessV1 {
        devsweep_core::status::ProcessV1 {
            pid,
            name: name.to_string(),
            cpu_basis_points_of_one_logical_core: cpu,
            sustained_cpu_since_unix_ms: None,
            private_bytes: private,
            read_bytes_per_second: 2048,
            write_bytes_per_second: 0,
        }
    }

    #[test]
    fn a_picked_process_explanation_is_local_and_grants_no_authority() {
        use crate::copy::Locale;
        use crate::shell::Session;

        assert_eq!(process_class("LSASS.EXE"), ProcessClass::Critical);
        assert_eq!(process_class("explorer.exe"), ProcessClass::Shared);
        assert_eq!(process_class("System"), ProcessClass::System);
        assert_eq!(process_class("code.exe"), ProcessClass::Unlisted);

        let snapshot = snapshot_with_processes(vec![
            process(4, "System", 0, 0),
            process(812, "lsass.exe", 1_500, 64 * 1024 * 1024),
            process(4242, "code.exe", 23_000, 1024 * 1024 * 1024),
        ]);
        let busy = ProcessPick {
            pid: 4242,
            name: "code.exe".to_string(),
        }
        .find(&snapshot)
        .expect("listed");
        let lines = process_explanation(Locale::En, busy, &snapshot);
        let text = lines.join("\n");
        assert!(text.contains("Not on DevSweep's protected list"), "{text}");
        assert!(text.contains("about 2.3 logical cores"), "{text}");
        assert!(
            text.contains("6.2% of 16.0 GiB") || text.contains("% of 16"),
            "{text}"
        );
        assert!(
            text.contains("fresh identity check and separate confirmation"),
            "{text}"
        );
        for verb in ["terminate", "kill", "End task"] {
            assert!(!text.contains(verb), "{verb} in {text}");
        }

        let core = ProcessPick {
            pid: 812,
            name: "lsass.exe".to_string(),
        }
        .find(&snapshot)
        .expect("listed");
        let zh = process_explanation(Locale::ZhCn, core, &snapshot).join("\n");
        assert!(zh.contains("Windows 核心进程"), "{zh}");
        assert!(zh.contains("一个逻辑核心的 15.0%"), "{zh}");

        // A reused PID under another name is not the picked process.
        let reused = ProcessPick {
            pid: 4242,
            name: "other.exe".to_string(),
        };
        assert!(reused.find(&snapshot).is_none());

        assert_eq!(
            process_count_line(Locale::En, &snapshot, 3).as_deref(),
            Some("System: 3 processes · Sample: 3 · Showing: 3")
        );
        let mut truncated = snapshot.clone();
        if let AvailabilityV1::Available { value, .. } = &mut truncated.processes {
            value.enumerated_count = 212;
            value.truncated_by_limit = true;
        }
        let line = process_count_line(Locale::ZhCn, &truncated, 2).expect("count");
        assert!(
            line.contains("显示：2") && line.contains("采样：3") && line.contains("212"),
            "{line}"
        );

        let mut session = Session::unbacked();
        session.status_toggle_process(busy);
        assert_eq!(session.status_picked_process().map(|p| p.pid), Some(4242));
        session.status_toggle_process(busy);
        assert!(
            session.status_picked_process().is_none(),
            "a second pick closes"
        );
        session.status_toggle_process(core);
        session.status_clear_process();
        assert!(session.status_picked_process().is_none());
    }
}
