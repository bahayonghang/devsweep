//! Bilingual rules human renderer over the shipped inspect-only projection.

use super::render;
use crate::i18n::{CatalogueError, Locale};
use devsweep_core::rules::RuleProjectionV1;

#[cfg(test)]
pub(super) struct Route;

pub(crate) fn list(locale: Locale, rules: &[RuleProjectionV1]) -> Result<String, CatalogueError> {
    let count = rules.len().to_string();
    if rules.is_empty() {
        return render(locale, "rules.v1.empty", &[], None);
    }
    let mut lines = vec![
        render(
            locale,
            "rules.v1.list.summary",
            &[("count", count.as_str())],
            None,
        )?,
        render(locale, "rules.v1.inspect_only", &[], None)?,
    ];
    for rule in rules {
        let risk = serde_json::to_value(&rule.risk)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_else(|| "unknown".to_string());
        lines.push(render(
            locale,
            "rules.v1.list.entry",
            &[
                ("id", rule.id.as_str()),
                ("safety", rule.safety_class),
                ("risk", risk.as_str()),
                ("summary", &rationale(locale, rule)?),
            ],
            None,
        )?);
    }
    Ok(lines.join("\n"))
}

pub(crate) fn show(locale: Locale, rule: &RuleProjectionV1) -> Result<String, CatalogueError> {
    Ok([
        render(
            locale,
            "rules.v1.show.header",
            &[
                ("id", rule.id.as_str()),
                ("safety", rule.safety_class),
                ("scope", rule.scope),
                ("platform", rule.platform_applicability),
            ],
            None,
        )?,
        render(locale, "rules.v1.source.shipped", &[], None)?,
        render(locale, "rules.v1.inspect_only", &[], None)?,
        rationale(locale, rule)?,
    ]
    .join("\n"))
}

fn rationale(locale: Locale, rule: &RuleProjectionV1) -> Result<String, CatalogueError> {
    if let Some(note) = devsweep_core::rules::project_artifact_note(&rule.id, locale.into()) {
        return Ok(note.into());
    }
    if let Some(note) = devsweep_core::rules::owner_command_description(&rule.id, locale.into()) {
        return Ok(note.to_owned());
    }
    if let Some(note) = devsweep_core::rules::windows_cache_coverage_note(&rule.id, locale.into()) {
        return Ok(note);
    }
    if let Some(note) = devsweep_core::rules::windows_game_cache_note(&rule.id, locale.into()) {
        return Ok(note);
    }
    if let Some(product) = devsweep_core::rules::windows_communication_product(&rule.id) {
        return render(
            locale,
            "rules.v1.communication_webcache",
            &[("product", product)],
            None,
        );
    }
    if rule.id == "windows.jetbrains.ide_cache"
        && let Some(note) =
            devsweep_core::rules::windows_cache_rebuild_cost(&rule.id, locale.into())
    {
        return Ok(note.into());
    }
    let channel = match rule.id.as_str() {
        "windows.chrome_beta.cache" => "Chrome Beta",
        "windows.chrome_canary.cache" => "Chrome Canary",
        "windows.edge_beta.cache" => "Edge Beta",
        "windows.edge_dev.cache" => "Edge Dev",
        id => match devsweep_core::rules::windows_stable_browser_product(id) {
            Some(product) => product,
            None => return Ok(rule.rationale.clone()),
        },
    };
    render(
        locale,
        "rules.v1.chromium_channel",
        &[("channel", channel)],
        None,
    )
}
