//! In-memory Analyze board. List and treemap share one node-id order and one
//! selection. Recycle reports that selection only; it does not delete, move,
//! or preview.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, OnceLock},
};

use devsweep_core::analysis::{
    AnalyzeEvidence, AnalyzeNodeKind, AnalyzeNodeV1, AnalyzeSnapshotV1, AnalyzeWarningClass,
};

/// Face word shown for one snapshot node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeFace {
    Empty,
    Unreadable,
    Present,
}

impl NodeFace {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Unreadable => "unreadable",
            Self::Present => "present",
        }
    }
}

#[derive(Clone, Debug, Default)]
struct CheckedSummary {
    bytes: u64,
    by_folder: HashMap<u32, usize>,
}

/// One Analyze detail board. Nodes are constructed in memory; this type does
/// not walk a filesystem.
#[derive(Clone, Debug)]
pub struct AnalyzeBoard {
    snapshot: Arc<AnalyzeSnapshotV1>,
    sparse: HashMap<u32, usize>,
    summary: OnceLock<CheckedSummary>,
    selection: Option<u32>,
    checked: BTreeSet<u32>,
    clean_ancestors: Arc<BTreeSet<u32>>,
    anchor: Option<u32>,
}

impl AnalyzeBoard {
    #[must_use]
    pub fn new(snapshot: Arc<AnalyzeSnapshotV1>) -> Self {
        let mut clean_ancestors = BTreeSet::new();
        let mut sparse = HashMap::new();
        for (index, node) in snapshot.nodes.iter().enumerate().rev() {
            // Dense walker ids need no index. Sparse ids must not trigger
            // a full snapshot scan for each visible row.
            if node.id as usize != index {
                sparse.insert(node.id, index);
            }
            if (node.clean_rule_id.is_some() || clean_ancestors.contains(&node.id))
                && let Some(parent) = node.parent_id
            {
                clean_ancestors.insert(parent);
            }
        }
        Self {
            clean_ancestors: Arc::new(clean_ancestors),
            snapshot,
            sparse,
            summary: OnceLock::new(),
            selection: None,
            checked: BTreeSet::new(),
            anchor: None,
        }
    }

    /// All retained ids, including entries with no drawable area.
    #[must_use]
    pub fn list_ids(&self) -> Vec<u32> {
        self.node_ids()
    }

    #[must_use]
    pub fn list_selection(&self) -> Option<u32> {
        self.selection
    }

    #[must_use]
    pub fn treemap_selection(&self) -> Option<u32> {
        self.selection
    }

    pub fn select_from_list(&mut self, id: u32) {
        self.select(id);
    }

    pub fn select_from_treemap(&mut self, id: u32) {
        self.select(id);
    }

    #[must_use]
    pub fn face(&self, id: u32) -> Option<NodeFace> {
        self.node(id).map(classify)
    }

    /// Checked node ids in stable snapshot id order.
    #[must_use]
    pub fn recycle_ids(&self) -> Vec<u32> {
        self.checked.iter().copied().collect()
    }

    #[must_use]
    pub fn selected_face_line(&self) -> Option<String> {
        let id = self.selection?;
        let face = self.face(id)?;
        Some(format!("{id} {}", face.as_str()))
    }

    pub fn checked_count(&self) -> usize {
        self.checked.len()
    }

    pub fn is_checked(&self, id: u32) -> bool {
        self.checked.contains(&id)
    }

    pub fn node(&self, id: u32) -> Option<&AnalyzeNodeV1> {
        let nodes = &self.snapshot.nodes;
        nodes
            .get(id as usize)
            .filter(|node| node.id == id)
            .or_else(|| self.sparse.get(&id).map(|&index| &nodes[index]))
    }

    pub fn eligible(&self, id: u32) -> bool {
        id != 0
            && !self.clean_ancestors.contains(&id)
            && self.node(id).is_some_and(|node| {
                node.clean_rule_id.is_none()
                    && node.kind != AnalyzeNodeKind::Reparse
                    && node.evidence == AnalyzeEvidence::Complete
            })
    }

    pub fn focus_node(&mut self, id: u32) {
        if self.node(id).is_some() {
            self.selection = Some(id);
        }
    }

    fn select(&mut self, id: u32) {
        if self.node(id).is_some() {
            self.selection = Some(id);
            self.anchor = Some(id);
            self.summary.take();
            self.checked.clear();
            if self.eligible(id) {
                self.checked.insert(id);
            }
        }
    }

    pub fn toggle(&mut self, id: u32) {
        if self.eligible(id) {
            self.selection = Some(id);
            self.anchor = Some(id);
            self.summary.take();
            if !self.checked.remove(&id) {
                self.checked.insert(id);
            }
        }
    }

    /// The range uses the currently displayed order, including size-ranked files.
    pub fn range(&mut self, id: u32, order: &[u32]) -> bool {
        let start = self
            .anchor
            .and_then(|anchor| order.iter().position(|item| *item == anchor));
        let end = order.iter().position(|item| *item == id);
        let Some(end) = end else { return false };
        let start = start.unwrap_or_else(|| {
            self.anchor = Some(id);
            end
        });
        self.selection = Some(id);
        let next = order[start.min(end)..=start.max(end)]
            .iter()
            .copied()
            .filter(|candidate| self.eligible(*candidate))
            .collect::<BTreeSet<_>>();
        if self.checked == next {
            return false;
        }
        self.summary.take();
        self.checked = next;
        true
    }

    /// Count overlapping directories once when displaying selected logical bytes.
    pub fn selected_bytes(&self) -> u64 {
        self.checked_summary().bytes
    }

    pub fn checked_in_folder(&self, parent: u32) -> usize {
        self.checked_summary()
            .by_folder
            .get(&parent)
            .copied()
            .unwrap_or(0)
    }

    fn checked_summary(&self) -> &CheckedSummary {
        self.summary.get_or_init(|| {
            let mut summary = CheckedSummary::default();
            'selection: for node in self.checked.iter().filter_map(|id| self.node(*id)) {
                if let Some(parent) = node.parent_id {
                    *summary.by_folder.entry(parent).or_default() += 1;
                }
                let mut parent = node.parent_id;
                while let Some(id) = parent {
                    if self.checked.contains(&id) {
                        continue 'selection;
                    }
                    parent = self.node(id).and_then(|ancestor| ancestor.parent_id);
                }
                summary.bytes = summary.bytes.saturating_add(node.bytes);
            }
            summary
        })
    }

    fn node_ids(&self) -> Vec<u32> {
        self.snapshot.nodes.iter().map(|node| node.id).collect()
    }
}

/// Classify one node. Unreadable wins over a zero-byte empty lookalike.
#[must_use]
pub fn classify(node: &AnalyzeNodeV1) -> NodeFace {
    if is_unreadable(node) {
        NodeFace::Unreadable
    } else if node.kind == AnalyzeNodeKind::Directory
        && node.evidence == AnalyzeEvidence::Complete
        && node.immediate_count == 0
        && node.bytes == 0
    {
        NodeFace::Empty
    } else {
        NodeFace::Present
    }
}

fn is_unreadable(node: &AnalyzeNodeV1) -> bool {
    node.evidence == AnalyzeEvidence::Unknown
        || node.warnings.contains(&AnalyzeWarningClass::AccessDenied)
}

/// Bind a CLI trash-preview digest to recycle and plan node ids.
///
/// Returns the digest when both id lists match and `digest` is `sha256:` plus
/// 64 lowercase hex characters. A different id list is `Err`. This does not
/// preview, execute, delete, or move.
pub fn bind_recycle_digest(
    recycle_ids: &[u32],
    plan_ids: &[u32],
    digest: &str,
) -> Result<String, ()> {
    if recycle_ids != plan_ids || !sha256_wire_digest(digest) {
        return Err(());
    }
    Ok(digest.to_string())
}

/// One treemap rectangle. The id is the snapshot node id, not a display index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreemapRect {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub const TREEMAP_WIDTH: f32 = 600.0;
pub const TREEMAP_HEIGHT: f32 = 300.0;
pub const MAP_LIMIT: usize = 60;

/// One immutable folder or largest-file ranking. Geometry and counts belong
/// to the full ordered result, not the current page, theme or focus.
#[derive(Clone, Debug)]
pub struct Projection {
    pub ids: Vec<u32>,
    pub cells: Vec<TreemapRect>,
    pub unknown: usize,
    pub zero: usize,
    pub drawn_bytes: u64,
    pub lower_bound: bool,
}

impl Projection {
    pub fn folder(board: &AnalyzeBoard, parent: u32) -> Self {
        let mut children: Vec<_> = board
            .snapshot
            .nodes
            .iter()
            .filter(|node| node.parent_id == Some(parent))
            .collect();
        children.sort_unstable_by(|a, b| {
            b.bytes
                .cmp(&a.bytes)
                .then_with(|| a.name.cmp(&b.name))
                .then(a.id.cmp(&b.id))
        });
        Self::new(children.into_iter())
    }

    pub fn new<'a>(nodes: impl Iterator<Item = &'a AnalyzeNodeV1>) -> Self {
        use crate::clean_map::{MapBounds, squarify_items};
        let mut ids = Vec::with_capacity(nodes.size_hint().0);
        let mut mapped = Vec::new();
        let mut items = Vec::new();
        let mut unknown = 0;
        let mut zero = 0;
        let mut drawn_bytes = 0u64;
        let mut lower_bound = false;
        for node in nodes {
            ids.push(node.id);
            if node.evidence == AnalyzeEvidence::Unknown {
                unknown += 1;
            } else if node.bytes == 0 {
                zero += 1;
            } else if items.len() < MAP_LIMIT {
                lower_bound |= node.evidence == AnalyzeEvidence::Incomplete;
                drawn_bytes = drawn_bytes.saturating_add(node.bytes);
                mapped.push(node.id);
                items.push((node.bytes, node.id.to_string()));
            }
        }
        let cells = squarify_items(
            &items,
            MapBounds {
                width: TREEMAP_WIDTH,
                height: TREEMAP_HEIGHT,
            },
        )
        .into_iter()
        .map(|rect| TreemapRect {
            id: mapped[rect.index],
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        })
        .collect();
        Self {
            ids,
            cells,
            unknown,
            zero,
            drawn_bytes,
            lower_bound,
        }
    }
}

fn sha256_wire_digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        path::{Path, PathBuf},
        process::{Output, Stdio},
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::*;
    use crate::shell::{Mode, Session};
    use crate::view::panel_lines;
    use devsweep_core::analysis::{
        AnalyzeEvidence, AnalyzeNodeKind, AnalyzeSnapshotV1, AnalyzeTrashPlanV1,
        AnalyzeWarningClass,
    };

    fn node(
        id: u32,
        kind: AnalyzeNodeKind,
        bytes: u64,
        immediate_count: u32,
        evidence: AnalyzeEvidence,
        warnings: Vec<AnalyzeWarningClass>,
    ) -> AnalyzeNodeV1 {
        AnalyzeNodeV1 {
            clean_rule_id: None,
            id,
            parent_id: None,
            kind,
            name: format!("node-{id}"),
            bytes,
            immediate_count,
            recursive_count: 0,
            evidence,
            warnings,
            mtime_ms: None,
            last_accessed_ms: None,
        }
    }

    #[test]
    fn map_covers_only_the_first_sixty_positive_observations() {
        let mut entries = (0..205)
            .map(|id| {
                node(
                    id,
                    AnalyzeNodeKind::File,
                    10,
                    0,
                    AnalyzeEvidence::Complete,
                    vec![],
                )
            })
            .collect::<Vec<_>>();
        entries[0].evidence = AnalyzeEvidence::Unknown;
        entries[1].bytes = 0;
        entries[2].evidence = AnalyzeEvidence::Incomplete;
        let view = Projection::new(entries.iter());
        assert_eq!(view.ids.len(), 205);
        assert_eq!((view.unknown, view.zero), (1, 1));
        assert_eq!(view.drawn_bytes, 600);
        assert!(view.lower_bound);
        let drawn: BTreeSet<_> = view.cells.iter().map(|cell| cell.id).collect();
        assert_eq!(drawn, (2..62).collect());
        for cell in view.cells {
            assert!(cell.width > 0. && cell.height > 0.);
            assert!(cell.x + cell.width <= TREEMAP_WIDTH + 0.01);
            assert!(cell.y + cell.height <= TREEMAP_HEIGHT + 0.01);
        }
        let empty = Projection::new(entries[..2].iter());
        assert_eq!(empty.ids, [0, 1]);
        assert!(empty.cells.is_empty());
    }

    #[test]
    fn analyze_list_and_treemap_share_ids() {
        let empty_id = 11;
        let unreadable_id = 22;
        let file_id = 33;
        let empty = node(
            empty_id,
            AnalyzeNodeKind::Directory,
            0,
            0,
            AnalyzeEvidence::Complete,
            Vec::new(),
        );
        let unreadable = node(
            unreadable_id,
            AnalyzeNodeKind::Directory,
            0,
            0,
            AnalyzeEvidence::Complete,
            vec![AnalyzeWarningClass::AccessDenied],
        );
        let present = node(
            file_id,
            AnalyzeNodeKind::File,
            64,
            0,
            AnalyzeEvidence::Complete,
            Vec::new(),
        );

        let mut board = AnalyzeBoard::new(Arc::new(AnalyzeSnapshotV1 {
            version: 1,
            root: devsweep_core::analysis::AnalyzeRootIdentity {
                input: "root".into(),
                normalized: "root".into(),
                volume: "test".into(),
            },
            nodes: vec![empty, unreadable, present],
            warnings: vec![],
            completeness: devsweep_core::analysis::AnalyzeCompleteness::Complete,
            accounted_owned_bytes: 0,
        }));
        assert_eq!(board.list_ids(), vec![empty_id, unreadable_id, file_id]);

        board.select_from_list(empty_id);
        assert_eq!(board.treemap_selection(), Some(empty_id));
        board.select_from_treemap(file_id);
        assert_eq!(board.list_selection(), Some(file_id));
        assert_eq!(board.treemap_selection(), Some(file_id));
        assert_eq!(board.face(empty_id), Some(NodeFace::Empty));
        assert_eq!(board.face(unreadable_id), Some(NodeFace::Unreadable));
        assert_eq!(board.face(file_id), Some(NodeFace::Present));
        assert_eq!(board.recycle_ids(), vec![file_id]);

        let mut session = Session::unbacked();
        session.show_mode(Mode::Analyze);
        let baseline = panel_lines(&session, None);
        session.set_analyze_board(Some(board.clone()));
        assert_eq!(
            session.analyze_board().map(AnalyzeBoard::recycle_ids),
            Some(vec![file_id])
        );
        let lines = panel_lines(&session, None);
        let face = board.selected_face_line().expect("selected face");
        assert_eq!(face, format!("{file_id} present"));
        assert_eq!(lines.len(), baseline.len() + 1);
        assert_eq!(lines.last(), Some(&face));
        let face_lines: Vec<&String> = lines
            .iter()
            .filter(|line| {
                line.ends_with(" empty")
                    || line.ends_with(" unreadable")
                    || line.ends_with(" present")
            })
            .collect();
        assert_eq!(face_lines, vec![&face]);
        for id in [empty_id, unreadable_id, file_id] {
            assert!(
                !lines.iter().any(|line| line == &id.to_string()),
                "panel must not list raw id {id}: {lines:?}"
            );
        }
        assert!(
            !lines.iter().any(|line| line.ends_with(" empty")),
            "unselected empty node must not appear: {lines:?}"
        );
        assert!(
            !lines.iter().any(|line| line.ends_with(" unreadable")),
            "unselected unreadable node must not appear: {lines:?}"
        );

        let source = crate::source_lf(include_str!("analyze.rs"));
        assert!(!source.contains(&["execute_analyze_trash", "_plan"].concat()));
        assert!(!source.contains(&["preview_analyze_trash", "_plan"].concat()));
    }

    #[test]
    #[cfg_attr(
        not(windows),
        ignore = "Windows-only behavior (Recycle Bin, Win32 paths, cmd.exe or file locking)"
    )]
    fn analyze_recycle_ids_match_cli_trash_plan() {
        let root = isolated_c13_root();
        let source_file = root.join("keep.bin");
        fs::write(&source_file, b"c13-recycle-id-fixture").expect("plant keep.bin");
        let snapshot_path = root.join("snapshot.json");
        let plan_path = root.join("plan.json");
        let bin = ensure_devsweep_cli();
        let root_arg = root.to_str().expect("utf-8 isolated root");
        let snapshot_arg = snapshot_path.to_str().expect("utf-8 snapshot");
        let plan_arg = plan_path.to_str().expect("utf-8 plan");

        let scan_args = [
            "analyze",
            "scan",
            "--root",
            root_arg,
            "--format",
            "json",
            "--output",
            snapshot_arg,
        ];
        let scan = run_devsweep(&bin, &scan_args, &root);
        assert_eq!(scan.status.code(), Some(0), "{}", stderr(&scan));

        let snapshot = load_scan_snapshot(&snapshot_path);
        let file_node = snapshot
            .nodes
            .iter()
            .find(|node| {
                node.name == "keep.bin"
                    && node.kind == AnalyzeNodeKind::File
                    && node.evidence == AnalyzeEvidence::Complete
            })
            .expect("complete keep.bin file node");
        let file_id = file_node.id;

        let mut board = AnalyzeBoard::new(Arc::new(snapshot));
        board.select_from_list(file_id);
        assert_eq!(board.recycle_ids(), vec![file_id]);

        let selected = file_id.to_string();
        let plan_args = [
            "analyze",
            "trash-plan",
            "--snapshot",
            snapshot_arg,
            "--select",
            &selected,
            "--output",
            plan_arg,
        ];
        let planned = run_devsweep(&bin, &plan_args, &root);
        assert_eq!(planned.status.code(), Some(0), "{}", stderr(&planned));
        let plan: AnalyzeTrashPlanV1 =
            serde_json::from_slice(&fs::read(&plan_path).expect("read AnalyzeTrashPlanV1 file"))
                .expect("plan JSON is AnalyzeTrashPlanV1, not an envelope");
        assert_eq!(plan.selected_node_ids, board.recycle_ids());
        assert!(
            source_file.is_file(),
            "trash-plan must leave the source file in place"
        );

        cleanup(&root);
    }

    #[test]
    #[cfg_attr(
        not(windows),
        ignore = "Windows-only behavior (Recycle Bin, Win32 paths, cmd.exe or file locking)"
    )]
    fn analyze_trash_preview_digest_binds_recycle_ids() {
        let bucket = isolated_c13_root();
        let profile = bucket.join("home").join("user");
        let appdata = profile.join("AppData").join("Roaming");
        let work = bucket.join("work");
        fs::create_dir_all(&appdata).expect("fake APPDATA");
        fs::create_dir_all(profile.join("AppData").join("Local")).expect("fake LOCALAPPDATA");
        fs::create_dir_all(&work).expect("scan root");
        let source_file = work.join("keep.bin");
        let planted = b"c13-recycle-digest-fixture";
        fs::write(&source_file, planted).expect("plant keep.bin");
        let snapshot_path = bucket.join("snapshot.json");
        let plan_path = bucket.join("plan.json");
        let bin = ensure_devsweep_cli();
        let work_arg = work.to_str().expect("utf-8 scan root");
        let snapshot_arg = snapshot_path.to_str().expect("utf-8 snapshot");
        let plan_arg = plan_path.to_str().expect("utf-8 plan");

        let scan_args = [
            "analyze",
            "scan",
            "--root",
            work_arg,
            "--format",
            "json",
            "--output",
            snapshot_arg,
        ];
        let scan = run_devsweep(&bin, &scan_args, &profile);
        assert_eq!(scan.status.code(), Some(0), "{}", stderr(&scan));

        let snapshot = load_scan_snapshot(&snapshot_path);
        let file_node = snapshot
            .nodes
            .iter()
            .find(|node| {
                node.name == "keep.bin"
                    && node.kind == AnalyzeNodeKind::File
                    && node.evidence == AnalyzeEvidence::Complete
            })
            .expect("complete keep.bin file node");
        let file_id = file_node.id;

        let mut board = AnalyzeBoard::new(Arc::new(snapshot));
        board.select_from_list(file_id);
        assert_eq!(board.recycle_ids(), vec![file_id]);

        let selected = file_id.to_string();
        let plan_args = [
            "analyze",
            "trash-plan",
            "--snapshot",
            snapshot_arg,
            "--select",
            &selected,
            "--output",
            plan_arg,
        ];
        let planned = run_devsweep(&bin, &plan_args, &profile);
        assert_eq!(planned.status.code(), Some(0), "{}", stderr(&planned));
        let plan: AnalyzeTrashPlanV1 =
            serde_json::from_slice(&fs::read(&plan_path).expect("read AnalyzeTrashPlanV1 file"))
                .expect("plan JSON is AnalyzeTrashPlanV1, not an envelope");
        assert_eq!(plan.selected_node_ids, board.recycle_ids());

        let preview_args = [
            "analyze",
            "trash-preview",
            "--plan",
            plan_arg,
            "--format",
            "json",
        ];
        let first = run_devsweep_trash_preview(&bin, &preview_args, &profile, &appdata);
        assert_eq!(first.status.code(), Some(0), "{}", stderr(&first));
        let first_document = json_envelope(&first);
        if let Some(code) = keep_bin_refusal(&first_document, file_id) {
            panic!("trash-preview refused keep.bin node {file_id}: {code}");
        }
        assert!(
            first_document["data"]["items"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|item| item["node_id"] == file_id),
            "trash-preview items must include keep.bin: {first_document}"
        );
        let first_digest = first_document["data"]["digest"]
            .as_str()
            .expect("first data.digest")
            .to_string();

        let second = run_devsweep_trash_preview(&bin, &preview_args, &profile, &appdata);
        assert_eq!(second.status.code(), Some(0), "{}", stderr(&second));
        let second_document = json_envelope(&second);
        if let Some(code) = keep_bin_refusal(&second_document, file_id) {
            panic!("trash-preview refused keep.bin node {file_id}: {code}");
        }
        let second_digest = second_document["data"]["digest"]
            .as_str()
            .expect("second data.digest")
            .to_string();
        assert_eq!(first_digest, second_digest);
        assert!(
            first_digest.starts_with("sha256:"),
            "digest must start with sha256: {first_digest}"
        );
        assert!(
            second_digest.starts_with("sha256:"),
            "digest must start with sha256: {second_digest}"
        );
        assert_eq!(
            fs::read(&source_file).expect("keep.bin after previews"),
            planted
        );
        assert_eq!(
            bind_recycle_digest(&board.recycle_ids(), &plan.selected_node_ids, &first_digest),
            Ok(first_digest.clone())
        );
        assert_eq!(
            bind_recycle_digest(&[file_id + 1], &plan.selected_node_ids, &first_digest),
            Err(())
        );

        cleanup(&bucket);
    }

    fn isolated_c13_root() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = env::temp_dir().join(format!(
            "devsweep-gpui-c13-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        assert!(
            root.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.starts_with("devsweep-gpui-c13-")),
            "refusing a fixture outside the temp prefix"
        );
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn cleanup(root: &Path) {
        assert!(
            root.file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value.starts_with("devsweep-gpui-c13-"))
        );
        let _ = fs::remove_dir_all(root);
    }

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("desktop-gpui lives in the repository")
            .to_path_buf()
    }

    fn ensure_devsweep_cli() -> PathBuf {
        let repo = repo_root();
        let output = crate::process_spawn::command_without_window("cargo")
            .args([
                "build",
                "--locked",
                "-p",
                "devsweep-cli",
                "--bin",
                "devsweep",
                "--target-dir",
                "dist/ci-target",
            ])
            .current_dir(&repo)
            .output()
            .expect("cargo build starts");
        assert!(
            output.status.success(),
            "cargo build --locked -p devsweep-cli failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let bin = repo.join(format!(
            "dist/ci-target/debug/devsweep{}",
            std::env::consts::EXE_SUFFIX
        ));
        assert!(bin.is_file(), "missing built CLI {}", bin.display());
        bin
    }

    fn run_devsweep(bin: &Path, args: &[&str], config_dir: &Path) -> Output {
        assert_no_trash_mutation_argv(args);
        crate::process_spawn::command_without_window(bin)
            .args(args)
            .env("LOCALAPPDATA", config_dir)
            .env("APPDATA", config_dir)
            .env("USERPROFILE", config_dir)
            .env("HOME", config_dir)
            .env("XDG_CONFIG_HOME", config_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("devsweep process runs")
    }

    fn assert_no_trash_mutation_argv(args: &[&str]) {
        assert!(
            !args
                .iter()
                .any(|arg| arg.contains("trash-preview") || arg.contains("trash-execute")),
            "argv must not contain trash-preview or trash-execute: {args:?}"
        );
    }

    fn run_devsweep_trash_preview(
        bin: &Path,
        args: &[&str],
        profile: &Path,
        appdata: &Path,
    ) -> Output {
        assert!(
            args.contains(&"trash-preview"),
            "argv may contain trash-preview: {args:?}"
        );
        assert!(
            !args.iter().any(|arg| arg.contains("trash-execute")),
            "argv must not contain trash-execute: {args:?}"
        );
        crate::process_spawn::command_without_window(bin)
            .args(args)
            .env("USERPROFILE", profile)
            .env("APPDATA", appdata)
            .env("LOCALAPPDATA", profile.join("AppData").join("Local"))
            .env("HOME", profile)
            .env("XDG_CONFIG_HOME", appdata)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .expect("devsweep process runs")
    }

    fn json_envelope(output: &Output) -> serde_json::Value {
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "json envelope {error}: stdout {} stderr {}",
                String::from_utf8_lossy(&output.stdout),
                stderr(output)
            )
        })
    }

    fn keep_bin_refusal(document: &serde_json::Value, file_id: u32) -> Option<String> {
        document["data"]["refused"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| item["node_id"] == file_id)
            .map(|item| {
                item["reason_code"]
                    .as_str()
                    .unwrap_or("unknown")
                    .to_string()
            })
    }

    fn load_scan_snapshot(path: &Path) -> AnalyzeSnapshotV1 {
        let bytes = fs::read(path).expect("read snapshot");
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("snapshot JSON");
        let data = if value.get("schema_version") == Some(&serde_json::json!(1))
            && value.get("command") == Some(&serde_json::json!("analyze.scan"))
        {
            value
                .get("data")
                .cloned()
                .expect("analyze.scan envelope data")
        } else {
            value
        };
        serde_json::from_value(data).expect("AnalyzeSnapshotV1")
    }

    fn stderr(output: &Output) -> String {
        String::from_utf8_lossy(&output.stderr).into_owned()
    }
}
