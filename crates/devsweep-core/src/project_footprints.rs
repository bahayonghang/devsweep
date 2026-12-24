//! Pure, non-authoritative logical occupancy projection over completed observations.
//! Paths are normalized lexically; this does not prove live file identity, resolve
//! links, or account for shared physical allocation. Cleanup rows remain unchanged.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use crate::{
    filesystem::normalize_absolute_path,
    model::{Scope, TargetKind, UntrustedTarget},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FootprintCategory {
    Artifact,
    Dependency,
    Other,
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FootprintAttribution {
    Owned,
    Shared,
    Unresolved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFootprint {
    /// Original report root spelling, one per normalized owner, in stable order.
    pub owner_roots: Vec<PathBuf>,
    /// All report rows retained for explaining a merged or excluded footprint.
    pub target_indices: Vec<usize>,
    pub(crate) category: FootprintCategory,
    /// A logical lower bound when incomplete; never promised physical reclaim.
    pub logical_bytes: u64,
    pub size_complete: bool,
    pub attribution: FootprintAttribution,
}

/// Report evidence needed for a project subtotal. A missing owner denotes
/// global scope. No action or cleanup intent participates in attribution.
pub struct ProjectObservation<'a> {
    pub owner: Option<&'a Path>,
    pub kind: &'a TargetKind,
    pub rule_id: &'a str,
    pub bytes: u64,
    pub complete: bool,
}

impl<'a> From<&'a UntrustedTarget> for ProjectObservation<'a> {
    fn from(target: &'a UntrustedTarget) -> Self {
        Self {
            owner: match &target.scope {
                Scope::Project { root } => Some(root),
                Scope::Global => None,
            },
            kind: &target.kind,
            rule_id: &target.rule_id,
            bytes: target.estimated_bytes,
            complete: target.size_complete,
        }
    }
}

/// Groups equal/nested report paths regardless of cleanup method. Shared/global
/// overlaps and invalid paths remain visible but cannot enter an owner's total.
/// No filesystem access or command execution is performed, including on replay.
pub(crate) fn project_footprints(targets: &[UntrustedTarget]) -> Vec<ProjectFootprint> {
    let index = FootprintIndex::new(targets.iter().map(|target| target.path.as_deref()));
    let mut result = Vec::new();
    index.projects(
        |row| ProjectObservation::from(&targets[row]),
        |footprint| result.push(footprint),
    );
    result
}

/// Lexical order of one observation set. Subset changes need neither path
/// normalization nor a sort. Indices always refer to the original input order.
#[derive(Clone, Debug, Default)]
pub struct FootprintIndex {
    located: Vec<(String, usize)>,
    unlocated: Vec<usize>,
}

struct Measurement {
    start: usize,
    observed: u64,
    complete: bool,
    children: u64,
    overflowed: bool,
}

impl FootprintIndex {
    /// Index recorded paths without consulting the filesystem. Missing or
    /// invalid paths are independent measurements, never evidence of overlap.
    pub fn new<'a>(paths: impl IntoIterator<Item = Option<&'a Path>>) -> Self {
        let paths = paths.into_iter();
        let mut located = Vec::with_capacity(paths.size_hint().0);
        let mut unlocated = Vec::new();
        for (index, path) in paths.enumerate() {
            let key = path.and_then(|path| {
                path.to_str()?;
                normalize_absolute_path(path).ok()
            });
            if let Some(mut key) = key {
                // Include a separator in the key to distinguish siblings
                // like cache and cache-2 while keeping descendants contiguous.
                if !key.ends_with('/') {
                    key.push('/');
                }
                located.push((key, index));
            } else {
                unlocated.push(index);
            }
        }
        located.sort_unstable();
        Self { located, unlocated }
    }

    /// Visit project footprints once, even if multiple owners share storage.
    /// Global observations still participate in overlap detection.
    pub fn projects<'a>(
        &self,
        observe: impl Fn(usize) -> ProjectObservation<'a>,
        mut emit: impl FnMut(ProjectFootprint),
    ) {
        for &row in &self.unlocated {
            let source = observe(row);
            if let Some(owner) = source.owner {
                emit(ProjectFootprint {
                    owner_roots: vec![owner.to_owned()],
                    target_indices: vec![row],
                    category: category(source.kind),
                    logical_bytes: source.bytes,
                    size_complete: false,
                    attribution: FootprintAttribution::Unresolved,
                });
            }
        }
        self.visit(
            |row| {
                let source = observe(row);
                Some((source.bytes, source.complete))
            },
            |group, bytes, complete| {
                if group.iter().any(|(_, row)| observe(*row).owner.is_some()) {
                    let indices = group.iter().map(|(_, row)| *row).collect();
                    emit(summarize(&observe, indices, bytes, complete));
                }
            },
        );
    }

    /// Supply (bytes, complete) for participating rows, None for other rows.
    /// Emit the enclosing row, logical bytes and confidence once per footprint.
    pub fn measure(
        &self,
        mut observe: impl FnMut(usize) -> Option<(u64, bool)>,
        mut emit: impl FnMut(usize, u64, bool),
    ) {
        for &index in &self.unlocated {
            if let Some((bytes, complete)) = observe(index) {
                emit(index, bytes, complete);
            }
        }
        self.visit(observe, |group, bytes, complete| {
            emit(group[0].1, bytes, complete)
        });
    }

    fn visit(
        &self,
        mut observe: impl FnMut(usize) -> Option<(u64, bool)>,
        mut emit: impl FnMut(&[(String, usize)], u64, bool),
    ) {
        let mut stack = Vec::<Measurement>::new();
        let mut cursor = 0;
        while let Some((path, _)) = self.located.get(cursor) {
            while stack
                .last()
                .is_some_and(|parent| !path.starts_with(&self.located[parent.start].0))
            {
                self.finish(&mut stack, cursor, &mut emit);
            }
            let mut start = None;
            let mut observed = 0;
            let mut complete_size = None;
            let mut conflicting = false;
            while let Some((key, index)) = self.located.get(cursor)
                && key == path
            {
                if let Some((bytes, complete)) = observe(*index) {
                    start.get_or_insert(cursor);
                    observed = observed.max(bytes);
                    if complete {
                        conflicting |= complete_size.is_some_and(|size| size != bytes);
                        complete_size = Some(bytes);
                    }
                }
                cursor += 1;
            }
            if let Some(start) = start {
                stack.push(Measurement {
                    start,
                    observed,
                    complete: !conflicting && complete_size == Some(observed),
                    children: 0,
                    overflowed: false,
                });
            }
        }
        while !stack.is_empty() {
            self.finish(&mut stack, cursor, &mut emit);
        }
    }

    fn finish(
        &self,
        stack: &mut Vec<Measurement>,
        end: usize,
        emit: &mut impl FnMut(&[(String, usize)], u64, bool),
    ) {
        let frame = stack.pop().expect("nonempty measurement stack");
        let bytes = frame.observed.max(frame.children);
        if let Some(parent) = stack.last_mut() {
            parent.overflowed |= frame.overflowed || parent.children.checked_add(bytes).is_none();
            parent.children = parent.children.saturating_add(bytes);
        } else {
            emit(
                &self.located[frame.start..end],
                bytes,
                frame.complete && !frame.overflowed && frame.observed >= frame.children,
            );
        }
    }
}

fn summarize<'a>(
    observe: &impl Fn(usize) -> ProjectObservation<'a>,
    indices: Vec<usize>,
    logical_bytes: u64,
    complete: bool,
) -> ProjectFootprint {
    let mut owners = BTreeMap::new();
    let mut unresolved = false;
    let mut global = false;
    let mut shared_owner = false;
    let mut category = category(observe(indices[0]).kind);
    for index in &indices {
        let target = observe(*index);
        shared_owner |= target.rule_id == crate::rules::RUST_SHARED_TARGET_RULE_DOC.id;
        match target.owner {
            Some(root) => match root
                .to_str()
                .and_then(|_| normalize_absolute_path(root).ok())
            {
                Some(key) => {
                    owners.entry(key).or_insert_with(|| root.to_owned());
                }
                None => {
                    unresolved = true;
                    owners.insert(format!("unresolved:{index}"), root.to_owned());
                }
            },
            None => global = true,
        }
        if category != self::category(target.kind) {
            category = FootprintCategory::Mixed;
        }
    }
    let attribution = if unresolved || category == FootprintCategory::Mixed {
        FootprintAttribution::Unresolved
    } else if global || shared_owner || owners.len() != 1 {
        FootprintAttribution::Shared
    } else {
        FootprintAttribution::Owned
    };
    ProjectFootprint {
        owner_roots: owners.into_values().collect(),
        target_indices: indices,
        category,
        logical_bytes,
        size_complete: attribution == FootprintAttribution::Owned && complete,
        attribution,
    }
}

fn category(kind: &TargetKind) -> FootprintCategory {
    match kind {
        TargetKind::BuildArtifacts | TargetKind::TestCache | TargetKind::ToolCache => {
            FootprintCategory::Artifact
        }
        TargetKind::DependencyDirectory | TargetKind::VirtualEnv => FootprintCategory::Dependency,
        TargetKind::PackageCache | TargetKind::InstallerPackage => FootprintCategory::Other,
    }
}

#[cfg(test)]
mod tests {
    use crate::model::{CleanupIntent, Ecosystem, RiskLevel, TargetId};

    use super::*;

    fn base() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"Q:\unavailable-fixture")
        } else {
            PathBuf::from("/unavailable-fixture")
        }
    }

    fn target(id: &str, path: &str, bytes: u64) -> UntrustedTarget {
        UntrustedTarget {
            id: TargetId::new(id),
            rule_id: "rust.target".into(),
            scope: Scope::Project {
                root: base().join("workspace"),
            },
            ecosystem: Ecosystem::Rust,
            kind: TargetKind::BuildArtifacts,
            path: Some(base().join(path)),
            estimated_bytes: bytes,
            size_complete: true,
            sizing_warnings: vec![],
            last_modified: None,
            risk: RiskLevel::Low,
            reversible: false,
            selected_by_default: false,
            evidence: vec![],
            intent: CleanupIntent::InspectOnly {
                rule_id: "rust.target".into(),
            },
        }
    }

    #[test]
    fn counts_equal_paths_once_without_changing_actions_or_selection() {
        let first = target("cargo", "cache/target", 100);
        let mut second = target("other-action", "cache/./target", 100);
        second.intent = CleanupIntent::RunBuiltInAction {
            provider_id: "rust".into(),
            action_id: "clean".into(),
        };
        second.selected_by_default = true;
        let targets = vec![first, second];
        let before = targets.clone();
        let footprints = project_footprints(&targets);
        assert_eq!(targets, before);
        assert_eq!(footprints.len(), 1);
        assert_eq!(footprints[0].logical_bytes, 100);
        assert!(footprints[0].size_complete);
        assert_eq!(footprints[0].target_indices.len(), 2);
        assert_eq!(footprints[0].attribution, FootprintAttribution::Owned);
    }

    #[test]
    fn combines_nested_paths_but_keeps_similar_siblings_separate() {
        let targets = vec![
            target("nested", "cache/target/debug", 80),
            target("sibling", "cache/target-2", 30),
            target("outer", "cache/target", 100),
        ];
        let footprints = project_footprints(&targets);
        assert_eq!(footprints.len(), 2);
        assert_eq!(
            footprints.iter().map(|row| row.logical_bytes).sum::<u64>(),
            130
        );
        assert!(footprints.iter().all(|row| row.size_complete));
    }

    #[test]
    fn disjoint_children_supply_lower_bound_without_claiming_complete_parent() {
        let mut outer = target("outer", "cache", 0);
        outer.size_complete = false;
        let targets = vec![
            outer,
            target("a", "cache/a", 80),
            target("b", "cache/b", 70),
        ];
        let footprint = &project_footprints(&targets)[0];
        assert_eq!(footprint.logical_bytes, 150);
        assert!(!footprint.size_complete);
        let mut contradictory = targets.clone();
        contradictory[0].size_complete = true;
        contradictory[0].estimated_bytes = 100;
        assert!(!project_footprints(&contradictory)[0].size_complete);
    }

    #[test]
    fn conflicting_duplicate_measurements_are_partial_in_either_order() {
        let mut targets = vec![target("a", "cache", 100), target("b", "cache", 80)];
        for _ in 0..2 {
            let footprint = &project_footprints(&targets)[0];
            assert_eq!(footprint.logical_bytes, 100);
            assert!(!footprint.size_complete);
            targets.reverse();
        }
    }

    #[test]
    fn complete_duplicate_can_cover_a_matching_partial_measurement() {
        let mut partial = target("partial", "cache", 30);
        partial.size_complete = false;
        let footprint = &project_footprints(&[partial, target("complete", "cache", 100)])[0];
        assert_eq!(footprint.logical_bytes, 100);
        assert!(footprint.size_complete);
    }

    #[test]
    fn two_workspace_owners_or_global_overlap_are_never_attributed_to_each_project() {
        let first = target("a", "cache", 100);
        let mut second = target("b", "cache/debug", 80);
        second.scope = Scope::Project {
            root: base().join("other-workspace"),
        };
        let footprint = &project_footprints(&[first.clone(), second.clone()])[0];
        assert_eq!(footprint.attribution, FootprintAttribution::Shared);
        assert_eq!(footprint.owner_roots.len(), 2);
        assert!(!footprint.size_complete);
        second.scope = Scope::Global;
        let footprint = &project_footprints(&[first, second])[0];
        assert_eq!(footprint.attribution, FootprintAttribution::Shared);
        assert_eq!(footprint.owner_roots.len(), 1);
        let mut known_shared = target("known-shared", "alias/cache", 100);
        known_shared.rule_id = crate::rules::RUST_SHARED_TARGET_RULE_DOC.id.to_string();
        let footprint = &project_footprints(&[known_shared])[0];
        assert_eq!(footprint.attribution, FootprintAttribution::Shared);
        assert!(!footprint.size_complete);
    }

    #[test]
    fn global_shared_storage_is_omitted_and_dependencies_stay_separate() {
        let mut global = target("shared", "actions", 1_000);
        global.scope = Scope::Global;
        let mut dependency = target("dependency", "workspace/node_modules", 200);
        dependency.kind = TargetKind::DependencyDirectory;
        let footprints =
            project_footprints(&[global, dependency, target("build", "workspace/dist", 50)]);
        assert_eq!(footprints.len(), 2);
        assert_eq!(
            footprints
                .iter()
                .filter(|row| row.category == FootprintCategory::Artifact)
                .map(|row| row.logical_bytes)
                .sum::<u64>(),
            50
        );
        assert!(
            footprints
                .iter()
                .any(|row| row.category == FootprintCategory::Dependency)
        );
    }

    #[test]
    fn ambiguous_category_and_unlocated_paths_do_not_claim_exact_occupancy() {
        let first = target("a", "cache", 100);
        let mut dependency = target("b", "cache/deps", 50);
        dependency.kind = TargetKind::VirtualEnv;
        let footprint = &project_footprints(&[first.clone(), dependency])[0];
        assert_eq!(footprint.category, FootprintCategory::Mixed);
        assert_eq!(footprint.attribution, FootprintAttribution::Unresolved);
        for path in [None, Some(PathBuf::from("relative/path"))] {
            let mut unresolved = first.clone();
            unresolved.path = path;
            assert_eq!(
                project_footprints(&[unresolved])[0].attribution,
                FootprintAttribution::Unresolved
            );
        }
    }

    #[test]
    fn many_report_rows_remain_linear_after_sorting() {
        let targets = (0..10_000)
            .map(|index| target(&index.to_string(), &format!("cache/{index}"), 1))
            .collect::<Vec<_>>();
        let footprints = project_footprints(&targets);
        assert_eq!(footprints.len(), 10_000);
        assert_eq!(
            footprints.iter().map(|row| row.logical_bytes).sum::<u64>(),
            10_000
        );
    }

    #[test]
    fn volume_root_footprint_contains_descendants_on_the_current_platform() {
        let mut outer = target("outer", "unused", 100);
        outer.path = base().ancestors().last().map(PathBuf::from);
        let footprints = project_footprints(&[outer, target("child", "cache", 40)]);
        assert_eq!(footprints.len(), 1);
        assert_eq!(footprints[0].logical_bytes, 100);
        assert!(footprints[0].size_complete);
    }

    #[test]
    fn overflowing_disjoint_children_cannot_claim_a_complete_total() {
        let outer = target("outer", "cache", u64::MAX);
        let footprints = project_footprints(&[
            outer,
            target("a", "cache/a", u64::MAX),
            target("b", "cache/b", 1),
        ]);
        assert_eq!(footprints[0].logical_bytes, u64::MAX);
        assert!(!footprints[0].size_complete);
    }
}
