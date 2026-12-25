use super::*;
use crate::clean_map::DiskMap;
use devsweep_core::{
    model::{Evidence, RiskLevel, ScanPreviewDisposition, ScanPreviewSnapshot, ScanPreviewTarget},
    project_footprints::{FootprintAttribution, FootprintIndex, ProjectObservation},
};

pub(crate) const PREVIEW_MAX_ITEMS: usize = 60;
pub(crate) const PREVIEW_MAX_PER_GROUP: usize = 5;
pub(crate) const SCAN_PREVIEW_COALESCE: std::time::Duration = std::time::Duration::from_millis(200);

/// Authority-free observation projected from `ScanPreviewSnapshot` for active
/// scanning. Carries no cleanup intent, eligibility flag, or default selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanPreviewItem {
    pub id: String,
    pub scope: CleanRowScope,
    pub ecosystem: Ecosystem,
    pub kind: TargetKind,
    pub path: Option<String>,
    pub rule_id: String,
    pub bytes: u64,
    pub size_complete: bool,
    pub inspect_only: bool,
    pub risk: RiskLevel,
    pub occupancy: Option<devsweep_core::filesystem::occupancy::ProjectOccupancyRefusal>,
}

impl CleanPreviewItem {
    pub fn occupancy_label(&self, locale: Locale) -> Option<String> {
        use devsweep_core::filesystem::occupancy::ProjectOccupancyRefusal;
        self.occupancy.as_ref().map(|observed| match observed {
            ProjectOccupancyRefusal::Busy { owner } => match locale {
                Locale::En => format!("In use by {} (PID {})", owner.name, owner.pid),
                Locale::ZhCn => format!("{}（PID {}）正在占用", owner.name, owner.pid),
            },
            ProjectOccupancyRefusal::OwnershipUnknown { .. } => copy::pick(
                locale,
                "File occupancy could not be verified.",
                "无法确认目录内所有文件均未被占用。",
            )
            .to_string(),
        })
    }

    pub fn confidence(&self, locale: Locale) -> &'static str {
        if self.size_complete {
            copy::clean_row_confidence_verified(locale)
        } else if self.bytes == 0 {
            copy::clean_row_confidence_unknown(locale)
        } else {
            copy::clean_row_confidence_partial(locale)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanPreviewProjectGroup {
    pub root: String,
    pub exclusive: Option<CleanCapacity>,
    pub items: Vec<CleanPreviewItem>,
    pub total_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanPreviewGlobalGroup {
    pub id: String,
    pub ecosystem: Ecosystem,
    pub kind: TargetKind,
    pub review_only: bool,
    pub capacity: CleanCapacity,
    pub items: Vec<CleanPreviewItem>,
    pub total_count: usize,
}

/// Coalesced read-only projection built with `FootprintIndex` once per UI
/// refresh window, never on raw worker callbacks or per render frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CleanLivePreview {
    pub total_count: usize,
    pub shown_count: usize,
    pub overflow_count: usize,
    pub totals: CleanCapacity,
    pub verified_count: usize,
    pub partial_count: usize,
    pub shared: Option<CleanCapacity>,
    pub unresolved: Option<CleanCapacity>,
    pub project_groups: Vec<CleanPreviewProjectGroup>,
    pub global_groups: Vec<CleanPreviewGlobalGroup>,
    pub ecosystem_counts: Vec<(Ecosystem, usize)>,
}

fn preview_rule_id(target: &ScanPreviewTarget) -> &str {
    target
        .evidence
        .iter()
        .find_map(|fact| match fact {
            Evidence::RuleMatched { rule_id } => Some(rule_id.as_str()),
            _ => None,
        })
        .unwrap_or("")
}

fn preview_project_key(root: &Path) -> String {
    devsweep_core::filesystem::project_root_key(root).unwrap_or_else(|_| root.display().to_string())
}

fn preview_global_group_id(item: &CleanPreviewItem) -> String {
    if item.inspect_only {
        "review-only".to_string()
    } else if devsweep_core::rules::windows_stable_browser_product(&item.rule_id).is_some()
        || devsweep_core::rules::windows_communication_product(&item.rule_id).is_some()
        || item.rule_id == "windows.jetbrains.ide_cache"
    {
        item.rule_id.clone()
    } else {
        format!("{:?}-{:?}", item.ecosystem, item.kind).to_ascii_lowercase()
    }
}

impl CleanPreviewGlobalGroup {
    pub fn title(&self, locale: Locale) -> String {
        if let Some(product) = devsweep_core::rules::windows_communication_product(&self.id) {
            return match locale {
                Locale::En => format!("{product} · Web cache"),
                Locale::ZhCn => format!("{product} · 网页缓存"),
            };
        }
        if self.id == "windows.jetbrains.ide_cache" {
            return match locale {
                Locale::En => "JetBrains · IDE caches and indexes",
                Locale::ZhCn => "JetBrains · IDE 缓存和索引",
            }
            .into();
        }
        if let Some(product) = devsweep_core::rules::windows_stable_browser_product(&self.id) {
            return match locale {
                Locale::En => format!("{product} · Browser cache"),
                Locale::ZhCn => format!("{product} · 浏览器缓存"),
            };
        }
        copy::clean_group_title(locale, &self.ecosystem, &self.kind, self.review_only)
    }
}

impl CleanLivePreview {
    pub fn from_snapshot(snapshot: &ScanPreviewSnapshot) -> Self {
        let targets = &snapshot.targets;
        let index = FootprintIndex::new(targets.iter().map(|target| target.path.as_deref()));
        let mut totals = CleanCapacity::default();
        let mut verified_count = 0usize;
        let mut partial_count = 0usize;
        let mut measured = 0usize;
        index.measure(
            |i| Some((targets[i].estimated_bytes, targets[i].size_complete)),
            |_, bytes, complete| {
                totals.add(bytes, complete);
                measured += 1;
                if complete {
                    verified_count += 1;
                } else if bytes > 0 {
                    partial_count += 1;
                }
            },
        );
        let overlaps = measured < targets.len();

        let mut owned: HashMap<String, Option<CleanCapacity>> = HashMap::new();
        for target in targets {
            if let Scope::Project { root } = &target.scope {
                owned.entry(preview_project_key(root)).or_insert(None);
            }
        }
        let mut shared = None;
        let mut unresolved = None;
        if !owned.is_empty() {
            index.projects(
                |i| {
                    let target = &targets[i];
                    ProjectObservation {
                        owner: match &target.scope {
                            Scope::Project { root } => Some(root.as_path()),
                            Scope::Global => None,
                        },
                        kind: &target.kind,
                        rule_id: preview_rule_id(target),
                        bytes: target.estimated_bytes,
                        complete: target.size_complete,
                    }
                },
                |footprint| {
                    let subtotal = match footprint.attribution {
                        FootprintAttribution::Owned => {
                            let key = preview_project_key(&footprint.owner_roots[0]);
                            owned.entry(key).or_insert(None)
                        }
                        FootprintAttribution::Shared => &mut shared,
                        FootprintAttribution::Unresolved => &mut unresolved,
                    };
                    subtotal
                        .get_or_insert_default()
                        .add(footprint.logical_bytes, footprint.size_complete);
                },
            );
        }

        struct GlobalPreviewBucket {
            ecosystem: Ecosystem,
            kind: TargetKind,
            review_only: bool,
            indices: Vec<usize>,
            items: Vec<CleanPreviewItem>,
        }
        let mut project_buckets: HashMap<String, (String, Vec<CleanPreviewItem>)> = HashMap::new();
        let mut global_buckets: HashMap<String, GlobalPreviewBucket> = HashMap::new();
        for (i, target) in targets.iter().enumerate() {
            let item_scope = match &target.scope {
                Scope::Global => CleanRowScope::Global,
                Scope::Project { root } => CleanRowScope::Project {
                    root: root.display().to_string(),
                },
            };
            let item = CleanPreviewItem {
                id: target.id.as_str().to_string(),
                scope: item_scope,
                ecosystem: target.ecosystem.clone(),
                kind: target.kind.clone(),
                path: target.path.as_ref().map(|path| path.display().to_string()),
                rule_id: preview_rule_id(target).to_string(),
                bytes: target.estimated_bytes,
                size_complete: target.size_complete,
                inspect_only: target.disposition == ScanPreviewDisposition::InspectOnly,
                risk: target.risk.clone(),
                occupancy: target
                    .evidence
                    .iter()
                    .find_map(Evidence::project_occupancy)
                    .cloned(),
            };
            match &target.scope {
                Scope::Project { root } => {
                    let key = preview_project_key(root);
                    project_buckets
                        .entry(key)
                        .or_insert_with(|| (root.display().to_string(), Vec::new()))
                        .1
                        .push(item);
                }
                Scope::Global => {
                    let key = preview_global_group_id(&item);
                    let entry = global_buckets
                        .entry(key)
                        .or_insert_with(|| GlobalPreviewBucket {
                            ecosystem: item.ecosystem.clone(),
                            kind: item.kind.clone(),
                            review_only: item.inspect_only,
                            indices: Vec::new(),
                            items: Vec::new(),
                        });
                    entry.indices.push(i);
                    entry.items.push(item);
                }
            }
        }

        let mut project_groups: Vec<CleanPreviewProjectGroup> = project_buckets
            .into_iter()
            .map(|(key, (root, mut items))| {
                let exclusive = owned.get(&key).copied().flatten();
                let total_count = items.len();
                items.sort_by(|left, right| {
                    right
                        .bytes
                        .cmp(&left.bytes)
                        .then_with(|| left.id.cmp(&right.id))
                });
                CleanPreviewProjectGroup {
                    root,
                    exclusive,
                    items,
                    total_count,
                }
            })
            .collect();
        project_groups.sort_by(|left, right| {
            right
                .exclusive
                .map(|cap| cap.bytes)
                .cmp(&left.exclusive.map(|cap| cap.bytes))
                .then_with(|| left.root.cmp(&right.root))
        });

        let mut global_groups: Vec<CleanPreviewGlobalGroup> = global_buckets
            .into_iter()
            .map(|(id, bucket)| {
                let GlobalPreviewBucket {
                    ecosystem,
                    kind,
                    review_only,
                    indices,
                    mut items,
                } = bucket;
                let total_count = items.len();
                let mut capacity = CleanCapacity::default();
                if !overlaps || indices.len() == 1 {
                    for item in &items {
                        capacity.add(item.bytes, item.size_complete);
                    }
                } else {
                    index.measure(
                        |i| {
                            indices
                                .binary_search(&i)
                                .ok()
                                .map(|_| (targets[i].estimated_bytes, targets[i].size_complete))
                        },
                        |_, bytes, complete| capacity.add(bytes, complete),
                    );
                }
                items.sort_by(|left, right| {
                    right
                        .bytes
                        .cmp(&left.bytes)
                        .then_with(|| left.id.cmp(&right.id))
                });
                CleanPreviewGlobalGroup {
                    id,
                    ecosystem,
                    kind,
                    review_only,
                    capacity,
                    items,
                    total_count,
                }
            })
            .collect();
        global_groups.sort_by(|left, right| {
            right
                .capacity
                .bytes
                .cmp(&left.capacity.bytes)
                .then_with(|| left.id.cmp(&right.id))
        });

        // Apply deterministic per-group and total soft caps so very large scans
        // remain responsive while reporting the exact remaining item count.
        let total_count = targets.len();
        let mut shown_count = 0usize;
        let mut kept_projects = Vec::new();
        for mut group in project_groups {
            let allowed = PREVIEW_MAX_PER_GROUP.min(PREVIEW_MAX_ITEMS.saturating_sub(shown_count));
            if allowed == 0 {
                break;
            }
            group.items.truncate(allowed);
            shown_count += group.items.len();
            kept_projects.push(group);
        }
        let mut kept_globals = Vec::new();
        for mut group in global_groups {
            let allowed = PREVIEW_MAX_PER_GROUP.min(PREVIEW_MAX_ITEMS.saturating_sub(shown_count));
            if allowed == 0 {
                break;
            }
            group.items.truncate(allowed);
            shown_count += group.items.len();
            kept_globals.push(group);
        }

        let mut ecosystem_counts = Vec::<(Ecosystem, usize)>::new();
        for target in targets {
            if let Some((_, count)) = ecosystem_counts
                .iter_mut()
                .find(|(eco, _)| eco == &target.ecosystem)
            {
                *count += 1;
            } else {
                ecosystem_counts.push((target.ecosystem.clone(), 1));
            }
        }
        let eco_order = |eco: &Ecosystem| match eco {
            Ecosystem::Rust => 0u8,
            Ecosystem::Node => 1,
            Ecosystem::Python => 2,
            Ecosystem::Docker => 3,
            Ecosystem::Generic => 4,
        };
        ecosystem_counts.sort_by(|(left_eco, left_n), (right_eco, right_n)| {
            right_n
                .cmp(left_n)
                .then_with(|| eco_order(left_eco).cmp(&eco_order(right_eco)))
        });

        Self {
            total_count,
            shown_count,
            overflow_count: total_count.saturating_sub(shown_count),
            totals,
            verified_count,
            partial_count,
            shared,
            unresolved,
            project_groups: kept_projects,
            global_groups: kept_globals,
            ecosystem_counts,
        }
    }

    /// Returns `(value, detail)` for the verified capacity card. Zero targets
    /// and all-incomplete observations render `—` rather than a fabricated `0 B`.
    pub fn verified_metric(&self, locale: Locale) -> (String, String) {
        if self.total_count == 0 {
            return (
                "—".to_string(),
                copy::pick(locale, "Awaiting discoveries", "等待发现目标").to_string(),
            );
        }
        if self.verified_count == 0 {
            return (
                "—".to_string(),
                copy::pick(locale, "No complete measurements yet", "暂无完整测量").to_string(),
            );
        }
        let verified_bytes = self.totals.bytes.saturating_sub(self.totals.partial);
        (
            copy::clean_bytes_short(verified_bytes),
            match locale {
                Locale::En => format!("{} complete", self.verified_count),
                Locale::ZhCn => format!("{} 项完整测量", self.verified_count),
            },
        )
    }

    /// Returns `(value, detail)` for partial lower-bound and unknown observations.
    pub fn partial_unknown_metric(&self, locale: Locale) -> (String, String) {
        if self.total_count == 0 {
            return (
                "—".to_string(),
                copy::pick(locale, "Awaiting discoveries", "等待发现目标").to_string(),
            );
        }
        let partial = self.totals.partial;
        let unknown = self.totals.unknown;
        if partial > 0 && unknown > 0 {
            (
                copy::clean_capacity(locale, partial, true),
                match locale {
                    Locale::En => format!(
                        "{} partial lower bound · {unknown} unknown",
                        self.partial_count
                    ),
                    Locale::ZhCn => {
                        format!("{} 项下界估计 · {unknown} 项未知", self.partial_count)
                    }
                },
            )
        } else if partial > 0 {
            (
                copy::clean_capacity(locale, partial, true),
                match locale {
                    Locale::En => format!("{} partial lower bound", self.partial_count),
                    Locale::ZhCn => format!("{} 项下界估计", self.partial_count),
                },
            )
        } else if unknown > 0 {
            (
                unknown.to_string(),
                copy::pick(locale, "Size unknown", "容量未知").to_string(),
            )
        } else {
            (
                "0".to_string(),
                copy::pick(locale, "None incomplete", "无不完整项").to_string(),
            )
        }
    }

    pub fn project_exclusive_label(
        &self,
        exclusive: Option<CleanCapacity>,
        locale: Locale,
    ) -> String {
        match exclusive {
            Some(total) => format!(
                "{} · {}",
                copy::pick(locale, "Project only", "项目独占"),
                total.label(locale)
            ),
            None => {
                copy::pick(locale, "No exclusive measurement", "没有项目独占容量数据").to_string()
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Overview {
    pub map: DiskMap,
    pub mapped: CleanCapacity,
    pub recommended: CleanCapacity,
    pub review: CleanCapacity,
    pub blocked: CleanCapacity,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ProjectTotals {
    pub owned: HashMap<String, Option<CleanCapacity>>,
    pub shared: Option<CleanCapacity>,
    pub unresolved: Option<CleanCapacity>,
}

/// The core index stays in report order even when the display is sorted.
#[derive(Clone, Debug, Default)]
pub(super) struct Footprints {
    index: FootprintIndex,
    positions: Vec<usize>,
    pub(super) capacity: CleanCapacity,
    overlaps: bool,
}

#[cfg(test)]
thread_local! {
    pub(super) static PATH_OBSERVATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn observed_path<'a>(row: &'a CleanRow, plan: Option<&'a UntrustedPlan>) -> Option<&'a Path> {
    #[cfg(test)]
    PATH_OBSERVATIONS.set(PATH_OBSERVATIONS.get() + 1);
    match row.target(plan) {
        Some(target) => target.path.as_deref(),
        None => row.path.as_deref().map(Path::new),
    }
}

impl Footprints {
    pub fn index(rows: &[CleanRow], plan: Option<&UntrustedPlan>) -> (Self, ProjectTotals) {
        // Use original paths when present, not their lossy display strings.
        let paths = rows.iter().map(|row| observed_path(row, plan));
        let index = FootprintIndex::new(paths);
        let mut capacity = CleanCapacity::default();
        let mut count = 0;
        index.measure(
            |i| Some((rows[i].bytes, rows[i].size_complete)),
            |_, bytes, complete| {
                capacity.add(bytes, complete);
                count += 1;
            },
        );
        let mut totals = ProjectTotals::default();
        for row in rows {
            if let CleanRowScope::Project { root } = &row.scope
                && !totals.owned.contains_key(root)
            {
                totals.owned.insert(root.clone(), None);
            }
        }
        if !totals.owned.is_empty() {
            index.projects(
                |i| {
                    if let Some(target) = rows[i].target(plan) {
                        return ProjectObservation::from(target);
                    }
                    let row = &rows[i];
                    ProjectObservation {
                        owner: match &row.scope {
                            CleanRowScope::Project { root } => Some(Path::new(root)),
                            CleanRowScope::Global => None,
                        },
                        kind: &row.kind,
                        rule_id: &row.rule_id,
                        bytes: row.bytes,
                        complete: row.size_complete,
                    }
                },
                |footprint| {
                    let subtotal = match footprint.attribution {
                        FootprintAttribution::Owned => {
                            let root = &footprint.owner_roots[0];
                            totals.owned.get_mut(root.to_str().unwrap()).unwrap()
                        }
                        FootprintAttribution::Shared => &mut totals.shared,
                        FootprintAttribution::Unresolved => &mut totals.unresolved,
                    };
                    subtotal
                        .get_or_insert_default()
                        .add(footprint.logical_bytes, footprint.size_complete);
                },
            );
        }
        let footprints = Self {
            index,
            positions: (0..rows.len()).collect(),
            capacity,
            overlaps: count < rows.len(),
        };
        (footprints, totals)
    }

    pub fn reordered(&mut self, rows: &[CleanRow]) {
        for (index, row) in rows.iter().enumerate() {
            self.positions[row.plan_index as usize] = index;
        }
    }

    pub fn measure<'a>(
        &self,
        rows: &'a [CleanRow],
        mut include: impl FnMut(&CleanRow) -> bool,
        mut emit: impl FnMut(&'a CleanRow, u64, bool),
    ) {
        self.index.measure(
            |i| {
                let row = &rows[self.positions[i]];
                include(row).then_some((row.bytes, row.size_complete))
            },
            |i, bytes, complete| emit(&rows[self.positions[i]], bytes, complete),
        );
    }

    pub fn moved(
        &self,
        outcomes: &HashMap<usize, (usize, u64, bool)>,
        groups: &mut [CleanResultGroup],
    ) {
        self.index.measure(
            |i| {
                outcomes
                    .get(&i)
                    .map(|&(_, bytes, complete)| (bytes, complete))
            },
            |i, bytes, complete| groups[outcomes[&i].0].moved.add(bytes, complete),
        );
    }
}

impl CleanWorkbench {
    pub(super) fn measure_categories(&mut self, blocked: &BTreeSet<String>) {
        let recommended = |row: &CleanRow| row.selected_by_default && !blocked.contains(&row.id);
        self.recommended = CleanCapacity::default();
        self.footprints
            .measure(&self.rows, recommended, |_, bytes, complete| {
                self.recommended.add(bytes, complete)
            });
        if let [group] = self.groups.as_mut_slice() {
            group.capacity = self.footprints.capacity;
            group.recommended = self.recommended;
            return;
        }

        // Categories are bounded by the rule catalogue and ecosystem/kind pairs,
        // not by project count. Measure each subset independently of enclosing
        // paths in other categories, using report indices even after a sort.
        for (index, group) in self.groups.iter_mut().enumerate() {
            if !self.footprints.overlaps || group.ids.len() == 1 {
                for id in &group.ids {
                    let item = &self.rows[self.row_index[id]];
                    group.capacity.add(item.bytes, item.size_complete);
                    if recommended(item) {
                        group.recommended.add(item.bytes, item.size_complete);
                    }
                }
                continue;
            }

            let member =
                |row: &CleanRow| self.group_by_plan_index[row.plan_index as usize] == index;
            self.footprints
                .measure(&self.rows, member, |_, bytes, complete| {
                    group.capacity.add(bytes, complete)
                });
            if !group.selectable_ids.is_empty() {
                self.footprints.measure(
                    &self.rows,
                    |row| member(row) && recommended(row),
                    |_, bytes, complete| group.recommended.add(bytes, complete),
                );
            }
        }
    }
}

impl CleanCapacity {
    pub(crate) fn add(&mut self, bytes: u64, complete: bool) {
        self.bytes = self.bytes.saturating_add(bytes);
        if !complete {
            self.incomplete += 1;
            self.partial = self.partial.saturating_add(bytes);
            self.unknown += usize::from(bytes == 0);
        }
    }

    pub(super) fn merge(&mut self, value: Self) {
        self.bytes = self.bytes.saturating_add(value.bytes);
        self.incomplete += value.incomplete;
        self.partial = self.partial.saturating_add(value.partial);
        self.unknown += value.unknown;
    }

    pub fn label(self, locale: Locale) -> String {
        let mut parts = Vec::with_capacity(3);
        let verified = self.bytes - self.partial;
        if verified > 0 || self.incomplete == 0 {
            parts.push(format!(
                "{} {}",
                copy::pick(locale, "Verified", "已核实"),
                copy::clean_bytes_short(verified)
            ));
        }
        if self.partial > 0 {
            parts.push(copy::clean_capacity(locale, self.partial, true));
        }
        if self.unknown > 0 {
            parts.push(match locale {
                Locale::En => format!("{} unknown", self.unknown),
                Locale::ZhCn => format!("{} 项未知", self.unknown),
            });
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod scan_preview_tests {
    use std::time::Duration;

    use devsweep_core::model::{
        Evidence, RiskLevel, ScanPreviewDisposition, ScanPreviewSnapshot, ScanPreviewTarget,
        ScanPreviewTotals, Scope,
    };

    use super::*;

    fn preview_target(
        id: &str,
        scope: Scope,
        path: Option<&str>,
        rule_id: &str,
        class: (Ecosystem, TargetKind),
        size: (u64, bool),
    ) -> ScanPreviewTarget {
        let (ecosystem, kind) = class;
        let (bytes, complete) = size;
        ScanPreviewTarget {
            id: TargetId::new(id),
            scope,
            ecosystem,
            kind,
            path: path.map(PathBuf::from),
            estimated_bytes: bytes,
            size_complete: complete,
            sizing_warnings: Vec::new(),
            last_modified: None,
            risk: RiskLevel::Low,
            disposition: ScanPreviewDisposition::Candidate,
            evidence: vec![Evidence::RuleMatched {
                rule_id: rule_id.to_owned(),
            }],
        }
    }

    fn snapshot(targets: Vec<ScanPreviewTarget>) -> ScanPreviewSnapshot {
        let mut totals = ScanPreviewTotals {
            target_count: targets.len() as u64,
            ..Default::default()
        };
        for target in &targets {
            if target.size_complete {
                totals.verified_bytes =
                    totals.verified_bytes.saturating_add(target.estimated_bytes);
            } else if target.estimated_bytes > 0 {
                totals.partial_lower_bound_bytes = totals
                    .partial_lower_bound_bytes
                    .saturating_add(target.estimated_bytes);
            } else {
                totals.unknown_target_count += 1;
            }
        }
        ScanPreviewSnapshot { targets, totals }
    }

    fn base_root(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:/review-work/{name}"))
        } else {
            PathBuf::from(format!("/review-work/{name}"))
        }
    }

    #[test]
    fn progress_slot_preserves_snapshot_across_phase_only_updates() {
        let mut slot = CleanScanProgress::default();
        let root = base_root("alpha/app");
        let snap = snapshot(vec![
            preview_target(
                "t-1",
                Scope::Project { root: root.clone() },
                Some(&root.join(".pytest_cache").to_string_lossy()),
                "python.pytest_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (1024, true),
            ),
            preview_target(
                "t-2",
                Scope::Project { root: root.clone() },
                Some(&root.join(".mypy_cache").to_string_lossy()),
                "python.mypy_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (2048, true),
            ),
            preview_target(
                "t-3",
                Scope::Project { root: root.clone() },
                Some(&root.join("target").to_string_lossy()),
                "rust.target",
                (Ecosystem::Rust, TargetKind::BuildArtifacts),
                (4096, false),
            ),
        ]);
        slot.observe_snapshot(ScanPhase::Projects, snap);
        let first_seq = slot.preview_seq();
        slot.observe_phase(ScanPhase::Global);
        slot.observe_phase(ScanPhase::Global);

        assert_eq!(slot.phase(), Some(ScanPhase::Global));
        assert_eq!(slot.found(), 3);
        assert_eq!(slot.preview_seq(), first_seq);
        assert_eq!(slot.preview().expect("snapshot kept").targets.len(), 3);

        let mut stale = CleanScanProgress::default();
        stale.observe_phase(ScanPhase::Projects);
        slot.merge_from(&stale);
        assert_eq!(slot.phase(), Some(ScanPhase::Global));
        assert_eq!(slot.stage(), Some(CleanScanStage::Global));
        assert_eq!(
            slot.preview()
                .expect("stale merge keeps snapshot")
                .targets
                .len(),
            3
        );
        assert_eq!(slot.found(), 3);

        let mut wrong_stage = CleanScanProgress::default();
        wrong_stage.observe_downloads_stage();
        slot.merge_from(&wrong_stage);
        assert_eq!(slot.phase(), Some(ScanPhase::Global));
        assert_eq!(slot.stage(), Some(CleanScanStage::Global));
    }

    #[test]
    fn progress_coalesces_within_window_flushes_trailing_and_bypasses_boundaries() {
        let mut wb = CleanWorkbench::new();
        wb.on_scan_started(CleanScope::All);
        let t0 = std::time::Instant::now();
        let root = base_root("proj");
        let make = |n: usize| {
            let targets = (0..n)
                .map(|i| {
                    preview_target(
                        &format!("t-{i}"),
                        Scope::Project { root: root.clone() },
                        Some(&root.join(format!("c-{i}")).to_string_lossy()),
                        "python.pytest_cache",
                        (Ecosystem::Python, TargetKind::TestCache),
                        (1024, true),
                    )
                })
                .collect();
            snapshot(targets)
        };

        let mut slot = CleanScanProgress::default();
        slot.observe_snapshot(ScanPhase::Projects, make(1));
        assert!(wb.on_scan_progress_at(slot.clone(), t0));
        assert_eq!(wb.live_preview().unwrap().total_count, 1);

        slot.observe_snapshot(ScanPhase::Projects, make(3));
        assert!(!wb.on_scan_progress_at(slot.clone(), t0 + Duration::from_millis(50)));
        assert_eq!(wb.live_preview().unwrap().total_count, 1);

        slot.observe_snapshot(ScanPhase::Projects, make(5));
        assert!(!wb.on_scan_progress_at(slot.clone(), t0 + Duration::from_millis(120)));
        assert_eq!(wb.live_preview().unwrap().total_count, 1);

        assert!(!wb.flush_pending_progress_at(t0 + Duration::from_millis(199)));
        assert!(wb.flush_pending_progress_at(t0 + Duration::from_millis(200)));
        assert_eq!(wb.live_preview().unwrap().total_count, 5);

        // Phase change bypasses coalesce window and retains snapshot.
        slot.observe_phase(ScanPhase::Global);
        assert!(wb.on_scan_progress_at(slot.clone(), t0 + Duration::from_millis(210)));
        assert_eq!(wb.live_preview().unwrap().total_count, 5);
        assert!(wb.scan_progress_label(Locale::En).contains("Global"));

        // Cancel wait flushes pending snapshot immediately.
        slot.observe_snapshot(ScanPhase::Global, make(6));
        assert!(!wb.on_scan_progress_at(slot.clone(), t0 + Duration::from_millis(220)));
        assert!(wb.mark_scan_cancel_requested());
        assert_eq!(wb.live_preview().unwrap().total_count, 6);
        assert!(
            wb.scan_progress_label(Locale::En)
                .contains("Cancellation requested")
        );

        // Terminal clears live preview.
        wb.on_scan_result(CleanScanPayload {
            rows: Vec::new(),
            plan: None,
            outcome: CleanScanOutcome::Canceled,
            detail: None,
        });
        assert!(wb.live_preview().is_none());
        assert!(!wb.scan_cancel_requested());
    }

    #[test]
    fn preview_dedupes_ranks_exclusive_separates_shared_and_keeps_same_basename_distinct() {
        let a = base_root("alpha/app");
        let b = base_root("beta/app");
        let c = base_root("gamma/app");
        let shared = base_root("shared-target");
        let snap = snapshot(vec![
            preview_target(
                "a-shared",
                Scope::Project { root: a.clone() },
                Some(&shared.to_string_lossy()),
                "rust.target.shared",
                (Ecosystem::Rust, TargetKind::BuildArtifacts),
                (400 << 20, false),
            ),
            preview_target(
                "b-parent",
                Scope::Project { root: b.clone() },
                Some(&b.join("target").to_string_lossy()),
                "rust.target",
                (Ecosystem::Rust, TargetKind::BuildArtifacts),
                (10 << 20, false),
            ),
            preview_target(
                "b-child",
                Scope::Project { root: b.clone() },
                Some(&b.join("target/.pytest_cache").to_string_lossy()),
                "python.pytest_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (100 << 20, true),
            ),
            preview_target(
                "c-only",
                Scope::Project { root: c.clone() },
                Some(&c.join(".mypy_cache").to_string_lossy()),
                "python.mypy_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (50 << 20, true),
            ),
            preview_target(
                "u-1",
                Scope::Project { root: c.clone() },
                None,
                "python.pytest_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (7 << 20, false),
            ),
        ]);

        let live = CleanLivePreview::from_snapshot(&snap);
        assert_eq!(live.project_groups.len(), 3);
        // Ranked: b (100 MiB partial) > c (50 MiB verified) > a (None exclusive)
        assert_eq!(live.project_groups[0].root, b.to_string_lossy());
        assert_eq!(live.project_groups[0].exclusive.unwrap().bytes, 100 << 20);
        assert_eq!(live.project_groups[1].root, c.to_string_lossy());
        assert_eq!(live.project_groups[1].exclusive.unwrap().bytes, 50 << 20);
        assert_eq!(live.project_groups[2].root, a.to_string_lossy());
        assert!(live.project_groups[2].exclusive.is_none());
        assert_eq!(
            live.project_exclusive_label(live.project_groups[2].exclusive, Locale::En),
            "No exclusive measurement"
        );
        assert_eq!(live.shared.unwrap().bytes, 400 << 20);
        assert_eq!(live.unresolved.unwrap().bytes, 7 << 20);
    }

    #[test]
    fn preview_distinguishes_empty_true_zero_and_all_unknown() {
        let root = base_root("zero");
        let empty = CleanLivePreview::from_snapshot(&snapshot(Vec::new()));
        assert_eq!(empty.verified_metric(Locale::En).0, "—");
        assert_eq!(empty.partial_unknown_metric(Locale::En).0, "—");

        let true_zero = CleanLivePreview::from_snapshot(&snapshot(vec![preview_target(
            "z-1",
            Scope::Project { root: root.clone() },
            Some(&root.join("empty").to_string_lossy()),
            "python.pytest_cache",
            (Ecosystem::Python, TargetKind::TestCache),
            (0, true),
        )]));
        assert_eq!(true_zero.verified_count, 1);
        assert_eq!(true_zero.verified_metric(Locale::En).0, "0 B");
        assert_eq!(true_zero.partial_unknown_metric(Locale::En).0, "0");

        let all_unknown = CleanLivePreview::from_snapshot(&snapshot(vec![
            preview_target(
                "u-1",
                Scope::Project { root: root.clone() },
                Some(&root.join("a").to_string_lossy()),
                "python.pytest_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (0, false),
            ),
            preview_target(
                "u-2",
                Scope::Project { root: root.clone() },
                Some(&root.join("b").to_string_lossy()),
                "python.mypy_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (0, false),
            ),
        ]));
        assert_eq!(all_unknown.verified_count, 0);
        assert_eq!(all_unknown.verified_metric(Locale::En).0, "—");
        assert!(
            all_unknown
                .partial_unknown_metric(Locale::En)
                .0
                .contains("2")
        );

        let mixed = CleanLivePreview::from_snapshot(&snapshot(vec![
            preview_target(
                "p-1",
                Scope::Project { root: root.clone() },
                Some(&root.join("partial").to_string_lossy()),
                "rust.target",
                (Ecosystem::Rust, TargetKind::BuildArtifacts),
                (4096, false),
            ),
            preview_target(
                "u-3",
                Scope::Project { root: root.clone() },
                Some(&root.join("unknown").to_string_lossy()),
                "python.pytest_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (0, false),
            ),
        ]));
        let (mixed_val, mixed_detail) = mixed.partial_unknown_metric(Locale::En);
        assert!(mixed_val.contains("4.0 KiB"));
        assert!(mixed_detail.contains("1 partial lower bound"));
        assert!(mixed_detail.contains("1 unknown"));
        let (_, mixed_detail_zh) = mixed.partial_unknown_metric(Locale::ZhCn);
        assert!(mixed_detail_zh.contains("1 项下界估计"));
        assert!(mixed_detail_zh.contains("1 项未知"));
    }

    #[test]
    fn preview_merges_equivalent_project_root_spellings_keeping_first() {
        let first = base_root("Mixed/App");
        let second = if cfg!(windows) {
            PathBuf::from(r"C:\review-work\mixed\app\")
        } else {
            PathBuf::from("/review-work//Mixed/App/")
        };
        let live = CleanLivePreview::from_snapshot(&snapshot(vec![
            preview_target(
                "t-1",
                Scope::Project {
                    root: first.clone(),
                },
                Some(&first.join(".pytest_cache").to_string_lossy()),
                "python.pytest_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (1024, true),
            ),
            preview_target(
                "t-2",
                Scope::Project { root: second },
                Some(&first.join("target").to_string_lossy()),
                "rust.target",
                (Ecosystem::Rust, TargetKind::BuildArtifacts),
                (2048, true),
            ),
        ]));
        assert_eq!(live.project_groups.len(), 1);
        assert_eq!(live.project_groups[0].root, first.display().to_string());
        assert_eq!(live.project_groups[0].total_count, 2);
        assert_eq!(live.project_groups[0].exclusive.unwrap().bytes, 3072);
    }

    #[test]
    fn preview_soft_cap_truncates_per_group_and_globally() {
        let single_root = base_root("mono");
        let many_in_one = (0..8)
            .map(|i| {
                preview_target(
                    &format!("m-{i}"),
                    Scope::Project {
                        root: single_root.clone(),
                    },
                    Some(&single_root.join(format!("pkg-{i}")).to_string_lossy()),
                    "python.pytest_cache",
                    (Ecosystem::Python, TargetKind::TestCache),
                    ((i as u64 + 1) * 1024, true),
                )
            })
            .collect();
        let live_one = CleanLivePreview::from_snapshot(&snapshot(many_in_one));
        assert_eq!(live_one.total_count, 8);
        assert_eq!(live_one.shown_count, PREVIEW_MAX_PER_GROUP);
        assert_eq!(live_one.overflow_count, 3);
        assert_eq!(
            live_one.project_groups[0].items.len(),
            PREVIEW_MAX_PER_GROUP
        );

        let mut many_projects = Vec::new();
        for p in 0..15 {
            let root = base_root(&format!("p-{p:02}"));
            for i in 0..5 {
                many_projects.push(preview_target(
                    &format!("p-{p}-t-{i}"),
                    Scope::Project { root: root.clone() },
                    Some(&root.join(format!("c-{i}")).to_string_lossy()),
                    "python.pytest_cache",
                    (Ecosystem::Python, TargetKind::TestCache),
                    (1024, true),
                ));
            }
        }
        let live_many = CleanLivePreview::from_snapshot(&snapshot(many_projects));
        assert_eq!(live_many.total_count, 75);
        assert_eq!(live_many.shown_count, PREVIEW_MAX_ITEMS);
        assert_eq!(live_many.overflow_count, 15);
    }

    #[test]
    fn stages_follow_effective_scope_and_scanning_grants_no_authority() {
        let mut wb = CleanWorkbench::new();
        wb.on_scan_started(CleanScope::All);
        wb.set_effective_scope(CleanScope::Project);
        assert!(wb.global_omitted());
        assert_eq!(
            wb.scan_stages(),
            vec![CleanScanStageEntry {
                stage: CleanScanStage::Projects,
                status: CleanScanStageStatus::Active,
            }]
        );

        wb.on_scan_started(CleanScope::All);
        wb.set_effective_scope(CleanScope::All);
        assert!(!wb.global_omitted());
        assert_eq!(
            wb.scan_stages(),
            vec![
                CleanScanStageEntry {
                    stage: CleanScanStage::Projects,
                    status: CleanScanStageStatus::Active,
                },
                CleanScanStageEntry {
                    stage: CleanScanStage::Global,
                    status: CleanScanStageStatus::Pending,
                },
            ]
        );
        let root = base_root("p");
        let mut slot = CleanScanProgress::default();
        slot.observe_snapshot(
            ScanPhase::Projects,
            snapshot(vec![preview_target(
                "t-1",
                Scope::Project { root: root.clone() },
                Some(&root.join(".pytest_cache").to_string_lossy()),
                "python.pytest_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (4096, true),
            )]),
        );
        assert!(wb.on_scan_progress_at(slot.clone(), std::time::Instant::now()));
        slot.observe_phase(ScanPhase::Global);
        assert!(wb.on_scan_progress_at(slot, std::time::Instant::now()));
        assert_eq!(
            wb.scan_stages(),
            vec![
                CleanScanStageEntry {
                    stage: CleanScanStage::Projects,
                    status: CleanScanStageStatus::Completed,
                },
                CleanScanStageEntry {
                    stage: CleanScanStage::Global,
                    status: CleanScanStageStatus::Active,
                },
            ]
        );

        // Zero cleanup authority while scanning.
        assert!(wb.rows().is_empty());
        assert!(!wb.toggle_selected("t-1"));
        assert_eq!(wb.select_recommended(), 0);
        assert_eq!(wb.selected_count(), 0);
        assert!(wb.start_validation(1).is_none());
        assert!(wb.begin_execute().is_none());
        assert!(wb.preview().is_none());
    }

    #[test]
    fn downloads_progress_stays_distinct_from_global_and_preserves_snapshot() {
        let mut wb = CleanWorkbench::new();
        wb.on_scan_started(CleanScope::Downloads);

        let mut slot = CleanScanProgress::default();
        slot.observe_downloads_stage();
        assert!(wb.on_scan_progress_at(slot.clone(), std::time::Instant::now()));
        assert_eq!(
            wb.scan_stages(),
            vec![CleanScanStageEntry {
                stage: CleanScanStage::Downloads,
                status: CleanScanStageStatus::Active,
            }]
        );
        assert!(wb.live_preview().is_none());
        assert!(wb.scan_progress_label(Locale::En).contains("Downloads"));
        assert!(!wb.scan_progress_label(Locale::En).contains("Global"));
        assert!(wb.scan_progress_label(Locale::ZhCn).contains("下载目录"));
        assert!(!wb.scan_progress_label(Locale::ZhCn).contains("全局"));

        let msi = preview_target(
            "dl-1",
            Scope::Global,
            Some("C:/fixtures/downloads/installer.msi"),
            "windows.downloads.old_msi",
            (Ecosystem::Generic, TargetKind::InstallerPackage),
            (8192, true),
        );
        slot.observe_downloads_snapshot(snapshot(vec![msi]));
        assert_eq!(slot.stage(), Some(CleanScanStage::Downloads));
        assert_eq!(slot.phase(), None);
        assert!(wb.on_scan_progress_at(slot.clone(), std::time::Instant::now()));
        assert_eq!(wb.found_so_far(), 1);
        let live = wb.live_preview().expect("downloads preview visible");
        assert_eq!(live.total_count, 1);
        assert!(!live.global_groups[0].title(Locale::En).contains("Global"));
        assert!(!live.global_groups[0].title(Locale::ZhCn).contains("全局"));
        assert!(wb.scan_progress_label(Locale::En).contains("Downloads"));
        assert!(!wb.scan_progress_label(Locale::En).contains("Global"));
        assert!(wb.scan_progress_label(Locale::ZhCn).contains("下载目录"));
        assert!(!wb.scan_progress_label(Locale::ZhCn).contains("全局"));

        // Stage-only Downloads merge keeps the accumulated snapshot intact.
        let mut stage_only = CleanScanProgress::default();
        stage_only.observe_downloads_stage();
        slot.merge_from(&stage_only);
        assert_eq!(slot.stage(), Some(CleanScanStage::Downloads));
        assert_eq!(slot.phase(), None);
        assert_eq!(slot.found(), 1);
        assert_eq!(slot.preview().expect("snapshot preserved").targets.len(), 1);

        // Zero cleanup authority while scanning Downloads.
        assert!(wb.rows().is_empty());
        assert!(!wb.toggle_selected("dl-1"));
        assert_eq!(wb.select_recommended(), 0);
        assert_eq!(wb.selected_count(), 0);
        assert!(wb.start_validation(1).is_none());
        assert!(wb.begin_execute().is_none());
        assert!(wb.preview().is_none());
    }

    #[test]
    fn ecosystem_counts_cover_all_targets_and_scroll_anchor_preserves_reader_position() {
        let root = base_root("eco");
        let mut targets = Vec::new();
        for i in 0..7 {
            targets.push(preview_target(
                &format!("py-{i}"),
                Scope::Project { root: root.clone() },
                Some(&root.join(format!("p-{i}")).to_string_lossy()),
                "python.pytest_cache",
                (Ecosystem::Python, TargetKind::TestCache),
                (1024, true),
            ));
        }
        targets.push(preview_target(
            "rs-0",
            Scope::Project { root: root.clone() },
            Some(&root.join("target").to_string_lossy()),
            "rust.target",
            (Ecosystem::Rust, TargetKind::BuildArtifacts),
            (2048, true),
        ));
        let preview = CleanLivePreview::from_snapshot(&snapshot(targets));
        assert_eq!(preview.shown_count, PREVIEW_MAX_PER_GROUP);
        assert_eq!(preview.total_count, 8);
        assert_eq!(
            preview.ecosystem_counts,
            vec![(Ecosystem::Python, 7), (Ecosystem::Rust, 1)]
        );

        let mut anchor = ScanScrollAnchor::default();
        assert!(anchor.pinned_to_top());
        assert!(anchor.on_snapshot());

        anchor.observe_offset(-120.0);
        assert!(!anchor.pinned_to_top());
        assert!(!anchor.on_snapshot());
        assert_eq!(anchor.offset_y(), -120.0);

        anchor.back_to_top();
        assert!(anchor.pinned_to_top());
        assert_eq!(anchor.offset_y(), 0.0);
        assert!(anchor.on_snapshot());
    }
}
