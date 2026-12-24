use super::*;
use crate::clean_map::DiskMap;
use devsweep_core::project_footprints::{FootprintAttribution, FootprintIndex, ProjectObservation};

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
