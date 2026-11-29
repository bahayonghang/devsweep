use super::*;

pub(super) fn scan(
    probe: &impl ProviderProbe,
    cancel: Option<&Arc<FlagCancelObserver>>,
    health: &mut ScanHealth,
    targets: &mut Vec<CleanTarget>,
    on_target: &mut dyn FnMut(CleanTarget),
    on_footprint: &mut OwnerFootprintObserver<'_>,
) {
    for rule in crate::rules::OWNER_COMMANDS {
        let id = rule.doc.id;
        if cancel_requested(cancel) {
            record_provider_coverage(health, id, None, ScanCoverageStatus::Canceled, 0);
            continue;
        }
        probe.begin_provider();
        let Some(entry) = probe.resolve_executable(rule.program) else {
            record_provider_coverage(health, id, None, ScanCoverageStatus::Absent, 0);
            continue;
        };
        let proof = (|| {
            let _held = crate::process::retain_native_owner(&entry, rule.program)?;
            let (program, prefix, _) = crate::process::resolve_provider_dispatch(&entry, id)?;
            crate::rules::owner_cache::inspect(rule, &program, &mut |args| {
                let args = prefix
                    .iter()
                    .map(String::as_str)
                    .chain(args.iter().copied())
                    .collect::<Vec<_>>();
                probe
                    .command_output(&program, &args)
                    .ok_or_else(|| anyhow::anyhow!("read-only provider query unavailable"))
            })
        })();
        match proof {
            Ok(proof) if proof.empty => {
                record_provider_coverage(
                    health,
                    id,
                    Some(proof.path),
                    ScanCoverageStatus::Empty,
                    0,
                );
            }
            Ok(proof) if proof.coverage_only.is_none() => {
                on_footprint(id, &proof);
                let estimate = if let Some(bytes) = proof.archive_bytes {
                    SizeEstimate {
                        logical_bytes: Some(bytes),
                        complete: true,
                        warnings: vec![],
                        last_modified: None,
                    }
                } else {
                    probe.estimate_path_size(&proof.path)
                };
                let path = proof.path;
                let mut target = command_target(CommandTargetInput {
                    rule_id: id,
                    ecosystem: rule.doc.ecosystem.clone(),
                    path: Some(path.clone()),
                    estimated_bytes: estimate.display_bytes(),
                    size_complete: estimate.complete,
                    sizing_warnings: estimate.warnings,
                    last_modified: estimate.last_modified,
                    risk: rule.doc.risk.clone(),
                    selected_by_default: false,
                    program: entry,
                    args: rule.args.to_vec(),
                    evidence: command_evidence(
                        id,
                        Some(path.clone()),
                        &proof.version,
                        &[&format!("{} {}", rule.program, rule.args.join(" "))],
                    ),
                });
                for state in proof.state_caches {
                    let estimate = probe.estimate_path_size(&state);
                    target.estimated_bytes = target
                        .estimated_bytes
                        .saturating_add(estimate.display_bytes());
                    target.size_complete &= estimate.complete;
                    target.sizing_warnings.extend(estimate.warnings);
                    target.evidence.push(Evidence::KnownCacheDir {
                        source: crate::rules::owner_cache::MISE_STATE_EVIDENCE.into(),
                        path: state,
                    });
                }
                record_provider_coverage(health, id, Some(path), ScanCoverageStatus::Complete, 1);
                on_target(target.clone());
                targets.push(target);
            }
            result => {
                let (path, reason) = match result {
                    Ok(proof) => (Some(proof.path), proof.coverage_only.unwrap().to_string()),
                    Err(error) => (None, error.to_string()),
                };
                let status = probe.failure().unwrap_or(ScanCoverageStatus::Unsupported);
                record_provider_coverage(health, id, path, status, 0);
                if let Some(unit) = health.coverage.iter_mut().find(|c| c.id == id) {
                    unit.detail = reason;
                }
            }
        }
    }
}
