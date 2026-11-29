//! Bilingual Status V1 human renderer over the frozen snapshot DTO.

use devsweep_core::status::{
    AcState, AvailabilityV1, DiskActivityV1, GpuV1, HealthExplanationV1, HostV1, KeepAwakeStatusV1,
    NetworkKind, PowerV1, ProcessTerminationPreviewV1, ProcessTerminationReportV1, ProcessesV1,
    StatusEventV1, StatusSnapshotV1, TerminalReason, ThermalV1, UnsupportedCode,
};

use super::render;
use crate::i18n::{CatalogueError, Locale, format_binary_bytes};

#[cfg(test)]
pub(super) struct Route;

pub(crate) fn snapshot(
    locale: Locale,
    snapshot: &StatusSnapshotV1,
) -> Result<String, CatalogueError> {
    let mut lines = vec![render(
        locale,
        "status.v1.snapshot.title",
        &[("id", snapshot.snapshot_id.as_str())],
        None,
    )?];
    lines.extend(render_host(
        locale,
        &snapshot.host,
        snapshot.sampled_at_unix_ms,
    )?);
    lines.push(render_cpu(locale, &snapshot.cpu)?);
    lines.push(render_memory(locale, &snapshot.memory)?);
    lines.extend(render_volumes(locale, &snapshot.volumes)?);
    lines.extend(render_network(locale, &snapshot.network)?);
    lines.push(render_disk_activity(locale, &snapshot.disk_activity)?);
    lines.push(render_power(locale, &snapshot.power)?);
    lines.extend(render_gpu(locale, &snapshot.gpu)?);
    lines.extend(render_thermal(locale, &snapshot.thermal)?);
    lines.extend(render_processes(locale, &snapshot.processes)?);
    if !snapshot.unsupported_capabilities.is_empty() {
        let codes = snapshot
            .unsupported_capabilities
            .iter()
            .map(|capability| unsupported_code(capability.code))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(render(
            locale,
            "status.v1.unsupported",
            &[("codes", &codes)],
            None,
        )?);
    }
    Ok(lines.join("\n"))
}

fn unsupported_code(code: UnsupportedCode) -> &'static str {
    match code {
        UnsupportedCode::GpuUtilization => "gpu_utilization",
        UnsupportedCode::Vram => "vram",
        UnsupportedCode::Thermal => "thermal",
        UnsupportedCode::Fan => "fan",
        UnsupportedCode::Smart => "smart",
        UnsupportedCode::PhysicalDiskActivity => "physical_disk_activity",
        UnsupportedCode::CpuFrequency => "cpu_frequency",
        UnsupportedCode::BatteryHealth => "battery_health",
        UnsupportedCode::BatteryCycleCount => "battery_cycle_count",
        UnsupportedCode::BatteryRate => "battery_rate",
        UnsupportedCode::GpuName => "gpu_name",
    }
}

fn render_host(
    locale: Locale,
    host: &AvailabilityV1<HostV1>,
    sampled_at_unix_ms: u64,
) -> Result<Vec<String>, CatalogueError> {
    match host {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let mut lines = vec![render(
                locale,
                "status.v1.host",
                &[
                    ("cpu", value.cpu_model.as_deref().unwrap_or("-")),
                    ("os", value.os_version.as_deref().unwrap_or("-")),
                ],
                None,
            )?];
            if let Some(minutes) = value
                .boot_time_unix_ms
                .and_then(|boot| sampled_at_unix_ms.checked_sub(boot))
                .map(|uptime_ms| uptime_ms / 60_000)
            {
                lines.push(render(
                    locale,
                    "status.v1.host.uptime",
                    &[
                        ("hours", &(minutes / 60).to_string()),
                        ("minutes", &(minutes % 60).to_string()),
                    ],
                    None,
                )?);
            }
            if let AvailabilityV1::Partial { reason_codes, .. } = host {
                lines.push(render(
                    locale,
                    "status.v1.group.partial",
                    &[("group", "host"), ("reasons", &reason_codes.join(","))],
                    None,
                )?);
            }
            Ok(lines)
        }
        other => Ok(vec![tagged_group(locale, "host", other)?]),
    }
}

fn render_disk_activity(
    locale: Locale,
    disk: &AvailabilityV1<DiskActivityV1>,
) -> Result<String, CatalogueError> {
    match disk {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let line = render(
                locale,
                "status.v1.disk_activity",
                &[
                    ("read", &format_binary_bytes(value.read_bytes_per_second)),
                    ("write", &format_binary_bytes(value.write_bytes_per_second)),
                ],
                None,
            )?;
            suffix_partial(locale, "disk_activity", disk, line)
        }
        other => tagged_group(locale, "disk_activity", other),
    }
}

pub(crate) fn live_started(
    locale: Locale,
    interval_ms: u32,
    process_limit: u32,
) -> Result<String, CatalogueError> {
    let interval = (interval_ms / 1_000).to_string();
    let limit = process_limit.to_string();
    render(
        locale,
        "status.v1.live.started",
        &[("interval", &interval), ("limit", &limit)],
        None,
    )
}

pub(crate) fn live_skipped(locale: Locale, skipped_total: u64) -> Result<String, CatalogueError> {
    let total = skipped_total.to_string();
    render(locale, "status.v1.live.skipped", &[("total", &total)], None)
}

pub(crate) fn live_stopped(
    locale: Locale,
    reason: TerminalReason,
) -> Result<String, CatalogueError> {
    let reason = match reason {
        TerminalReason::Completed => "completed",
        TerminalReason::Canceled => "canceled",
        TerminalReason::BrokenPipe => "broken_pipe",
        TerminalReason::ProducerError => "producer_error",
    };
    render(
        locale,
        "status.v1.live.stopped",
        &[("reason", reason)],
        None,
    )
}

pub(crate) fn health(
    locale: Locale,
    explanation: &HealthExplanationV1,
) -> Result<String, CatalogueError> {
    let mut lines = vec![render(locale, "status.v1.health.title", &[], None)?];
    for evidence in &explanation.evidence {
        let reason = evidence.reason_code.as_deref().unwrap_or("-");
        lines.push(render(
            locale,
            "status.v1.health.line",
            &[
                ("reason", reason),
                ("state", evidence.state.as_str()),
                ("subject", evidence.subject.as_str()),
                ("text", evidence.text.as_str()),
            ],
            None,
        )?);
    }
    Ok(lines.join("\n"))
}

pub(crate) fn process_preview(
    locale: Locale,
    preview: &ProcessTerminationPreviewV1,
) -> Result<String, CatalogueError> {
    let pid = preview.pid.to_string();
    let data_loss = render(locale, "status.v1.process.data_loss", &[], None)?;
    render(
        locale,
        "status.v1.process.preview",
        &[
            ("created", preview.creation_time_filetime.as_str()),
            ("data_loss", &data_loss),
            ("pid", pid.as_str()),
            ("name", &preview.name),
            ("digest", &preview.digest),
        ],
        None,
    )
}

pub(crate) fn process_report(
    locale: Locale,
    report: &ProcessTerminationReportV1,
) -> Result<String, CatalogueError> {
    let pid = report.pid.to_string();
    let outcome = if report.outcome == "terminated" {
        render(locale, "status.v1.process.terminated", &[], None)?
    } else {
        report.outcome.clone()
    };
    render(
        locale,
        "status.v1.process.report",
        &[("outcome", &outcome), ("pid", pid.as_str())],
        None,
    )
}

pub(crate) fn keep_awake(
    locale: Locale,
    endpoint: &str,
    lease: &KeepAwakeStatusV1,
) -> Result<String, CatalogueError> {
    let remaining = lease.remaining_ms.to_string();
    render(
        locale,
        "status.v1.keep_awake.lease",
        &[
            ("endpoint", endpoint),
            ("owner", lease.owner.as_str()),
            ("remaining", remaining.as_str()),
            ("state", lease.state.as_str()),
            ("token", lease.token.as_str()),
        ],
        None,
    )
}

pub(crate) fn live_event(
    locale: Locale,
    event: &StatusEventV1,
) -> Result<Option<String>, CatalogueError> {
    match event {
        StatusEventV1::Started { data, .. } => Ok(Some(live_started(
            locale,
            data.interval_ms,
            data.process_limit,
        )?)),
        StatusEventV1::Snapshot { data, .. } => Ok(Some(snapshot(locale, data.as_ref())?)),
        StatusEventV1::TickSkipped { data, .. } => {
            Ok(Some(live_skipped(locale, data.skipped_total)?))
        }
        StatusEventV1::Terminal { data, .. } => Ok(Some(live_stopped(locale, data.reason)?)),
    }
}

fn render_cpu(
    locale: Locale,
    cpu: &AvailabilityV1<devsweep_core::status::CpuV1>,
) -> Result<String, CatalogueError> {
    match cpu {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let percent = basis_points(value.system_utilization_basis_points);
            let line = match value.frequency_mhz {
                Some(mhz) => render(
                    locale,
                    "status.v1.cpu.frequency",
                    &[("mhz", &mhz.to_string()), ("percent", &percent)],
                    None,
                )?,
                None => render(locale, "status.v1.cpu", &[("percent", &percent)], None)?,
            };
            suffix_partial(locale, "cpu", cpu, line)
        }
        other => tagged_group(locale, "cpu", other),
    }
}

fn render_memory(
    locale: Locale,
    memory: &AvailabilityV1<devsweep_core::status::MemoryV1>,
) -> Result<String, CatalogueError> {
    match memory {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let mut line = render(
                locale,
                "status.v1.memory",
                &[
                    ("used", &format_binary_bytes(value.used_bytes)),
                    ("total", &format_binary_bytes(value.total_bytes)),
                    ("available", &format_binary_bytes(value.available_bytes)),
                ],
                None,
            )?;
            if let (Some(used), Some(limit)) = (value.commit_used_bytes, value.commit_limit_bytes) {
                line.push('\n');
                line.push_str(&render(
                    locale,
                    "status.v1.memory.commit",
                    &[
                        ("used", &format_binary_bytes(used)),
                        ("limit", &format_binary_bytes(limit)),
                    ],
                    None,
                )?);
            }
            suffix_partial(locale, "memory", memory, line)
        }
        other => tagged_group(locale, "memory", other),
    }
}

fn render_volumes(
    locale: Locale,
    volumes: &AvailabilityV1<devsweep_core::status::VolumesV1>,
) -> Result<Vec<String>, CatalogueError> {
    match volumes {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let mut lines = Vec::new();
            if let AvailabilityV1::Partial { reason_codes, .. } = volumes {
                lines.push(render(
                    locale,
                    "status.v1.group.partial",
                    &[("group", "volumes"), ("reasons", &reason_codes.join(","))],
                    None,
                )?);
            }
            for volume in &value.items {
                let mount = volume
                    .mount_points
                    .first()
                    .map(String::as_str)
                    .unwrap_or("-");
                lines.push(render(
                    locale,
                    "status.v1.volume.item",
                    &[
                        ("mount", mount),
                        ("available", &format_binary_bytes(volume.available_bytes)),
                        ("total", &format_binary_bytes(volume.total_bytes)),
                    ],
                    None,
                )?);
            }
            Ok(lines)
        }
        other => Ok(vec![tagged_group(locale, "volumes", other)?]),
    }
}

fn render_network(
    locale: Locale,
    network: &AvailabilityV1<devsweep_core::status::NetworkV1>,
) -> Result<Vec<String>, CatalogueError> {
    match network {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let mut lines = Vec::new();
            if let AvailabilityV1::Partial { reason_codes, .. } = network {
                lines.push(render(
                    locale,
                    "status.v1.group.partial",
                    &[("group", "network"), ("reasons", &reason_codes.join(","))],
                    None,
                )?);
            }
            for interface in &value.interfaces {
                let rx = format_binary_bytes(interface.rx_bytes_per_second);
                let tx = format_binary_bytes(interface.tx_bytes_per_second);
                lines.push(match interface.kind {
                    Some(kind) => {
                        let kind = render(locale, network_kind_key(kind), &[], None)?;
                        render(
                            locale,
                            "status.v1.network.item.kind",
                            &[
                                ("kind", &kind),
                                ("name", interface.name.as_str()),
                                ("rx", &rx),
                                ("tx", &tx),
                            ],
                            None,
                        )?
                    }
                    None => render(
                        locale,
                        "status.v1.network.item",
                        &[("name", interface.name.as_str()), ("rx", &rx), ("tx", &tx)],
                        None,
                    )?,
                });
            }
            Ok(lines)
        }
        other => Ok(vec![tagged_group(locale, "network", other)?]),
    }
}

fn network_kind_key(kind: NetworkKind) -> &'static str {
    match kind {
        NetworkKind::Ethernet => "status.v1.network.kind.ethernet",
        NetworkKind::Wireless => "status.v1.network.kind.wireless",
        NetworkKind::Other => "status.v1.network.kind.other",
    }
}

fn render_power(locale: Locale, power: &AvailabilityV1<PowerV1>) -> Result<String, CatalogueError> {
    match power {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let ac_key = match value.ac_state {
                AcState::Online => "status.v1.ac.online",
                AcState::Offline => "status.v1.ac.offline",
                AcState::Unknown => "status.v1.ac.unknown",
            };
            let ac = render(locale, ac_key, &[], None)?;
            let mut line = render(locale, "status.v1.power.ac", &[("ac", &ac)], None)?;
            if value.battery_present {
                let percent = value
                    .charge_basis_points
                    .map(basis_points)
                    .unwrap_or_else(|| "-".into());
                let remaining = value
                    .remaining_seconds
                    .map(|seconds| seconds.to_string())
                    .unwrap_or_else(|| "-".into());
                line.push('\n');
                line.push_str(&render(
                    locale,
                    "status.v1.power.battery",
                    &[("percent", &percent), ("remaining", &remaining)],
                    None,
                )?);
                let health = value
                    .full_charge_basis_points
                    .map(basis_points)
                    .unwrap_or_else(|| "-".into());
                let cycles = value
                    .cycle_count
                    .map(|count| count.to_string())
                    .unwrap_or_else(|| "-".into());
                let rate = value
                    .rate_milliwatts
                    .map(milliwatts_as_watts)
                    .unwrap_or_else(|| "-".into());
                line.push('\n');
                line.push_str(&render(
                    locale,
                    "status.v1.power.battery_detail",
                    &[("cycles", &cycles), ("health", &health), ("rate", &rate)],
                    None,
                )?);
            } else {
                line.push('\n');
                line.push_str(&render(locale, "status.v1.power.no_battery", &[], None)?);
            }
            suffix_partial(locale, "power", power, line)
        }
        other => tagged_group(locale, "power", other),
    }
}

fn render_gpu(locale: Locale, gpu: &AvailabilityV1<GpuV1>) -> Result<Vec<String>, CatalogueError> {
    match gpu {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let mut lines = value
                .adapters
                .iter()
                .map(|adapter| {
                    let percent = basis_points(adapter.utilization_basis_points);
                    match adapter.name.as_deref() {
                        Some(name) => render(
                            locale,
                            "status.v1.gpu.adapter.named",
                            &[
                                ("adapter", adapter.adapter_id.as_str()),
                                ("name", name),
                                ("percent", &percent),
                            ],
                            None,
                        ),
                        None => render(
                            locale,
                            "status.v1.gpu.adapter",
                            &[
                                ("adapter", adapter.adapter_id.as_str()),
                                ("percent", &percent),
                            ],
                            None,
                        ),
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            if let AvailabilityV1::Partial { reason_codes, .. } = gpu {
                lines.push(render(
                    locale,
                    "status.v1.group.partial",
                    &[("group", "gpu"), ("reasons", &reason_codes.join(","))],
                    None,
                )?);
            }
            Ok(lines)
        }
        other => Ok(vec![tagged_group(locale, "gpu", other)?]),
    }
}

fn render_thermal(
    locale: Locale,
    thermal: &AvailabilityV1<ThermalV1>,
) -> Result<Vec<String>, CatalogueError> {
    match thermal {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let mut lines = value
                .zones
                .iter()
                .map(|zone| {
                    render(
                        locale,
                        "status.v1.thermal.zone",
                        &[
                            ("zone", zone.zone_id.as_str()),
                            ("celsius", &tenths(zone.temperature_tenths_celsius)),
                        ],
                        None,
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            if let AvailabilityV1::Partial { reason_codes, .. } = thermal {
                lines.push(render(
                    locale,
                    "status.v1.group.partial",
                    &[("group", "thermal"), ("reasons", &reason_codes.join(","))],
                    None,
                )?);
            }
            Ok(lines)
        }
        other => Ok(vec![tagged_group(locale, "thermal", other)?]),
    }
}

fn render_processes(
    locale: Locale,
    processes: &AvailabilityV1<ProcessesV1>,
) -> Result<Vec<String>, CatalogueError> {
    match processes {
        AvailabilityV1::Available { value, .. } | AvailabilityV1::Partial { value, .. } => {
            let mut lines = vec![render(
                locale,
                "status.v1.process.summary",
                &[
                    ("returned", &value.returned_count.to_string()),
                    ("enumerated", &value.enumerated_count.to_string()),
                    ("limit", &value.requested_limit.to_string()),
                ],
                None,
            )?];
            if let AvailabilityV1::Partial { reason_codes, .. } = processes {
                lines.push(render(
                    locale,
                    "status.v1.group.partial",
                    &[("group", "processes"), ("reasons", &reason_codes.join(","))],
                    None,
                )?);
            }
            for process in &value.items {
                lines.push(render(
                    locale,
                    "status.v1.process.item",
                    &[
                        ("name", process.name.as_str()),
                        ("pid", &process.pid.to_string()),
                        (
                            "percent",
                            &basis_points(process.cpu_basis_points_of_one_logical_core),
                        ),
                        ("memory", &format_binary_bytes(process.private_bytes)),
                    ],
                    None,
                )?);
                if let Some(since) = process.sustained_cpu_since_unix_ms {
                    lines.push(render(
                        locale,
                        "status.v1.process.sustained",
                        &[("since", &since.to_string())],
                        None,
                    )?);
                }
            }
            Ok(lines)
        }
        other => Ok(vec![tagged_group(locale, "processes", other)?]),
    }
}

fn tagged_group<T>(
    locale: Locale,
    group: &str,
    availability: &AvailabilityV1<T>,
) -> Result<String, CatalogueError> {
    match availability {
        AvailabilityV1::Unavailable { reason_code, .. } => render(
            locale,
            "status.v1.group.unavailable",
            &[("group", group), ("reason", reason_code)],
            None,
        ),
        AvailabilityV1::PermissionDenied { reason_code, .. } => render(
            locale,
            "status.v1.group.permission_denied",
            &[("group", group), ("reason", reason_code)],
            None,
        ),
        AvailabilityV1::Unsupported { reason_code, .. } => render(
            locale,
            "status.v1.group.unsupported",
            &[("group", group), ("reason", reason_code)],
            None,
        ),
        AvailabilityV1::Partial { reason_codes, .. } => render(
            locale,
            "status.v1.group.partial",
            &[("group", group), ("reasons", &reason_codes.join(","))],
            None,
        ),
        AvailabilityV1::Available { .. } => Ok(group.to_string()),
    }
}

fn suffix_partial<T>(
    locale: Locale,
    group: &str,
    availability: &AvailabilityV1<T>,
    line: String,
) -> Result<String, CatalogueError> {
    if let AvailabilityV1::Partial { reason_codes, .. } = availability {
        let tag = render(
            locale,
            "status.v1.group.partial",
            &[("group", group), ("reasons", &reason_codes.join(","))],
            None,
        )?;
        Ok(format!("{line}\n{tag}"))
    } else {
        Ok(line)
    }
}

fn basis_points(points: u32) -> String {
    format!("{}.{:02}", points / 100, points % 100)
}

fn milliwatts_as_watts(milliwatts: i32) -> String {
    let sign = if milliwatts < 0 { "-" } else { "" };
    let magnitude = milliwatts.unsigned_abs();
    format!("{sign}{}.{:02}", magnitude / 1_000, magnitude % 1_000 / 10)
}

fn tenths(value: i32) -> String {
    let sign = if value < 0 { "-" } else { "" };
    let magnitude = value.unsigned_abs();
    format!("{sign}{}.{}", magnitude / 10, magnitude % 10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use devsweep_core::status::{
        CpuV1, GpuAdapterV1, MemoryV1, PowerV1, ProcessV1, ProcessesV1, ThermalZoneV1,
        unsupported_capabilities,
    };

    fn present_battery() -> PowerV1 {
        PowerV1 {
            battery_present: true,
            ac_state: AcState::Offline,
            charge_basis_points: Some(9_500),
            remaining_seconds: Some(3_600),
            full_charge_basis_points: Some(10_000),
            cycle_count: None,
            rate_milliwatts: Some(-12_345),
        }
    }

    fn fixture() -> StatusSnapshotV1 {
        StatusSnapshotV1 {
            snapshot_id: "snapshot-fixture".into(),
            sampled_at_unix_ms: 1,
            sample_window_ms: 500,
            logical_processor_count: 8,
            host: AvailabilityV1::partial(
                1,
                0,
                HostV1 {
                    cpu_model: Some("Fixture CPU".into()),
                    os_version: None,
                    boot_time_unix_ms: None,
                },
                vec![
                    "os_version_unavailable".into(),
                    "boot_time_unavailable".into(),
                ],
            ),
            cpu: AvailabilityV1::available(
                1,
                0,
                CpuV1 {
                    system_utilization_basis_points: 4_321,
                    frequency_mhz: None,
                },
            ),
            memory: AvailabilityV1::available(
                1,
                0,
                MemoryV1 {
                    total_bytes: 1_024,
                    available_bytes: 512,
                    used_bytes: 512,
                    commit_used_bytes: None,
                    commit_limit_bytes: None,
                },
            ),
            volumes: AvailabilityV1::unsupported("not_supported_v1"),
            network: AvailabilityV1::unavailable("fixture"),
            disk_activity: AvailabilityV1::unavailable("counter_missing"),
            power: AvailabilityV1::available(
                1,
                0,
                PowerV1 {
                    battery_present: false,
                    ac_state: AcState::Online,
                    charge_basis_points: None,
                    remaining_seconds: None,
                    full_charge_basis_points: None,
                    cycle_count: None,
                    rate_milliwatts: None,
                },
            ),
            gpu: AvailabilityV1::available(
                1,
                0,
                GpuV1 {
                    adapters: vec![GpuAdapterV1 {
                        adapter_id: "luid_0x0_0x1_phys_0".into(),
                        utilization_basis_points: 1_250,
                        name: None,
                    }],
                },
            ),
            thermal: AvailabilityV1::unavailable("counter_missing"),
            processes: AvailabilityV1::partial(
                1,
                0,
                ProcessesV1 {
                    items: vec![ProcessV1 {
                        pid: 42,
                        name: "fixture.exe".into(),
                        cpu_basis_points_of_one_logical_core: 12_500,
                        sustained_cpu_since_unix_ms: None,
                        private_bytes: 1_024,
                        read_bytes_per_second: 0,
                        write_bytes_per_second: 0,
                    }],
                    enumerated_count: 20,
                    returned_count: 1,
                    requested_limit: 15,
                    enumeration_ceiling: 4_096,
                    detail_budget_ms: 150,
                    truncated_by_limit: true,
                    budget_exhausted: false,
                },
                vec!["process_limit".into()],
            ),
            unsupported_capabilities: Vec::new(),
        }
    }

    #[test]
    fn bilingual_snapshot_keeps_privacy_and_availability() {
        let document = fixture();
        let english = snapshot(Locale::En, &document).unwrap();
        let chinese = snapshot(Locale::ZhCn, &document).unwrap();
        assert!(english.contains("CPU: 43.21%"));
        assert!(english.contains("No battery present"));
        assert!(english.contains("fixture.exe"));
        assert!(english.contains("process_limit"));
        assert!(chinese.contains("无电池"));
        assert!(chinese.contains("fixture.exe"));
        assert!(english.contains("GPU luid_0x0_0x1_phys_0: 12.50%"));
        assert!(english.contains("thermal: unavailable (counter_missing)"));
        assert!(chinese.contains("GPU luid_0x0_0x1_phys_0：12.50%"));
        for text in [english, chinese] {
            assert!(!text.contains("cmdline"));
            assert!(!text.contains("CleanupPlan"));
        }
    }

    #[test]
    fn thermal_rows_use_tenths_of_a_degree_and_missing_gpu_is_not_zero() {
        let mut document = fixture();
        document.gpu = AvailabilityV1::unavailable("counter_missing");
        document.thermal = AvailabilityV1::available(
            1,
            0,
            ThermalV1 {
                zones: vec![
                    ThermalZoneV1 {
                        zone_id: "TZ00".into(),
                        temperature_tenths_celsius: 279,
                    },
                    ThermalZoneV1 {
                        zone_id: "COLD".into(),
                        temperature_tenths_celsius: -5,
                    },
                ],
            },
        );
        document.unsupported_capabilities = unsupported_capabilities(&document);
        let english = snapshot(Locale::En, &document).unwrap();
        assert!(english.contains("Temperature TZ00: 27.9 °C"));
        assert!(english.contains("Temperature COLD: -0.5 °C"));
        assert!(english.contains("gpu: unavailable (counter_missing)"));
        assert!(!english.contains("GPU luid"));
        assert!(english.contains("Not measured: gpu_utilization, vram, fan, smart"));
    }

    #[test]
    fn new_fields_render_in_both_languages_or_name_their_gap() {
        let mut document = fixture();
        document.sampled_at_unix_ms = 1_000 + 3 * 3_600_000 + 25 * 60_000 + 59_000;
        document.host = AvailabilityV1::available(
            1,
            0,
            HostV1 {
                cpu_model: Some("Intel(R) Core(TM) Ultra 9 275HX".into()),
                os_version: Some("10.0.26300.9974 (26H2)".into()),
                boot_time_unix_ms: Some(1_000),
            },
        );
        document.cpu = AvailabilityV1::available(
            1,
            0,
            CpuV1 {
                system_utilization_basis_points: 4_321,
                frequency_mhz: Some(4_442),
            },
        );
        document.memory = AvailabilityV1::available(
            1,
            0,
            MemoryV1 {
                total_bytes: 1_024,
                available_bytes: 512,
                used_bytes: 512,
                commit_used_bytes: Some(2_048),
                commit_limit_bytes: Some(4_096),
            },
        );
        document.network = AvailabilityV1::available(
            1,
            0,
            devsweep_core::status::NetworkV1 {
                interval_ms: 1_000,
                interfaces: vec![devsweep_core::status::NetworkInterfaceV1 {
                    interface_luid: "1".into(),
                    name: "WLAN".into(),
                    rx_bytes_per_second: 2_048,
                    tx_bytes_per_second: 1_024,
                    kind: Some(NetworkKind::Wireless),
                }],
            },
        );
        document.disk_activity = AvailabilityV1::available(
            1,
            0,
            DiskActivityV1 {
                read_bytes_per_second: 1_048_576,
                write_bytes_per_second: 0,
            },
        );
        document.power = AvailabilityV1::available(1, 0, present_battery());
        if let AvailabilityV1::Available { value, .. } = &mut document.gpu {
            value.adapters[0].name = Some("Fixture GPU".into());
        }
        document.unsupported_capabilities = unsupported_capabilities(&document);
        let english = snapshot(Locale::En, &document).unwrap();
        let chinese = snapshot(Locale::ZhCn, &document).unwrap();
        for expected in [
            "Host: Intel(R) Core(TM) Ultra 9 275HX; OS 10.0.26300.9974 (26H2)",
            "Uptime: 3 h 25 min",
            "CPU: 43.21% at 4442 MHz",
            "Commit: 2.0 KiB of 4.0 KiB",
            "WLAN (Wi-Fi): rx",
            "Disk activity: read 1.0 MiB/s, write 0 B/s",
            "Battery health: 100.00% of design; cycles -; rate -12.34 W",
            "GPU Fixture GPU (luid_0x0_0x1_phys_0): 12.50%",
            "Not measured: vram, thermal, fan, smart, battery_cycle_count",
        ] {
            assert!(
                english.contains(expected),
                "missing {expected:?} in\n{english}"
            );
        }
        for expected in [
            "主机：Intel(R) Core(TM) Ultra 9 275HX；系统 10.0.26300.9974 (26H2)",
            "已运行：3 小时 25 分钟",
            "CPU：43.21%，频率 4442 MHz",
            "WLAN（无线）：接收",
            "磁盘活动：读取",
            "电池健康：设计容量的 100.00%；循环 - 次；功率 -12.34 W",
            "GPU Fixture GPU（luid_0x0_0x1_phys_0）：12.50%",
            "未测量：vram, thermal, fan, smart, battery_cycle_count",
        ] {
            assert!(
                chinese.contains(expected),
                "missing {expected:?} in\n{chinese}"
            );
        }

        let gaps = snapshot(Locale::En, &fixture()).unwrap();
        assert!(gaps.contains("Host: Fixture CPU; OS -"));
        assert!(gaps.contains("host: partial (os_version_unavailable,boot_time_unavailable)"));
        assert!(gaps.contains("disk_activity: unavailable (counter_missing)"));
        assert!(!gaps.contains("Uptime"));
        assert!(!gaps.contains("Commit"));
        assert!(gaps.contains("CPU: 43.21%\n"));
        assert_eq!(milliwatts_as_watts(0), "0.00");
        assert_eq!(milliwatts_as_watts(4_005), "4.00");
    }
}
