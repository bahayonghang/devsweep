//! Compare two explicitly supplied snapshots without consulting the current filesystem.

use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

use serde::Serialize;

use super::{
    ANALYZE_LIST_MAX_LIMIT, AnalyzeCompleteness, AnalyzeEvidence, AnalyzeNodeV1, AnalyzeSnapshotV1,
    saved::validate_saved_snapshot,
};
use crate::filesystem::normalize_absolute_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalyzeDifference {
    Changed,
    Added,
    Removed,
    Incomparable,
}

#[derive(Clone, Debug, Serialize)]
pub struct AnalyzeDifferenceRow {
    pub path: String,
    pub change: AnalyzeDifference,
    pub before_bytes: Option<u64>,
    pub after_bytes: Option<u64>,
    pub before_evidence: Option<AnalyzeEvidence>,
    pub after_evidence: Option<AnalyzeEvidence>,
    #[serde(serialize_with = "serialize_delta")]
    pub delta_bytes: Option<i128>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct SnapshotCoverage {
    pub completeness: AnalyzeCompleteness,
    pub root_evidence: AnalyzeEvidence,
    pub warnings: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct AnalyzeComparisonV1 {
    pub version: u32,
    pub root: String,
    pub volume: String,
    pub before: SnapshotCoverage,
    pub after: SnapshotCoverage,
    pub rows: Vec<AnalyzeDifferenceRow>,
    pub truncated: bool,
}

fn serialize_delta<S: serde::Serializer>(
    value: &Option<i128>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(n) => serializer.collect_str(n),
        None => serializer.serialize_none(),
    }
}

#[derive(Debug, Clone, Copy)]
pub enum AnalyzeCompareError {
    InvalidSnapshot,
    DifferentRoots,
    UnknownVolume,
    DifferentVolumes,
    InvalidLimit,
}

impl AnalyzeCompareError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidSnapshot => "invalid_snapshot",
            Self::DifferentRoots => "analyze_different_roots",
            Self::UnknownVolume => "analyze_unknown_volume",
            Self::DifferentVolumes => "analyze_different_volumes",
            Self::InvalidLimit => "invalid_limit",
        }
    }
}

type Children<'a> = HashMap<u32, BTreeMap<String, &'a AnalyzeNodeV1>>;

fn children(snapshot: &AnalyzeSnapshotV1) -> Result<Children<'_>, AnalyzeCompareError> {
    validate_saved_snapshot(snapshot).map_err(|_| AnalyzeCompareError::InvalidSnapshot)?;
    let mut result = Children::new();
    for node in &snapshot.nodes {
        if let Some(parent) = node.parent_id {
            let name = if cfg!(windows) {
                node.name.to_ascii_lowercase()
            } else {
                node.name.clone()
            };
            if result
                .entry(parent)
                .or_default()
                .insert(name, node)
                .is_some()
            {
                return Err(AnalyzeCompareError::InvalidSnapshot);
            }
        }
    }
    Ok(result)
}

#[derive(Default, Clone, Copy)]
struct Pair<'a> {
    before: Option<&'a AnalyzeNodeV1>,
    after: Option<&'a AnalyzeNodeV1>,
}

impl Pair<'_> {
    fn classify(self, absence_proven: bool) -> Option<(AnalyzeDifference, Option<i128>)> {
        use AnalyzeDifference::{Added, Changed, Incomparable, Removed};
        match (self.before, self.after) {
            (Some(a), Some(b))
                if a.kind == b.kind
                    && a.evidence == AnalyzeEvidence::Complete
                    && b.evidence == AnalyzeEvidence::Complete =>
            {
                let delta = i128::from(b.bytes) - i128::from(a.bytes);
                (delta != 0).then_some((Changed, Some(delta)))
            }
            (None, Some(_)) if absence_proven => Some((Added, None)),
            (Some(_), None) if absence_proven => Some((Removed, None)),
            _ => Some((Incomparable, None)),
        }
    }
}

/// Lists differences in relative path-component order. A missing node is evidence of a
/// change only when the opposite parent proves its immediate contents were observed.
pub fn compare_snapshots(
    before: &AnalyzeSnapshotV1,
    after: &AnalyzeSnapshotV1,
    limit: u32,
) -> Result<AnalyzeComparisonV1, AnalyzeCompareError> {
    if !(1..=ANALYZE_LIST_MAX_LIMIT).contains(&limit) {
        return Err(AnalyzeCompareError::InvalidLimit);
    }
    let root = |s: &AnalyzeSnapshotV1| {
        normalize_absolute_path(Path::new(&s.root.normalized))
            .map_err(|_| AnalyzeCompareError::InvalidSnapshot)
    };
    let normalized = root(before)?;
    if normalized != root(after)? {
        return Err(AnalyzeCompareError::DifferentRoots);
    }
    if [&before.root.volume, &after.root.volume]
        .into_iter()
        .any(|v| v.trim().is_empty() || v.eq_ignore_ascii_case("unknown"))
    {
        return Err(AnalyzeCompareError::UnknownVolume);
    }
    if before.root.volume != after.root.volume {
        return Err(AnalyzeCompareError::DifferentVolumes);
    }
    let old = children(before)?;
    let new = children(after)?;
    let coverage = |s: &AnalyzeSnapshotV1| SnapshotCoverage {
        completeness: s.completeness,
        root_evidence: s.nodes[0].evidence,
        warnings: s.warnings.len(),
    };
    let mut report = AnalyzeComparisonV1 {
        version: 1,
        root: normalized,
        volume: before.root.volume.clone(),
        before: coverage(before),
        after: coverage(after),
        rows: Vec::new(),
        truncated: false,
    };
    let roots = Pair {
        before: before.root_node(),
        after: after.root_node(),
    };
    let mut pending = vec![(0usize, roots, true, true)];
    let mut path = String::new();
    while let Some((parent_len, pair, absence_proven, is_root)) = pending.pop() {
        path.truncate(parent_len);
        if !is_root {
            if !path.is_empty() {
                path.push('/');
            }
            let node = pair.after.or(pair.before).expect("indexed child");
            path.push_str(&node.name);
            if let Some((change, delta_bytes)) = pair.classify(absence_proven) {
                if report.rows.len() == limit as usize {
                    report.truncated = true;
                    break;
                }
                report.rows.push(AnalyzeDifferenceRow {
                    path: path.clone(),
                    change,
                    delta_bytes,
                    before_bytes: pair.before.map(|n| n.bytes),
                    after_bytes: pair.after.map(|n| n.bytes),
                    before_evidence: pair.before.map(|n| n.evidence),
                    after_evidence: pair.after.map(|n| n.evidence),
                });
            }
        }
        let mut siblings = BTreeMap::<&str, Pair>::new();
        if let Some(nodes) = pair.before.and_then(|p| old.get(&p.id)) {
            for (key, n) in nodes {
                siblings.entry(key).or_default().before = Some(n);
            }
        }
        if let Some(nodes) = pair.after.and_then(|p| new.get(&p.id)) {
            for (key, n) in nodes {
                siblings.entry(key).or_default().after = Some(n);
            }
        }
        for child in siblings.into_values().rev() {
            let opposite_parent = if child.before.is_none() {
                pair.before
            } else {
                pair.after
            };
            let complete =
                opposite_parent.map_or(absence_proven, |p| p.evidence == AnalyzeEvidence::Complete);
            pending.push((path.len(), child, complete, false));
        }
    }
    Ok(report)
}
