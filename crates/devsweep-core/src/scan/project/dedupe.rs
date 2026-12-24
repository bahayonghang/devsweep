use std::path::{Path, PathBuf};

use crate::{
    filesystem::normalize_absolute_path,
    model::{CleanAction, CleanTarget, Evidence, Scope, TargetId},
    rules::{RUST_SHARED_TARGET_RULE_DOC, RUST_TARGET_RULE_DOC},
};

pub(in crate::scan) fn dedupe_targets(mut targets: Vec<CleanTarget>) -> Vec<CleanTarget> {
    let canonical: Vec<_> = targets
        .iter()
        .map(|target| target.path.as_ref()?.canonicalize().ok())
        .collect();
    mark_shared_rust_targets(&mut targets, &canonical);

    // Path ordering is component-wise: a kept parent precedes one contiguous
    // run of descendants. Only the last survivor can cover the next entry.
    let mut candidates: Vec<_> = targets
        .iter()
        .enumerate()
        .map(|(index, target)| Candidate {
            owner: owner_key(&target.scope),
            action: action_key(&target.action),
            path: canonical[index].as_deref().or(target.path.as_deref()),
            id: target.id.as_str(),
            index,
        })
        .collect();
    candidates.sort_unstable_by(|left, right| {
        #[cfg(test)]
        tests::ORDER.set(tests::ORDER.get() + 1);
        left.cmp(right)
    });
    let mut duplicates = Vec::new();
    candidates.dedup_by(|next, kept| {
        #[cfg(test)]
        tests::CANDIDATES.set(tests::CANDIDATES.get() + 1);
        if kept.owner != next.owner || kept.action != next.action {
            return false;
        }
        if kept.path == next.path && (kept.path.is_some() || kept.id == next.id) {
            duplicates.push((kept.index, next.index));
            return true;
        }
        if let (Some(parent), Some(child)) = (kept.path, next.path) {
            #[cfg(test)]
            tests::ANCESTORS.set(tests::ANCESTORS.get() + 1);
            return child.starts_with(parent);
        }
        false
    });

    // Restore the original depth / ID / input order, independent of the
    // grouping above. Merge only evidence, never size or selection authority.
    let mut order: Vec<_> = candidates
        .into_iter()
        .map(|row| (row.path.map(|p| p.components().count()), row.index))
        .collect();
    drop(canonical);
    order.sort_unstable_by(|&(left_depth, left), &(right_depth, right)| {
        #[cfg(test)]
        tests::ORDER.set(tests::ORDER.get() + 1);
        left_depth
            .cmp(&right_depth)
            .then_with(|| targets[left].id.as_str().cmp(targets[right].id.as_str()))
            .then_with(|| left.cmp(&right))
    });
    for (kept, duplicate) in duplicates {
        let evidence = std::mem::take(&mut targets[duplicate].evidence);
        merge_unique_evidence(&mut targets[kept], evidence);
    }
    let mut slots: Vec<_> = targets.into_iter().map(Some).collect();
    order
        .into_iter()
        .map(|(_, index)| slots[index].take().expect("unique kept target"))
        .collect()
}

// The field order groups equal actions before comparing footprints. ID and
// input position break ties exactly as in the final observation order.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Candidate<'a> {
    owner: Owner<'a>,
    action: Action<'a>,
    path: Option<&'a Path>,
    id: &'a str,
    index: usize,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Owner<'a> {
    Global,
    Project(String),
    Original(&'a Path),
}

fn owner_key(scope: &Scope) -> Owner<'_> {
    match scope {
        Scope::Global => Owner::Global,
        Scope::Project { root } => root
            .to_str()
            .and_then(|_| normalize_absolute_path(root).ok())
            .map_or(Owner::Original(root), Owner::Project),
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Action<'a> {
    Trash,
    Inspect,
    Delete(bool),
    Command(&'a str, &'a [String], Option<&'a Path>, bool),
}

fn action_key(action: &CleanAction) -> Action<'_> {
    match action {
        CleanAction::MoveToTrash { .. } => Action::Trash,
        CleanAction::NoopInspectOnly => Action::Inspect,
        CleanAction::DeletePermanently {
            requires_explicit_flag,
            ..
        } => Action::Delete(*requires_explicit_flag),
        CleanAction::Command {
            program,
            args,
            cwd,
            irreversible,
        } => Action::Command(program, args, cwd.as_deref(), *irreversible),
    }
}

fn mark_shared_rust_targets(targets: &mut [CleanTarget], canonical: &[Option<PathBuf>]) {
    let mut located = targets
        .iter()
        .enumerate()
        .filter_map(|(index, target)| {
            let Scope::Project { root } = &target.scope else {
                return None;
            };
            if !target.evidence.iter().any(|item| {
                matches!(item, Evidence::RuleMatched { rule_id }
            if rule_id == RUST_TARGET_RULE_DOC.id || rule_id == RUST_SHARED_TARGET_RULE_DOC.id)
            }) {
                return None;
            }
            let path = canonical[index].as_deref().or(target.path.as_deref())?;
            let path = normalize_absolute_path(path).ok()?;
            let owner = normalize_absolute_path(root).ok()?;
            Some((
                path.split('/')
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
                owner,
                index,
            ))
        })
        .collect::<Vec<_>>();
    located.sort_unstable();
    let mut cursor = 0;
    while cursor < located.len() {
        let mut end = cursor + 1;
        while end < located.len() && located[end].0.starts_with(&located[cursor].0) {
            end += 1;
        }
        if located[cursor..end]
            .iter()
            .any(|(_, owner, _)| owner != &located[cursor].1)
        {
            for (path, owner, index) in &located[cursor..end] {
                let target = &mut targets[*index];
                target.id = TargetId::new(format!(
                    "{}:{}:{owner}{}",
                    RUST_SHARED_TARGET_RULE_DOC.id,
                    owner.len(),
                    path.join("/")
                ));
                target.action = CleanAction::NoopInspectOnly;
                target.risk = RUST_SHARED_TARGET_RULE_DOC.risk;
                target.reversible = true;
                target.selected_by_default = false;
                target.evidence.retain(|item| {
                    !matches!(item,
                        Evidence::RuleMatched { rule_id } if rule_id == RUST_TARGET_RULE_DOC.id
                    ) && !matches!(item, Evidence::OfficialCommand { .. })
                });
                let matched = Evidence::RuleMatched {
                    rule_id: RUST_SHARED_TARGET_RULE_DOC.id.into(),
                };
                if !target.evidence.contains(&matched) {
                    target.evidence.insert(0, matched);
                }
            }
        }
        cursor = end;
    }
}

fn merge_unique_evidence(existing: &mut CleanTarget, evidence: Vec<Evidence>) {
    for item in evidence {
        if !existing.evidence.contains(&item) {
            existing.evidence.push(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    thread_local! {
        pub(super) static ORDER: Cell<usize> = const { Cell::new(0) };
        pub(super) static CANDIDATES: Cell<usize> = const { Cell::new(0) };
        pub(super) static ANCESTORS: Cell<usize> = const { Cell::new(0) };
    }

    use super::*;
    use crate::model::{
        CleanAction, CleanTarget, Ecosystem, RiskLevel, Scope, TargetId, TargetKind,
    };

    fn sibling(base: &Path, index: usize, same_owner: bool) -> CleanTarget {
        let package = base.join(format!("p{index:05}"));
        let path = package.join(".pytest_cache");
        let root = if same_owner {
            base.to_path_buf()
        } else {
            package
        };
        CleanTarget {
            id: TargetId::new(format!("python.pytest_cache:{index}")),
            scope: Scope::Project { root },
            ecosystem: Ecosystem::Python,
            kind: TargetKind::TestCache,
            path: Some(path.clone()),
            estimated_bytes: 1,
            size_complete: true,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::Low,
            reversible: true,
            selected_by_default: true,
            evidence: Vec::new(),
            action: CleanAction::MoveToTrash { path },
        }
    }

    #[test]
    fn distinct_command_arguments_and_working_directories_never_merge() {
        let fixture = tempfile::tempdir().unwrap();
        let command = |args, cwd| CleanTarget {
            action: CleanAction::Command {
                program: "fixture".into(),
                args,
                cwd,
                irreversible: false,
            },
            ..sibling(fixture.path(), 1, true)
        };
        let input = vec![
            command(vec![], None),
            command(vec![String::new()], None),
            command(vec![], Some(PathBuf::new())),
            command(vec!["a".into(), "b".into()], None),
            command(vec!["b".into(), "a".into()], None),
        ];
        assert_eq!(dedupe_targets(input.clone()), input);
    }

    #[test]
    fn missing_paths_only_match_by_id_within_their_owner_and_action() {
        let fixture = tempfile::tempdir().unwrap();
        let mut missing = sibling(fixture.path(), 1, true);
        missing.path = None;
        missing.action = CleanAction::NoopInspectOnly;
        missing.selected_by_default = false;
        let mut duplicate = missing.clone();
        duplicate.evidence.push(Evidence::UserConfigured);
        let mut other_id = missing.clone();
        other_id.id = TargetId::new("z");
        let mut other_scope = missing.clone();
        other_scope.scope = Scope::Global;
        let mut other_action = missing.clone();
        other_action.action = CleanAction::Command {
            program: "fixture".into(),
            args: vec![],
            cwd: None,
            irreversible: false,
        };
        let mut located = missing.clone();
        located.path = Some(fixture.path().join("missing"));

        let output = dedupe_targets(vec![
            located.clone(),
            missing.clone(),
            other_id.clone(),
            other_scope.clone(),
            duplicate,
            other_action.clone(),
        ]);
        missing.evidence.push(Evidence::UserConfigured);
        assert_eq!(
            output,
            [missing, other_scope, other_action, other_id, located]
        );
    }

    #[test]
    fn unresolved_paths_compare_as_components_without_changing_observations() {
        let fixture = tempfile::tempdir().unwrap();
        let mut parent = sibling(fixture.path(), 1, true);
        parent.estimated_bytes = 12;
        parent.selected_by_default = false;
        let path = parent.path.as_ref().unwrap();
        assert!(path.canonicalize().is_err());
        let mut duplicate = parent.clone();
        duplicate.id = TargetId::new("z");
        duplicate.selected_by_default = true;
        duplicate.estimated_bytes = 100;
        duplicate.evidence.push(Evidence::UserConfigured);
        let at = |index, path: PathBuf| CleanTarget {
            path: Some(path.clone()),
            action: CleanAction::MoveToTrash { path },
            ..sibling(fixture.path(), index, true)
        };
        let prefix = at(2, path.with_file_name(".pytest_cache2"));
        let child = at(3, path.join("child"));
        let sibling = sibling(fixture.path(), 4, true);
        let mut input = vec![
            child,
            prefix.clone(),
            duplicate,
            sibling.clone(),
            parent.clone(),
        ];
        parent.evidence.push(Evidence::UserConfigured);
        let expected = [parent, prefix, sibling];
        assert_eq!(dedupe_targets(input.clone()), expected);
        input.reverse();
        assert_eq!(dedupe_targets(input), expected);
    }

    fn measure_siblings(same_owner: bool) {
        let fixture = tempfile::tempdir().unwrap();
        let mut previous = None;
        for n in [2_000, 4_000, 8_000] {
            // A fixed permutation avoids timing thresholds and pre-sorted input.
            let targets = (0..n)
                .map(|i| sibling(fixture.path(), (i * 7919) % n, same_owner))
                .collect();
            ORDER.set(0);
            CANDIDATES.set(0);
            ANCESTORS.set(0);
            let kept = dedupe_targets(targets);
            assert_eq!(kept.len(), n);
            let mut ids: Vec<_> = (0..n).map(|i| format!("python.pytest_cache:{i}")).collect();
            ids.sort();
            assert!(kept.iter().map(|t| t.id.as_str()).eq(ids.iter()));
            let work = [ORDER.get(), CANDIDATES.get(), ANCESTORS.get()];
            assert!(ORDER.get() > 0 && CANDIDATES.get() > 0);
            assert!(!same_owner || ANCESTORS.get() > 0);
            eprintln!("same_owner={same_owner} n={n} ordering/candidates/ancestors={work:?}");
            if let Some(prior) = previous {
                for (now, before) in work.into_iter().zip(prior) {
                    assert!(now == 0 || now < 3 * before, "{work:?} vs {prior:?}");
                }
            }
            previous = Some(work);
        }
    }

    #[test]
    fn one_project_sibling_caches_avoid_pairwise_scans() {
        measure_siblings(true);
    }

    #[test]
    fn distinct_project_caches_stay_separate_without_a_quadratic_scan() {
        measure_siblings(false);
    }
}
