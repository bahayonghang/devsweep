use super::*;
use crate::clean_map::DiskMap;

#[derive(Clone, Debug)]
pub(crate) struct Overview {
    pub map: DiskMap,
    pub mapped: CleanCapacity,
    pub recommended: CleanCapacity,
    pub review: CleanCapacity,
    pub blocked: CleanCapacity,
}

/// Only nested or aliased observations need a parent link. Keep the graph
/// stable across sorting and evaluate coverage in the requested subset.
#[derive(Clone, Debug, Default)]
pub(super) struct Footprints(HashMap<String, String>);

impl Footprints {
    pub fn index(rows: &[CleanRow]) -> Self {
        let mut paths: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                let raw = row.path.as_deref()?;
                #[cfg(windows)]
                let path = crate::ui::display_path_text(raw)
                    .replace('\\', "/")
                    .to_lowercase();
                #[cfg(not(windows))]
                let path = raw;
                // A trailing separator makes sibling prefixes disjoint.
                Some((format!("{}/", path.trim_end_matches('/')), row))
            })
            .collect();
        paths.sort_unstable_by(|(a, left), (b, right)| {
            a.cmp(b)
                .then_with(|| right.bytes.cmp(&left.bytes))
                .then_with(|| right.size_complete.cmp(&left.size_complete))
                .then_with(|| left.plan_index.cmp(&right.plan_index))
        });
        let mut stack: Vec<(&str, &str)> = Vec::new();
        let mut links = HashMap::new();
        for (path, row) in &paths {
            while stack
                .last()
                .is_some_and(|(prefix, _)| !path.starts_with(prefix))
            {
                stack.pop();
            }
            if let Some((_, parent)) = stack.last() {
                links.insert(row.id.clone(), (*parent).to_owned());
            }
            if row.bytes != 0 || row.size_complete {
                stack.push((path, &row.id));
            }
        }
        Self(links)
    }

    pub fn covered(&self, id: &str, includes: impl Fn(&str) -> bool) -> bool {
        let mut next = self.0.get(id);
        while let Some(parent) = next {
            if includes(parent) {
                return true;
            }
            next = self.0.get(parent);
        }
        false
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
