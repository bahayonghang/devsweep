//! Read-only Clean footprints; Analyze never imports a Clean action or plan.
use crate::{
    filesystem::{PathSafety, SystemPathReparseProbe, inspect_entry_no_follow},
    process::{CancelObserver, FlagCancelObserver},
    scan::project_clean_rule_at,
};
use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Default)]
pub(crate) struct CleanCoverage {
    pub(crate) downloads: crate::scan::downloads::AnalyzeFiles,
    archives: Vec<ReviewedArchives>,
    global: Vec<(PathBuf, &'static str)>,
    checked: HashMap<PathBuf, Option<&'static str>>,
    cancel: FlagCancelObserver,
    cargo_targets: std::sync::Mutex<HashMap<PathBuf, Option<PathBuf>>>,
}

#[derive(Debug)]
struct ReviewedArchives {
    root: PathBuf,
    names: HashSet<OsString>,
    rule: &'static str,
}

fn name_key(name: &OsStr) -> OsString {
    if cfg!(windows) {
        name.to_ascii_lowercase()
    } else {
        name.to_owned()
    }
}

impl ReviewedArchives {
    fn contains(&self, path: &Path) -> bool {
        path.file_name()
            .is_some_and(|name| self.names.contains(&name_key(name)))
            && path
                .parent()
                .is_some_and(|p| crate::filesystem::paths_equal(p, &self.root))
    }
}

impl CleanCoverage {
    pub(super) fn for_walk(scope: &Path, cancel: Option<&FlagCancelObserver>) -> Self {
        let mut coverage = Self {
            cancel: cancel.cloned().unwrap_or_default(),
            ..Self::default()
        };
        if !coverage.cancel.is_cancel_requested() {
            coverage.downloads = crate::scan::downloads::AnalyzeFiles::for_scope(scope);
            coverage.observe_cargo_ancestors(scope);
        }
        coverage
    }

    pub(super) fn for_scope(scope: &Path, cancel: Option<&FlagCancelObserver>) -> Self {
        use crate::{
            execution::resolve_home_dir,
            rules::{configured_cache_path, global_cache_rules},
        };
        let mut global = Vec::new();
        let env_path = |key: &str| std::env::var_os(key).map(PathBuf::from);
        if let Some(home) = resolve_home_dir() {
            global.extend(
                global_cache_rules().map(|r| (configured_cache_path(r, &home, env_path), r.id)),
            );
            global.push((
                env_path("CARGO_HOME").unwrap_or_else(|| home.join(".cargo")),
                crate::rules::CARGO_HOME_RULE_DOC.id,
            ));
        }
        global.retain(|(p, _)| {
            p.is_absolute()
                && inspect_entry_no_follow(p, &SystemPathReparseProbe)
                    .is_ok_and(|e| e.safety == PathSafety::Safe && e.is_dir)
                && (crate::filesystem::path_is_within(p, scope)
                    || crate::filesystem::path_is_within(scope, p))
        });
        global.extend(crate::rules::windows_caches::analyze_cache_footprints(
            scope,
        ));
        Self {
            global,
            ..Self::for_walk(scope, cancel)
        }
    }

    /// Capture configured provider roots once for this projection.
    pub(crate) fn for_observation(scope: &Path, cancel: Option<&FlagCancelObserver>) -> Self {
        if cancel.is_some_and(CancelObserver::is_cancel_requested) {
            return Self::for_walk(scope, cancel);
        }
        let mut coverage = Self::for_scope(scope, cancel);
        if !cancel.is_some_and(CancelObserver::is_cancel_requested) {
            coverage.add_providers(scope, cancel);
        }
        coverage
    }

    pub(crate) fn add_providers(&mut self, scope: &Path, cancel: Option<&FlagCancelObserver>) {
        let overlaps = |path: &Path| {
            crate::filesystem::path_is_within(path, scope)
                || crate::filesystem::path_is_within(scope, path)
        };
        for footprint in crate::scan::provider_footprints(cancel) {
            if let Some((root, _)) = footprint.archive_total {
                if overlaps(&root) {
                    self.archives.push(ReviewedArchives {
                        root,
                        rule: footprint.rule_id,
                        names: footprint
                            .paths
                            .iter()
                            .filter_map(|p| p.file_name().map(name_key))
                            .collect(),
                    });
                }
            } else {
                self.global.extend(
                    footprint
                        .paths
                        .into_iter()
                        .filter(|p| overlaps(p))
                        .map(|p| (p, footprint.rule_id)),
                );
            }
        }
    }

    /// Attach provider observations after the bounded walk. No second filesystem
    /// traversal is needed: only names in the retained snapshot are searched.
    pub(crate) fn annotate_global(&self, root: &Path, snapshot: &mut super::AnalyzeSnapshotV1) {
        use crate::filesystem::normalize_absolute_path;
        let Ok(root) = normalize_absolute_path(root).map(PathBuf::from) else {
            return;
        };
        let find_node = |path: &Path| -> Option<u32> {
            let path = normalize_absolute_path(path).ok().map(PathBuf::from)?;
            let relative = path.strip_prefix(&root).ok()?;
            let mut parent = 0;
            for component in relative.components() {
                parent = snapshot
                    .nodes
                    .iter()
                    .find(|node| {
                        let name = OsStr::new(&node.name);
                        node.parent_id == Some(parent)
                            && (name == component.as_os_str()
                                || cfg!(windows)
                                    && name.eq_ignore_ascii_case(component.as_os_str()))
                    })?
                    .id;
            }
            Some(parent)
        };
        let mut footprints = HashMap::new();
        for (path, rule) in &self.global {
            if let Some(id) = find_node(path) {
                footprints.insert(id, *rule);
            } else if normalize_absolute_path(path).is_ok_and(|p| root.starts_with(p)) {
                footprints.insert(0, *rule);
            }
        }
        // Locate each reviewed package directory once. Match its direct children
        // by name, even when the dry-run contains thousands of individual files.
        let mut archive_dirs = HashMap::new();
        for archive in &self.archives {
            if let Some(id) = find_node(&archive.root) {
                archive_dirs.insert(id, archive);
            } else if archive.contains(&root) {
                footprints.insert(0, archive.rule);
            }
        }
        if footprints.is_empty() && archive_dirs.is_empty() {
            return;
        }
        for index in 0..snapshot.nodes.len() {
            let node = &snapshot.nodes[index];
            let inherited = node
                .parent_id
                .and_then(|id| snapshot.nodes[id as usize].clean_rule_id.as_deref());
            let archive = node
                .parent_id
                .and_then(|id| archive_dirs.get(&id))
                .filter(|dir| {
                    node.kind == super::AnalyzeNodeKind::File
                        && dir.names.contains(&name_key(OsStr::new(&node.name)))
                })
                .map(|dir| dir.rule);
            if node.clean_rule_id.is_none()
                && let Some(rule) = archive
                    .or_else(|| footprints.get(&node.id).copied())
                    .or(inherited)
            {
                let cost = super::model::string_owned_bytes(rule.len());
                if snapshot.accounted_owned_bytes.saturating_add(cost) > super::MAX_OWNED_BYTES {
                    break;
                }
                snapshot.nodes[index].clean_rule_id = Some(super::model::exact_string(rule));
                snapshot.accounted_owned_bytes += cost;
            }
        }
    }

    pub(crate) fn observe_cargo(&self, root: &Path) {
        if self.cancel.is_cancel_requested() {
            return;
        }
        let mut cache = self
            .cargo_targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.entry(root.to_owned()).or_insert_with(|| {
            crate::scan::analyze_cargo_target(root, &self.cancel)
                .and_then(|p| crate::filesystem::normalize_absolute_path(&p).ok())
                .map(PathBuf::from)
        });
    }

    pub(crate) fn observe_cargo_ancestors(&self, path: &Path) {
        for root in path.ancestors() {
            if self.cancel.is_cancel_requested() {
                break;
            }
            if root.join("Cargo.toml").is_file() {
                self.observe_cargo(root);
            }
        }
    }

    fn cargo_rule(&self, path: &Path, include_descendants: bool) -> Option<&'static str> {
        let cache = self
            .cargo_targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if cache.is_empty() {
            return None;
        }
        let path = PathBuf::from(crate::filesystem::normalize_absolute_path(path).ok()?);
        cache
            .values()
            .flatten()
            .any(|target| {
                path.starts_with(target) || include_descendants && target.starts_with(&path)
            })
            .then_some(crate::rules::RUST_TARGET_RULE_DOC.id)
    }

    pub(crate) fn exact_rule(&self, path: &Path) -> Option<&'static str> {
        // Leaf-name prefilter avoids normalizing each unrelated filesystem entry.
        self.global
            .iter()
            .find(|(candidate, _)| {
                candidate
                    .file_name()
                    .zip(path.file_name())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                    && crate::filesystem::paths_equal(candidate, path)
            })
            .map(|(_, rule)| *rule)
            .or_else(|| self.cargo_rule(path, false))
            .or_else(|| project_clean_rule_at(path))
    }

    fn exact(&mut self, path: &Path) -> Option<&'static str> {
        if let Some(cached) = self.checked.get(path) {
            return *cached;
        }
        let rule = self.exact_rule(path);
        self.checked.insert(path.to_owned(), rule);
        rule
    }

    fn file_rule(&self, path: &Path) -> anyhow::Result<Option<&'static str>> {
        if let Some(archive) = self.archives.iter().find(|archive| archive.contains(path)) {
            return Ok(Some(archive.rule));
        }
        self.downloads.rule_for_file(path)
    }

    pub(crate) fn root_owner(&self, path: &Path) -> Option<&'static str> {
        project_owner(path.ancestors().filter_map(|p| self.exact_rule(p)))
    }

    pub(crate) fn owner(&mut self, path: &Path) -> Option<&'static str> {
        let entry = inspect_entry_no_follow(path, &SystemPathReparseProbe).ok()?;
        if entry.safety != PathSafety::Safe {
            return None;
        }
        let owner = project_owner(path.ancestors().filter_map(|p| self.exact(p)));
        if owner.is_none() && entry.is_file {
            return self.file_rule(path).ok().flatten();
        }
        owner
    }

    /// Bound the extra live walk to the selected directory. A failed or truncated
    /// measurement cannot establish that moving the whole subtree is safe.
    pub(crate) fn overlapping(
        &mut self,
        path: &Path,
        directory: bool,
    ) -> Result<Option<&'static str>, ()> {
        self.observe_cargo_ancestors(path);
        if let Some(rule) = project_owner(path.ancestors().filter_map(|p| self.exact(p)))
            .or_else(|| self.cargo_rule(path, directory))
        {
            return Ok(Some(rule));
        }
        if !directory {
            return self.file_rule(path).map_err(|_| ());
        }
        if let Some((_, rule)) = self
            .global
            .iter()
            .find(|(p, _)| crate::filesystem::path_is_within(path, p))
        {
            return Ok(Some(*rule));
        }
        if let Some(archive) = self
            .archives
            .iter()
            .find(|a| crate::filesystem::path_is_within(path, &a.root))
        {
            return Ok(Some(archive.rule));
        }
        let mut pending = vec![path.to_owned()];
        let mut remaining = super::MAX_STORED_NODES;
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(dir).map_err(|_| ())? {
                remaining = remaining.checked_sub(1).ok_or(())?;
                let child = entry.map_err(|_| ())?.path();
                let info =
                    inspect_entry_no_follow(&child, &SystemPathReparseProbe).map_err(|_| ())?;
                if info.safety != PathSafety::Safe {
                    return Err(());
                }
                if info.is_file
                    && child
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("Cargo.toml"))
                {
                    self.observe_cargo(child.parent().ok_or(())?);
                    if let Some(rule) = self.cargo_rule(path, true) {
                        return Ok(Some(rule));
                    }
                }
                if info.is_file
                    && let Some(rule) = self.downloads.rule_for_file(&child).map_err(|_| ())?
                {
                    return Ok(Some(rule));
                }
                if info.is_dir {
                    if let Some(rule) = self.exact(&child) {
                        return Ok(Some(rule));
                    }
                    pending.push(child);
                }
            }
        }
        Ok(None)
    }
}

// The project scanner stops at these tool footprints even if their contents
// are inspect-only. A nested project marker cannot replace the outer owner.
fn project_owner(mut rules: impl Iterator<Item = &'static str>) -> Option<&'static str> {
    let nearest = rules.next()?;
    Some(
        rules
            .filter(|rule| crate::rules::project_layouts::has_tool_layout(rule))
            .last()
            .unwrap_or(nearest),
    )
}

#[cfg(test)]
mod cancel_tests {
    use super::*;

    #[test]
    fn canceled_analysis_leaves_cargo_ancestors_unqueried() {
        let temp = tempfile::tempdir().unwrap();
        let nested = temp.path().join("inner");
        fs::create_dir(&nested).unwrap();
        for manifest in [temp.path(), nested.as_path()] {
            fs::write(manifest.join("Cargo.toml"), "[workspace]\n").unwrap();
        }
        let cancel = FlagCancelObserver::new();
        cancel.request_cancel();
        let coverage = CleanCoverage::for_observation(&nested, Some(&cancel));
        assert!(coverage.cargo_targets.lock().unwrap().is_empty());
    }
}
