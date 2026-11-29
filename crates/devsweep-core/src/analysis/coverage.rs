//! Read-only Clean footprints; Analyze never imports a Clean action or plan.
use crate::{
    filesystem::{PathSafety, SystemPathReparseProbe, inspect_entry_no_follow},
    scan::project_clean_rule_at,
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Default)]
pub(crate) struct CleanCoverage {
    pub(crate) downloads: crate::scan::downloads::AnalyzeFiles,
    global: Vec<(PathBuf, &'static str)>,
    checked: HashMap<PathBuf, Option<&'static str>>,
    cargo_targets: std::sync::Mutex<HashMap<PathBuf, Option<PathBuf>>>,
}

impl CleanCoverage {
    pub(crate) fn for_scope(scope: &Path) -> Self {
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
        let this = Self {
            downloads: crate::scan::downloads::AnalyzeFiles::for_scope(scope),
            global,
            checked: HashMap::new(),
            cargo_targets: Default::default(),
        };
        this.observe_cargo_ancestors(scope);
        this
    }

    /// Capture configured provider roots once for this projection.
    pub(crate) fn for_observation(scope: &Path) -> Self {
        let mut coverage = Self::for_scope(scope);
        coverage.add_providers(scope);
        coverage
    }

    pub(crate) fn add_providers(&mut self, scope: &Path) {
        self.global.extend(
            crate::scan::provider_footprints()
                .into_iter()
                .filter(|(p, _)| {
                    crate::filesystem::path_is_within(p, scope)
                        || crate::filesystem::path_is_within(scope, p)
                }),
        );
    }

    /// Attach provider observations after the bounded walk. No second filesystem
    /// traversal is needed: only names in the retained snapshot are searched.
    pub(crate) fn annotate_global(&self, root: &Path, snapshot: &mut super::AnalyzeSnapshotV1) {
        use crate::filesystem::normalize_absolute_path;
        let Ok(root) = normalize_absolute_path(root).map(PathBuf::from) else {
            return;
        };
        let mut footprints = HashMap::new();
        for (path, rule) in &self.global {
            let Ok(path) = normalize_absolute_path(path).map(PathBuf::from) else {
                continue;
            };
            let mut parent = 0;
            if let Ok(relative) = path.strip_prefix(&root) {
                let mut found = true;
                for component in relative.components() {
                    let child = snapshot.nodes.iter().find(|node| {
                        let name = std::ffi::OsStr::new(&node.name);
                        node.parent_id == Some(parent)
                            && (name == component.as_os_str()
                                || cfg!(windows)
                                    && name.eq_ignore_ascii_case(component.as_os_str()))
                    });
                    let Some(child) = child else {
                        found = false;
                        break;
                    };
                    parent = child.id;
                }
                if !found {
                    continue;
                }
            } else if !root.starts_with(path) {
                continue;
            }
            footprints.insert(parent, *rule);
        }
        if footprints.is_empty() {
            return;
        }
        for index in 0..snapshot.nodes.len() {
            let node = &snapshot.nodes[index];
            let inherited = node
                .parent_id
                .and_then(|id| snapshot.nodes[id as usize].clean_rule_id.as_deref());
            if node.clean_rule_id.is_none()
                && let Some(rule) = footprints.get(&node.id).copied().or(inherited)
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
        let mut cache = self
            .cargo_targets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.entry(root.to_owned()).or_insert_with(|| {
            crate::scan::analyze_cargo_target(root)
                .and_then(|p| crate::filesystem::normalize_absolute_path(&p).ok())
                .map(PathBuf::from)
        });
    }

    pub(crate) fn observe_cargo_ancestors(&self, path: &Path) {
        for root in path.ancestors().filter(|p| p.join("Cargo.toml").is_file()) {
            self.observe_cargo(root);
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
            return self.downloads.rule_for_file(path).ok().flatten();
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
            return self.downloads.rule_for_file(path).map_err(|_| ());
        }
        if let Some((_, rule)) = self
            .global
            .iter()
            .find(|(p, _)| crate::filesystem::path_is_within(path, p))
        {
            return Ok(Some(*rule));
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
