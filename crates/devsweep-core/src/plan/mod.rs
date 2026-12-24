use std::collections::HashSet;

use anyhow::{Context, Result, bail};

mod digest;

use digest::{confirmation_digest_for_targets, digest_for_targets};

use crate::{
    filesystem::{PathIdentity, capture_path_identity, normalize_absolute_path},
    model::{
        CLEANUP_PLAN_VERSION, CleanAction, CleanTarget, CleanupIntent, CleanupPlan, Evidence,
        LEGACY_CLEANUP_PLAN_VERSION, Scope, TargetId, UntrustedPlan, UntrustedTarget,
    },
    rules::{ActionSpec, intent_from_scan_action, resolve_action},
};

/// Guidance returned when a legacy v1 plan is rejected.
pub const V1_RESCAN_MESSAGE: &str =
    "plan format v1 is no longer accepted; re-run `devsweep scan --json`";

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
/// Canonical identity of one trusted cleanup action footprint.
pub(crate) struct ActionFingerprint(String);

impl ActionFingerprint {
    /// Returns the canonical fingerprint text.
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// One target after rule reconstruction and trust-boundary validation.
pub(crate) struct ValidatedTarget {
    target: CleanTarget,
    rule_id: String,
    action_identity: String,
    fingerprint: ActionFingerprint,
    /// Live object identity captured at validation time when the path exists.
    path_identity: Option<PathIdentity>,
}

impl ValidatedTarget {
    /// Returns the trusted in-memory target.
    pub(crate) fn target(&self) -> &CleanTarget {
        &self.target
    }

    /// Returns the built-in rule identifier.
    pub(crate) fn rule_id(&self) -> &str {
        &self.rule_id
    }

    /// Returns the canonical action fingerprint.
    pub(crate) fn fingerprint(&self) -> &ActionFingerprint {
        &self.fingerprint
    }

    pub(crate) fn path_identity(&self) -> Option<&PathIdentity> {
        self.path_identity.as_ref()
    }
}

/// Opaque execution input. Its fields are private so only `validate_plan` can
/// create normal values, and the executor never accepts untrusted DTOs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedPlan {
    targets: Vec<ValidatedTarget>,
    digest: String,
}

impl ValidatedPlan {
    /// Returns validated targets in plan order.
    pub(crate) fn targets(&self) -> &[ValidatedTarget] {
        &self.targets
    }

    fn default_selection(&self) -> impl Iterator<Item = &CleanTarget> {
        self.targets
            .iter()
            .map(ValidatedTarget::target)
            .filter(|target| target.selected_by_default)
    }

    /// Returns default-selected target identifiers in plan order.
    pub fn default_selected_ids(&self) -> Vec<TargetId> {
        self.default_selection()
            .map(|target| target.id.clone())
            .collect()
    }

    /// Check the same path-backed selection used by `clean execute`.
    pub fn default_selection_contains(&self, output: &crate::filesystem::ProposedFile) -> bool {
        self.default_selection()
            .filter_map(|target| target.path.as_deref())
            .any(|path| output.is_within(path))
    }

    /// Returns the canonical digest of the validated manifest.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    pub(crate) fn confirmation_digest(&self, selected: &[TargetId]) -> Result<String> {
        confirmation_digest_for_targets(&self.targets, selected)
    }

    #[cfg(test)]
    pub(crate) fn from_cleanup_plan_for_test(plan: CleanupPlan) -> Self {
        let targets = plan
            .targets
            .into_iter()
            .map(|target| {
                let rule_id = target
                    .evidence
                    .iter()
                    .find_map(|evidence| match evidence {
                        Evidence::RuleMatched { rule_id } => Some(rule_id.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| target.id.as_str().to_string());
                let action_identity = test_action_identity(&target.action);
                let footprint = target
                    .path
                    .as_ref()
                    .map(|path| normalize_absolute_path(path).expect("test target path"))
                    .unwrap_or_else(|| format!("logical:{rule_id}"));
                let path_identity = target
                    .path
                    .as_ref()
                    .and_then(|path| capture_path_identity(path).ok());
                ValidatedTarget {
                    target,
                    rule_id,
                    action_identity: action_identity.clone(),
                    fingerprint: ActionFingerprint(format!("{action_identity}|{footprint}")),
                    path_identity,
                }
            })
            .collect::<Vec<_>>();
        let digest = digest_for_targets(&targets).expect("test targets canonicalize");
        Self { targets, digest }
    }
}

#[cfg(test)]
fn test_action_identity(action: &CleanAction) -> String {
    match action {
        CleanAction::Command {
            program,
            args,
            cwd,
            irreversible,
        } => format!("command:{program}:{args:?}:{cwd:?}:{irreversible}"),
        CleanAction::MoveToTrash { .. } => "trash".to_string(),
        CleanAction::DeletePermanently {
            requires_explicit_flag,
            ..
        } => format!("delete:{requires_explicit_flag}"),
        CleanAction::NoopInspectOnly => "inspect".to_string(),
    }
}

/// Validates an untrusted persisted plan into an opaque execution input.
pub fn validate_plan(plan: &UntrustedPlan) -> Result<ValidatedPlan> {
    if plan.version == LEGACY_CLEANUP_PLAN_VERSION {
        bail!(V1_RESCAN_MESSAGE)
    }
    if plan.version != CLEANUP_PLAN_VERSION {
        bail!(
            "unsupported cleanup plan version {}; expected {}",
            plan.version,
            CLEANUP_PLAN_VERSION
        )
    }

    let mut ids = HashSet::new();
    let mut fingerprints = HashSet::new();
    let mut targets = Vec::with_capacity(plan.targets.len());

    for untrusted in &plan.targets {
        if untrusted.id.as_str().trim().is_empty() {
            bail!("cleanup target id must not be empty")
        }
        if !ids.insert(untrusted.id.clone()) {
            bail!("duplicate cleanup target id: {}", untrusted.id.as_str())
        }
        validate_intent_selection(untrusted)?;
        validate_observed_paths(untrusted)?;

        let spec = resolve_action(untrusted)
            .with_context(|| format!("invalid target {}", untrusted.id.as_str()))?;
        validate_resolved_action(untrusted, &spec)?;
        let fingerprint = action_fingerprint(&spec)?;
        if !fingerprints.insert(fingerprint.clone()) {
            bail!(
                "duplicate canonical action fingerprint: {}",
                fingerprint.as_str()
            )
        }

        let resolved = resolved_target(untrusted, spec.action);
        let path_identity = resolved
            .path
            .as_ref()
            .and_then(|path| capture_path_identity(path).ok());
        targets.push(ValidatedTarget {
            target: resolved,
            rule_id: untrusted.rule_id.clone(),
            action_identity: spec.identity,
            fingerprint,
            path_identity,
        });
    }

    let digest = digest_for_targets(&targets)?;
    Ok(ValidatedPlan { targets, digest })
}

/// Builds a validated Recycle Bin plan from targets that core rebuilt from a
/// retained snapshot. Plan files and IPC payloads never reach this path; they
/// still go through [`validate_plan`], whose registry has no rule for
/// `rule_id`.
pub(crate) fn validated_trash_plan(
    targets: Vec<CleanTarget>,
    rule_id: &str,
) -> Result<ValidatedPlan> {
    let action_identity = format!("{rule_id}:move_to_trash");
    let mut ids = HashSet::new();
    let mut fingerprints = HashSet::new();
    let mut validated = Vec::with_capacity(targets.len());
    for target in targets {
        let CleanAction::MoveToTrash { path } = &target.action else {
            bail!(
                "trusted trash target {} has no trash action",
                target.id.as_str()
            )
        };
        if target.path.as_ref() != Some(path) {
            bail!(
                "trusted trash target {} has a mismatched path",
                target.id.as_str()
            )
        }
        if !ids.insert(target.id.clone()) {
            bail!("duplicate cleanup target id: {}", target.id.as_str())
        }
        let fingerprint = ActionFingerprint(format!(
            "{action_identity}|{}",
            normalize_absolute_path(path)?
        ));
        if !fingerprints.insert(fingerprint.clone()) {
            bail!(
                "duplicate canonical action fingerprint: {}",
                fingerprint.as_str()
            )
        }
        let path_identity = capture_path_identity(path).ok();
        validated.push(ValidatedTarget {
            target,
            rule_id: rule_id.to_string(),
            action_identity: action_identity.clone(),
            fingerprint,
            path_identity,
        });
    }
    let digest = digest_for_targets(&validated)?;
    Ok(ValidatedPlan {
        targets: validated,
        digest,
    })
}

/// Converts an in-memory scan result into the only JSON-facing v2 DTO. This
/// boundary is intentionally strict: a scanner bug must not serialize a direct
/// executable action as a saved plan.
pub(crate) fn untrusted_plan_from_scan(plan: &CleanupPlan) -> Result<UntrustedPlan> {
    let targets = plan
        .targets
        .iter()
        .map(untrusted_target_from_scan)
        .collect::<Result<Vec<_>>>()?;
    Ok(UntrustedPlan {
        version: CLEANUP_PLAN_VERSION,
        targets,
    })
}

/// Revalidates an in-memory scanner plan through the persisted-plan trust boundary.
pub fn validate_scanned_plan(plan: &CleanupPlan) -> Result<ValidatedPlan> {
    validate_plan(&untrusted_plan_from_scan(plan)?)
}

fn untrusted_target_from_scan(target: &CleanTarget) -> Result<UntrustedTarget> {
    let rule_id = target
        .evidence
        .iter()
        .find_map(|evidence| match evidence {
            Evidence::RuleMatched { rule_id } => Some(rule_id.clone()),
            _ => None,
        })
        .ok_or_else(|| {
            anyhow::anyhow!("scan target {} has no rule evidence", target.id.as_str())
        })?;

    let intent = match &target.action {
        CleanAction::MoveToTrash { path } => {
            if target.path.as_ref() != Some(path) {
                bail!(
                    "scan target {} has mismatched trash action path",
                    target.id.as_str()
                )
            }
            CleanupIntent::TrashProjectArtifact {
                rule_id: rule_id.clone(),
            }
        }
        CleanAction::NoopInspectOnly => CleanupIntent::InspectOnly {
            rule_id: rule_id.clone(),
        },
        CleanAction::Command { program, .. } => intent_from_scan_action(&rule_id, program)?,
        CleanAction::DeletePermanently { .. } => {
            bail!(
                "scan target {} uses disabled permanent delete",
                target.id.as_str()
            )
        }
    };

    Ok(UntrustedTarget {
        id: target.id.clone(),
        rule_id,
        scope: target.scope.clone(),
        ecosystem: target.ecosystem.clone(),
        kind: target.kind.clone(),
        path: target.path.clone(),
        estimated_bytes: target.estimated_bytes,
        size_complete: target.size_complete,
        sizing_warnings: target.sizing_warnings.clone(),
        last_modified: target.last_modified,
        risk: target.risk.clone(),
        reversible: target.reversible,
        selected_by_default: target.selected_by_default,
        evidence: target.evidence.clone(),
        intent,
    })
}

fn validate_observed_paths(target: &UntrustedTarget) -> Result<()> {
    if let Scope::Project { root } = &target.scope {
        normalize_absolute_path(root)?;
    }
    if let Some(path) = &target.path {
        normalize_absolute_path(path)?;
    }
    Ok(())
}

fn validate_intent_selection(target: &UntrustedTarget) -> Result<()> {
    if matches!(&target.intent, CleanupIntent::InspectOnly { .. }) && target.selected_by_default {
        bail!("inspect-only targets cannot be selected for execution")
    }
    Ok(())
}

fn validate_resolved_action(target: &UntrustedTarget, spec: &ActionSpec) -> Result<()> {
    if target.risk != spec.risk {
        bail!("target risk is inconsistent with reconstructed action")
    }
    if target.reversible != spec.reversible {
        bail!("target reversibility is inconsistent with reconstructed action")
    }
    if matches!(spec.action, CleanAction::NoopInspectOnly) && target.selected_by_default {
        bail!("inspect-only targets cannot be selected for execution")
    }
    if let CleanAction::MoveToTrash { path } = &spec.action {
        let Some(target_path) = &target.path else {
            bail!("trash action requires a target path")
        };
        if normalize_absolute_path(target_path)? != normalize_absolute_path(path)? {
            bail!("target path and reconstructed action path do not match")
        }
    }
    Ok(())
}

fn resolved_target(target: &UntrustedTarget, action: CleanAction) -> CleanTarget {
    CleanTarget {
        id: target.id.clone(),
        scope: target.scope.clone(),
        ecosystem: target.ecosystem.clone(),
        kind: target.kind.clone(),
        path: target.path.clone(),
        estimated_bytes: target.estimated_bytes,
        size_complete: target.size_complete,
        sizing_warnings: target.sizing_warnings.clone(),
        last_modified: target.last_modified,
        risk: target.risk.clone(),
        reversible: target.reversible,
        selected_by_default: target.selected_by_default,
        evidence: target.evidence.clone(),
        action,
    }
}

fn action_fingerprint(spec: &ActionSpec) -> Result<ActionFingerprint> {
    let footprint = spec.canonical_footprint()?;
    Ok(ActionFingerprint(format!("{}|{footprint}", spec.identity)))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;
    use crate::model::{Ecosystem, RiskLevel, Scope, SizingWarning, SizingWarningKind, TargetKind};

    #[test]
    fn rejects_v1_with_rescan_guidance() {
        let plan = UntrustedPlan {
            version: LEGACY_CLEANUP_PLAN_VERSION,
            targets: Vec::new(),
        };

        assert_eq!(
            validate_plan(&plan).unwrap_err().to_string(),
            V1_RESCAN_MESSAGE
        );
    }

    #[test]
    fn rejects_unknown_plan_versions() {
        for version in [0, CLEANUP_PLAN_VERSION + 1] {
            let error = validate_plan(&UntrustedPlan {
                version,
                targets: Vec::new(),
            })
            .expect_err("only the current plan version is accepted");

            assert!(
                error
                    .to_string()
                    .contains("unsupported cleanup plan version"),
                "unexpected error for version {version}: {error:#}"
            );
        }
    }

    #[test]
    fn json_dto_rejects_arbitrary_action_fields() {
        let value = json!({
            "version": CLEANUP_PLAN_VERSION,
            "targets": [],
            "action": { "program": "cmd.exe" }
        });

        assert!(serde_json::from_value::<UntrustedPlan>(value).is_err());
    }

    #[test]
    fn typed_intents_reject_arbitrary_programs_and_arguments() {
        for program in ["cmd.exe", "powershell", "/bin/sh"] {
            let plan = UntrustedPlan {
                version: CLEANUP_PLAN_VERSION,
                targets: vec![npm_target("npm.cache.clean:untrusted", None)],
            };
            let mut value = serde_json::to_value(plan).expect("plan serializes");
            let intent = value["targets"][0]["intent"]
                .as_object_mut()
                .expect("intent is an object");
            intent.insert("program".to_string(), json!(program));
            intent.insert("args".to_string(), json!(["-Command", "arbitrary"]));

            assert!(
                serde_json::from_value::<UntrustedPlan>(value).is_err(),
                "{program} must not fit the declarative intent schema"
            );
        }
    }

    #[test]
    fn nested_plan_facts_reject_unknown_fields() {
        let root = temp_root();
        let plan = single_target_plan(project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        ));

        let mut scope_value = serde_json::to_value(&plan).expect("plan serializes");
        scope_value["targets"][0]["scope"]["unexpected"] = json!(true);
        assert!(serde_json::from_value::<UntrustedPlan>(scope_value).is_err());

        let mut evidence_value = serde_json::to_value(plan).expect("plan serializes");
        evidence_value["targets"][0]["evidence"][0]["unexpected"] = json!(true);
        assert!(serde_json::from_value::<UntrustedPlan>(evidence_value).is_err());
    }

    #[test]
    fn rejects_relative_paths_before_registry_resolution() {
        let root = temp_root();
        let mut target = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        target.path = Some(PathBuf::from(".next/cache"));

        let error = validate_plan(&single_target_plan(target)).expect_err("relative path rejects");

        assert!(error.to_string().contains("path must be absolute"));
    }

    #[test]
    fn rejects_unknown_rules_and_actions() {
        let root = temp_root();
        let mut unknown_rule = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        unknown_rule.rule_id = "unknown.rule".to_string();
        unknown_rule.intent = CleanupIntent::TrashProjectArtifact {
            rule_id: "unknown.rule".to_string(),
        };

        let unknown_rule_error =
            validate_plan(&single_target_plan(unknown_rule)).expect_err("unknown rule rejects");
        assert!(
            format!("{unknown_rule_error:#}").contains("unknown trash rule id"),
            "{unknown_rule_error:#}"
        );

        let mut unknown_action = npm_target("npm.cache.clean:unknown-action", None);
        unknown_action.intent = CleanupIntent::RunBuiltInAction {
            provider_id: "npm".to_string(),
            action_id: "arbitrary_action".to_string(),
        };

        let unknown_action_error =
            validate_plan(&single_target_plan(unknown_action)).expect_err("unknown action rejects");
        assert!(
            format!("{unknown_action_error:#}").contains("unknown built-in action"),
            "{unknown_action_error:#}"
        );
    }

    #[test]
    fn rejects_path_mismatches_before_action_reconstruction() {
        let root = temp_root();
        let target = project_target(
            "node.next_cache",
            &root,
            root.join(".turbo"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );

        let mismatch_error =
            validate_plan(&single_target_plan(target)).expect_err("path mismatch rejects");
        assert!(
            format!("{mismatch_error:#}")
                .contains("target path is inconsistent with the trusted rule action"),
            "{mismatch_error:#}"
        );
    }

    #[test]
    fn rejects_paths_that_escape_the_declared_project_scope() {
        let root = temp_root();
        let escaped_path = root
            .parent()
            .expect("temporary fixture has a parent")
            .join(".next/cache");
        let target = project_target(
            "node.next_cache",
            &root,
            escaped_path,
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );

        let error = validate_plan(&single_target_plan(target))
            .expect_err("targets outside the project root reject");
        assert!(
            format!("{error:#}").contains("target path escapes the declared scope"),
            "{error:#}"
        );
    }

    #[test]
    fn rejects_risk_and_reversibility_that_drift_from_the_registry() {
        let root = temp_root();
        let mut risk_drift = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        risk_drift.risk = RiskLevel::Medium;
        assert!(
            format!(
                "{:#}",
                validate_plan(&single_target_plan(risk_drift))
                    .expect_err("risk must agree with the registry")
            )
            .contains("target risk is inconsistent"),
        );

        let mut reversibility_drift = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        reversibility_drift.reversible = false;
        assert!(
            format!(
                "{:#}",
                validate_plan(&single_target_plan(reversibility_drift))
                    .expect_err("reversibility must agree with the registry")
            )
            .contains("target reversibility is inconsistent"),
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn accepts_project_targets_under_the_filesystem_root() {
        let root = PathBuf::from("/");
        let target = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );

        validate_plan(&single_target_plan(target))
            .expect("a child of the filesystem root remains within project scope");
    }

    #[test]
    fn rejects_selected_inspect_only_intents() {
        let target = UntrustedTarget {
            id: TargetId::new("cargo.home.inspect:untrusted"),
            rule_id: "cargo.home.inspect".to_string(),
            scope: Scope::Global,
            ecosystem: Ecosystem::Rust,
            kind: TargetKind::PackageCache,
            path: None,
            estimated_bytes: 0,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::High,
            reversible: true,
            selected_by_default: true,
            evidence: vec![Evidence::RuleMatched {
                rule_id: "cargo.home.inspect".to_string(),
            }],
            intent: CleanupIntent::InspectOnly {
                rule_id: "cargo.home.inspect".to_string(),
            },
        };

        assert_eq!(
            validate_plan(&single_target_plan(target))
                .expect_err("inspect-only selection rejects")
                .to_string(),
            "inspect-only targets cannot be selected for execution"
        );
    }

    #[test]
    fn equivalent_target_order_has_the_same_digest() {
        let root = temp_root();
        let first = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        let second = project_target(
            "node.turbo",
            &root,
            root.join(".turbo"),
            TargetKind::ToolCache,
            RiskLevel::Low,
            true,
        );
        let forward = UntrustedPlan {
            version: CLEANUP_PLAN_VERSION,
            targets: vec![first.clone(), second.clone()],
        };
        let reverse = UntrustedPlan {
            version: CLEANUP_PLAN_VERSION,
            targets: vec![second, first],
        };

        assert_eq!(
            validate_plan(&forward).expect("forward validates").digest(),
            validate_plan(&reverse).expect("reverse validates").digest()
        );
    }

    #[test]
    fn rejects_duplicate_equivalent_fingerprints() {
        let root = temp_root();
        let first = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        let mut duplicate = first.clone();
        duplicate.id = TargetId::new("another.id");
        let plan = UntrustedPlan {
            version: CLEANUP_PLAN_VERSION,
            targets: vec![first, duplicate],
        };

        assert!(
            validate_plan(&plan)
                .unwrap_err()
                .to_string()
                .contains("duplicate canonical action fingerprint")
        );
    }

    #[test]
    fn provider_commands_use_trusted_logical_footprints_for_deduplication() {
        let first = npm_target(
            "npm.cache.clean:first",
            Some(temp_root().join("npm-cache-a")),
        );
        let second = npm_target(
            "npm.cache.clean:second",
            Some(temp_root().join("npm-cache-b")),
        );

        assert!(
            validate_plan(&UntrustedPlan {
                version: CLEANUP_PLAN_VERSION,
                targets: vec![first, second],
            })
            .expect_err("different untrusted provider paths cannot duplicate a command")
            .to_string()
            .contains("duplicate canonical action fingerprint")
        );
    }

    #[test]
    fn digest_binds_the_reconstructed_provider_command() {
        let py = pip_target("pip.cache.purge:py", "py");
        let python = pip_target("pip.cache.purge:python", "python");

        assert_ne!(
            validate_plan(&single_target_plan(py))
                .expect("py provider validates")
                .digest(),
            validate_plan(&single_target_plan(python))
                .expect("python provider validates")
                .digest(),
            "different reconstructed programs must not share a confirmation digest"
        );
    }

    #[test]
    fn provider_aliases_cannot_bypass_logical_fingerprint_deduplication() {
        let error = validate_plan(&UntrustedPlan {
            version: CLEANUP_PLAN_VERSION,
            targets: vec![
                pip_target("pip.cache.purge:py", "py"),
                pip_target("pip.cache.purge:python", "python"),
            ],
        })
        .expect_err("provider aliases describe one logical pip purge");

        assert!(
            error
                .to_string()
                .contains("duplicate canonical action fingerprint"),
            "{error:#}"
        );
    }

    #[test]
    fn digest_changes_when_a_validated_target_changes() {
        let root = temp_root();
        let next_cache = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        let turbo_cache = project_target(
            "node.turbo",
            &root,
            root.join(".turbo"),
            TargetKind::ToolCache,
            RiskLevel::Low,
            true,
        );

        assert_ne!(
            validate_plan(&single_target_plan(next_cache))
                .expect("next cache validates")
                .digest(),
            validate_plan(&single_target_plan(turbo_cache))
                .expect("turbo cache validates")
                .digest()
        );
    }

    #[test]
    fn sizing_warnings_are_observational_and_do_not_change_cleanup_authority() {
        let root = temp_root();
        let target = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        let mut warned = target.clone();
        warned.sizing_warnings.push(SizingWarning {
            kind: SizingWarningKind::EntryBudgetExhausted,
            detail: "review rescan reached its entry budget".to_string(),
        });

        assert_eq!(
            validate_plan(&single_target_plan(target))
                .expect("base target validates")
                .digest(),
            validate_plan(&single_target_plan(warned))
                .expect("warning remains observational")
                .digest(),
        );
    }

    #[cfg(windows)]
    #[test]
    fn rejects_windows_case_separator_and_trailing_separator_duplicates() {
        let root = temp_root();
        let first = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        let mut duplicate = first.clone();
        duplicate.id = TargetId::new("node.next_cache:case-variant");
        duplicate.scope = Scope::Project {
            root: windows_equivalent_path(&root, false),
        };
        duplicate.path = Some(windows_equivalent_path(&root.join(".next/cache"), true));

        assert!(
            validate_plan(&UntrustedPlan {
                version: CLEANUP_PLAN_VERSION,
                targets: vec![first, duplicate],
            })
            .expect_err("case and separator variants must share one fingerprint")
            .to_string()
            .contains("duplicate canonical action fingerprint")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn rejects_posix_leading_separator_duplicates() {
        let root = temp_root();
        let first = project_target(
            "node.next_cache",
            &root,
            root.join(".next/cache"),
            TargetKind::BuildArtifacts,
            RiskLevel::Low,
            true,
        );
        let mut duplicate = first.clone();
        duplicate.id = TargetId::new("node.next_cache:leading-separator-variant");
        duplicate.scope = Scope::Project {
            root: posix_leading_separator_variant(&root),
        };
        duplicate.path = Some(posix_leading_separator_variant(&root.join(".next/cache")));

        assert!(
            validate_plan(&UntrustedPlan {
                version: CLEANUP_PLAN_VERSION,
                targets: vec![first, duplicate],
            })
            .expect_err("leading POSIX separator variants must share one fingerprint")
            .to_string()
            .contains("duplicate canonical action fingerprint")
        );
    }

    fn temp_root() -> PathBuf {
        std::env::temp_dir().join("devsweep-plan-validation-fixture")
    }

    fn single_target_plan(target: UntrustedTarget) -> UntrustedPlan {
        UntrustedPlan {
            version: CLEANUP_PLAN_VERSION,
            targets: vec![target],
        }
    }

    fn npm_target(id: &str, path: Option<PathBuf>) -> UntrustedTarget {
        UntrustedTarget {
            id: TargetId::new(id),
            rule_id: "npm.cache.clean".to_string(),
            scope: Scope::Global,
            ecosystem: Ecosystem::Node,
            kind: TargetKind::PackageCache,
            path,
            estimated_bytes: 1,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::Medium,
            reversible: false,
            selected_by_default: false,
            evidence: vec![Evidence::RuleMatched {
                rule_id: "npm.cache.clean".to_string(),
            }],
            intent: CleanupIntent::RunBuiltInAction {
                provider_id: "npm".to_string(),
                action_id: "cache_clean".to_string(),
            },
        }
    }

    fn pip_target(id: &str, provider_id: &str) -> UntrustedTarget {
        UntrustedTarget {
            id: TargetId::new(id),
            rule_id: "pip.cache.purge".to_string(),
            scope: Scope::Global,
            ecosystem: Ecosystem::Python,
            kind: TargetKind::PackageCache,
            path: None,
            estimated_bytes: 1,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::Medium,
            reversible: false,
            selected_by_default: false,
            evidence: vec![Evidence::RuleMatched {
                rule_id: "pip.cache.purge".to_string(),
            }],
            intent: CleanupIntent::RunBuiltInAction {
                provider_id: provider_id.to_string(),
                action_id: "cache_purge".to_string(),
            },
        }
    }

    #[cfg(windows)]
    fn windows_equivalent_path(path: &std::path::Path, trailing_separator: bool) -> PathBuf {
        let mut value = path
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_uppercase();
        if trailing_separator {
            value.push('\\');
        }
        PathBuf::from(value)
    }

    #[cfg(not(windows))]
    fn posix_leading_separator_variant(path: &std::path::Path) -> PathBuf {
        PathBuf::from(format!("/{}", path.display()))
    }

    fn project_target(
        rule_id: &str,
        root: &std::path::Path,
        path: PathBuf,
        kind: TargetKind,
        risk: crate::model::RiskLevel,
        selected_by_default: bool,
    ) -> UntrustedTarget {
        UntrustedTarget {
            id: TargetId::new(format!("{rule_id}:{}", path.display())),
            rule_id: rule_id.to_string(),
            scope: Scope::Project {
                root: root.to_path_buf(),
            },
            ecosystem: Ecosystem::Node,
            kind,
            path: Some(path),
            estimated_bytes: 1,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk,
            reversible: true,
            selected_by_default,
            evidence: vec![Evidence::RuleMatched {
                rule_id: rule_id.to_string(),
            }],
            intent: CleanupIntent::TrashProjectArtifact {
                rule_id: rule_id.to_string(),
            },
        }
    }
}
