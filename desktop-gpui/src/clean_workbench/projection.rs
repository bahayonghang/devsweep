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
}

impl Footprints {
    pub fn index(rows: &[CleanRow], plan: Option<&UntrustedPlan>) -> (Self, ProjectTotals) {
        // Use original paths when present, not their lossy display strings.
        let target = |i: usize| {
            plan.and_then(|plan| plan.targets.get(i))
                .filter(|target| target.id.as_str() == rows[i].id)
        };
        let paths = rows.iter().enumerate().map(|(i, row)| match target(i) {
            Some(target) => target.path.as_deref(),
            None => row.path.as_deref().map(Path::new),
        });
        let index = FootprintIndex::new(paths);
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
                    if let Some(target) = target(i) {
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
