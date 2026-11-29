//! Bilingual Analyze human renderer over the V1 snapshot.

use devsweep_core::analysis::{
    AnalyzeCompleteness, AnalyzeEvidence, AnalyzeExplainV1, AnalyzeLargestV1, AnalyzeListV1,
    AnalyzeRootsV1, AnalyzeSnapshotV1, AnalyzeVolumeCapacityV1,
};

use super::render;
use crate::i18n::{CatalogueError, Locale, format_binary_bytes, sanitize_terminal_data};

#[cfg(test)]
pub(super) struct Route;

pub(crate) fn comparison(
    locale: Locale,
    report: &devsweep_core::analysis::AnalyzeComparisonV1,
) -> Result<String, CatalogueError> {
    use devsweep_core::analysis::AnalyzeDifference;
    let label = |key: &str| render(locale, &format!("analyze.compare.{key}"), &[], None);
    let mut lines = vec![sanitize_terminal_data(&report.root)];
    for (key, coverage) in [("before", report.before), ("after", report.after)] {
        let state = label(match coverage.completeness {
            AnalyzeCompleteness::Complete => "complete",
            AnalyzeCompleteness::PartialBudget => "partial_budget",
            AnalyzeCompleteness::Canceled => "canceled",
        })?;
        let evidence = label(match coverage.root_evidence {
            AnalyzeEvidence::Complete => "complete",
            AnalyzeEvidence::Incomplete => "incomplete",
            AnalyzeEvidence::Unknown => "unknown",
        })?;
        lines.push(render(
            locale,
            &format!("analyze.compare.{key}"),
            &[
                ("state", &state),
                ("evidence", &evidence),
                ("warnings", &coverage.warnings.to_string()),
            ],
            None,
        )?);
    }
    for row in &report.rows {
        let change = label(match row.change {
            AnalyzeDifference::Added => "added",
            AnalyzeDifference::Removed => "removed",
            AnalyzeDifference::Changed => "changed",
            AnalyzeDifference::Incomparable => "incomparable",
        })?;
        let delta = row
            .delta_bytes
            .map(|n| format!("  {n:+} B"))
            .unwrap_or_default();
        lines.push(format!(
            "{change}  {}{delta}",
            sanitize_terminal_data(&row.path)
        ));
    }
    if report.truncated {
        lines.push(label("limited")?);
    }
    if report.rows.is_empty() {
        lines.push(label("empty")?);
    }
    Ok(lines.join("\n"))
}

pub(crate) fn scan_snapshot(
    locale: Locale,
    snapshot: &AnalyzeSnapshotV1,
) -> Result<String, CatalogueError> {
    let count = snapshot.nodes.len().to_string();
    let bytes = format_binary_bytes(snapshot.root_node().map(|node| node.bytes).unwrap_or(0));
    let status_key = match snapshot.completeness {
        AnalyzeCompleteness::Complete => "analyze.v1.scan.complete",
        AnalyzeCompleteness::PartialBudget => "analyze.v1.scan.partial",
        AnalyzeCompleteness::Canceled => "analyze.v1.scan.canceled",
    };
    Ok([
        render(
            locale,
            "analyze.v1.scan.root",
            &[("path", snapshot.root.normalized.as_str())],
            None,
        )?,
        render(
            locale,
            status_key,
            &[("count", &count), ("bytes", &bytes)],
            None,
        )?,
    ]
    .join("\n"))
}

pub(crate) fn overview(
    locale: Locale,
    report: &devsweep_core::analysis::AnalyzeOverviewV1,
) -> String {
    use devsweep_core::{analysis::OverviewSize, presentation_settings::PresentationLanguageTag};
    let language = match locale {
        Locale::En => PresentationLanguageTag::En,
        Locale::ZhCn => PresentationLanguageTag::ZhCn,
    };
    let mut lines = vec![
        match locale {
            Locale::En => "Storage overview",
            Locale::ZhCn => "空间占用概览",
        }
        .into(),
    ];
    for row in &report.rows {
        let amount = match row.size {
            OverviewSize::Measured { bytes } => format_binary_bytes(bytes),
            OverviewSize::LowerBound { bytes } => match locale {
                Locale::En => format!("at least {}", format_binary_bytes(bytes)),
                Locale::ZhCn => format!("至少 {}", format_binary_bytes(bytes)),
            },
            OverviewSize::Unknown => match locale {
                Locale::En => "unknown",
                Locale::ZhCn => "未知",
            }
            .into(),
        };
        let relation = if let Some(category) = row.included_in {
            match locale {
                Locale::En => format!("included in {}", category.label(language)),
                Locale::ZhCn => format!("已计入{}", category.label(language)),
            }
        } else if row.additive {
            match locale {
                Locale::En => "additive",
                Locale::ZhCn => "可相加",
            }
            .into()
        } else {
            match locale {
                Locale::En => "separate observation",
                Locale::ZhCn => "单独观察",
            }
            .into()
        };
        let owner = sanitize_terminal_data(row.rule_id.as_deref().unwrap_or(row.mode.as_str()));
        let path = row
            .path
            .as_deref()
            .map(|p| format!(" · {}", sanitize_terminal_data(&p.to_string_lossy())))
            .unwrap_or_default();
        lines.push(format!(
            "{} · {amount} · {relation} · {owner}{path}",
            row.location.label(language)
        ));
    }
    lines.join("\n")
}

pub(crate) fn roots(locale: Locale, report: &AnalyzeRootsV1) -> Result<String, CatalogueError> {
    let count = report.roots.len().to_string();
    let failed = report
        .roots
        .iter()
        .filter(|root| root.error.is_some())
        .count()
        .to_string();
    let mut lines = vec![render(
        locale,
        "analyze.cli.roots.summary",
        &[("count", count.as_str()), ("failed", failed.as_str())],
        None,
    )?];
    for root in &report.roots {
        if let Some(error) = root.error {
            let code = serde_json::to_value(error)
                .ok()
                .and_then(|value| value.as_str().map(str::to_string))
                .unwrap_or_else(|| "inaccessible".to_string());
            lines.push(render(
                locale,
                "analyze.cli.roots.error",
                &[("error", code.as_str()), ("path", root.input.as_str())],
                None,
            )?);
        } else {
            let volume = root.volume.as_deref().unwrap_or("unknown");
            lines.push(render(
                locale,
                "analyze.cli.roots.item",
                &[("path", root.input.as_str()), ("volume", volume)],
                None,
            )?);
            lines.push(match root.capacity {
                Some(AnalyzeVolumeCapacityV1::Available {
                    total_bytes,
                    available_bytes,
                }) => render(
                    locale,
                    "analyze.cli.roots.capacity",
                    &[
                        ("available", &format_binary_bytes(available_bytes)),
                        ("total", &format_binary_bytes(total_bytes)),
                    ],
                    None,
                )?,
                _ => render(locale, "analyze.cli.roots.capacity_unknown", &[], None)?,
            });
        }
    }
    Ok(lines.join("\n"))
}

fn unused(locale: Locale, timestamp: Option<u64>) -> Result<String, CatalogueError> {
    match devsweep_core::analysis::unused_days(timestamp, std::time::SystemTime::now()) {
        Some(days) => render(
            locale,
            "analyze.cli.unused.days",
            &[("days", &days.to_string())],
            None,
        ),
        None => render(locale, "analyze.cli.unused.unknown", &[], None),
    }
}

pub(crate) fn largest(locale: Locale, report: &AnalyzeLargestV1) -> Result<String, CatalogueError> {
    let mut lines = vec![render(
        locale,
        "analyze.cli.largest.scope",
        &[
            ("shown", &report.files.len().to_string()),
            ("count", &report.matching_files.to_string()),
        ],
        None,
    )?];
    let coverage = if report.scan_complete() {
        "analyze.cli.largest.complete"
    } else {
        "analyze.cli.largest.partial"
    };
    lines.push(render(locale, coverage, &[], None)?);
    for file in &report.files {
        let key = if file.evidence == AnalyzeEvidence::Complete {
            "analyze.cli.list.item"
        } else {
            "analyze.cli.largest.lower_bound"
        };
        let row = render(
            locale,
            key,
            &[
                ("node", &file.node_id.to_string()),
                ("name", &file.path),
                ("bytes", &format_binary_bytes(file.bytes)),
            ],
            None,
        )?;
        lines.push(format!(
            "{row} · {}",
            unused(locale, file.last_accessed_ms)?
        ));
    }
    Ok(lines.join("\n"))
}

pub(crate) fn clean_handoff(locale: Locale, rule: &str) -> String {
    let rule = sanitize_terminal_data(rule);
    match locale {
        Locale::En => format!("Review in Clean · {rule}"),
        Locale::ZhCn => format!("前往清理审阅 · {rule}"),
    }
}

pub(crate) fn list_children(
    locale: Locale,
    page: &AnalyzeListV1,
) -> Result<String, CatalogueError> {
    let parent = page.parent_id.to_string();
    let count = page.total_children.to_string();
    let shown = page.children.len().to_string();
    let mut lines = vec![render(
        locale,
        "analyze.cli.list.summary",
        &[
            ("count", count.as_str()),
            ("parent", parent.as_str()),
            ("shown", shown.as_str()),
        ],
        None,
    )?];
    for child in &page.children {
        let node = child.id.to_string();
        let bytes = format_binary_bytes(child.bytes);
        let row = render(
            locale,
            "analyze.cli.list.item",
            &[
                ("bytes", bytes.as_str()),
                (
                    "name",
                    &child.clean_rule_id.as_ref().map_or_else(
                        || child.name.clone(),
                        |rule| format!("{} · {}", child.name, clean_handoff(locale, rule)),
                    ),
                ),
                ("node", node.as_str()),
            ],
            None,
        )?;
        lines.push(format!(
            "{row} · {}",
            unused(locale, child.last_accessed_ms)?
        ));
    }
    Ok(lines.join("\n"))
}

pub(crate) fn explain(
    locale: Locale,
    explanation: &AnalyzeExplainV1,
) -> Result<String, CatalogueError> {
    let node = explanation.node_id.to_string();
    let class = serde_json::to_value(explanation.class)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".to_string());
    let supported = if explanation.lock.supported {
        "true"
    } else {
        "false"
    };
    let owners = explanation.lock.owners.len().to_string();
    let mut lines = vec![
        unused(locale, explanation.last_accessed_ms)?,
        render(
            locale,
            "analyze.cli.explain.line",
            &[("class", class.as_str()), ("node", node.as_str())],
            None,
        )?,
        render(
            locale,
            "analyze.cli.explain.lock",
            &[("count", owners.as_str()), ("supported", supported)],
            None,
        )?,
    ];
    if let Some(rule) = &explanation.clean_rule_id {
        lines.push(clean_handoff(locale, rule));
    }
    Ok(lines.join("\n"))
}

pub(crate) fn reveal(locale: Locale, node_id: u32) -> Result<String, CatalogueError> {
    let node = node_id.to_string();
    render(
        locale,
        "analyze.cli.reveal.opened",
        &[("node", node.as_str())],
        None,
    )
}

pub(crate) fn trash_preview(
    locale: Locale,
    preview: &devsweep_core::analysis::AnalyzeTrashStrictPreviewV1,
) -> Result<String, CatalogueError> {
    let count = preview.items.len().to_string();
    let refused = preview.refused.len().to_string();
    let mut lines = vec![render(
        locale,
        "analyze.cli.trash.preview",
        &[
            ("digest", preview.digest.as_str()),
            ("count", count.as_str()),
            ("refused", refused.as_str()),
        ],
        None,
    )?];
    for item in &preview.items {
        let node = item.node_id.to_string();
        let bytes = format_binary_bytes(item.bytes);
        lines.push(render(
            locale,
            "analyze.cli.trash.item",
            &[("node", node.as_str()), ("bytes", bytes.as_str())],
            None,
        )?);
    }
    for row in &preview.refused {
        if let Some(rule) = &row.rule_id {
            lines.push(format!(
                "#{} · {}",
                row.node_id,
                clean_handoff(locale, rule)
            ));
        }
    }
    if !preview.collapsed_node_ids.is_empty() {
        let ids = preview
            .collapsed_node_ids
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        lines.push(render(
            locale,
            "analyze.cli.trash.collapsed",
            &[("ids", ids.as_str())],
            None,
        )?);
    }
    Ok(lines.join("\n"))
}

pub(crate) fn trash_execute(
    locale: Locale,
    report: &devsweep_core::analysis::AnalyzeTrashStrictReportV1,
) -> Result<String, CatalogueError> {
    let count = report.moved_node_ids.len().to_string();
    render(
        locale,
        "analyze.cli.trash.execute",
        &[("count", count.as_str())],
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use devsweep_core::analysis::{ANALYZE_SNAPSHOT_VERSION, AnalyzeRootIdentity};

    fn empty_snapshot(completeness: AnalyzeCompleteness) -> AnalyzeSnapshotV1 {
        AnalyzeSnapshotV1 {
            version: ANALYZE_SNAPSHOT_VERSION,
            root: AnalyzeRootIdentity {
                input: "C:/root".to_string(),
                normalized: "C:/root".to_string(),
                volume: "vol".to_string(),
            },
            nodes: Vec::new(),
            warnings: Vec::new(),
            completeness,
            accounted_owned_bytes: 0,
        }
    }

    #[test]
    fn bilingual_snapshots_use_owned_renderer() {
        let complete = empty_snapshot(AnalyzeCompleteness::Complete);
        let english = scan_snapshot(Locale::En, &complete).unwrap();
        let chinese = scan_snapshot(Locale::ZhCn, &complete).unwrap();
        assert!(english.contains("Analysis complete"));
        assert!(english.contains("C:/root"));
        assert!(chinese.contains("分析完成"));
        assert!(chinese.contains("C:/root"));
        let partial = scan_snapshot(
            Locale::En,
            &empty_snapshot(AnalyzeCompleteness::PartialBudget),
        )
        .unwrap();
        assert!(partial.contains("budget bound"));
        assert!(!english.contains("CleanupPlan"));
        assert!(!chinese.contains("CleanupPlan"));
    }
}
