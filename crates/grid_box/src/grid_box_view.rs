//! Interactive Obsidian-style File Web and Grid-Box spatial canvas view.
//!
//! Can be hosted either:
//! - Inside the left sidebar (`GridBoxPresentation::Sidebar`) as a live toggleable
//!   Obsidian Web right beside the classic file tree (`Files | Web`);
//! - Inside a full center editor tab (`GridBoxPresentation::FullTab`) with minimap,
//!   Web/Grid switching, Git co-change overlay, and `@skeleton:`/`@subgraph:` copying.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, Point, Render, SharedString, Styled,
    Subscription, Task, WeakEntity, Window, div,
};
use i18n::t;
use project::{Project, ProjectPath};
use serde::{Deserialize, Serialize};
use ui::{
    Button, ButtonStyle, IconButton, IconName, IconSize, Label, LabelSize, TintColor, Tooltip,
    prelude::*,
};
use workspace::item::{Item, ItemEvent};
use workspace::{SaveIntent, Workspace};

use crate::canvas_element::{self, LabelCache, web_node_radius};
use crate::indexer::{self, SourceFile};
use crate::layout::{self, ClusterBounds, Layout, NODE_SIZE, Vec2};
use crate::persistence::{PersistedLayout, PinnedNode};
use crate::{
    ClearSelection, FitToView, OpenSelectedNode, PinSelectedNodes, ResetPins, ToggleCoChanges,
    ToggleGridBox, ToggleLayoutMode, ZoomIn, ZoomOut,
};

const REINDEX_DEBOUNCE: Duration = Duration::from_millis(650);
const LAYOUT_ANIMATION_DURATION: Duration = Duration::from_millis(240);
const FRAME_STEP: Duration = Duration::from_millis(16);
const PULSE_DURATION_SECS: f32 = 2.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(pub u64);

#[derive(Clone, Debug)]
pub struct GridNode {
    pub id: NodeId,
    pub path: ProjectPath,
    pub abs_path: PathBuf,
    pub path_display: String,
    pub label: String,
    pub cluster: String,
    pub extension: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    Import,
    DirectoryLink,
    GitCoChange { weight: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridEdge {
    pub from: NodeId,
    pub to: NodeId,
    pub kind: EdgeKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridLayoutMode {
    #[default]
    ForceDirectedGraph,
    StructuredGrid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridBoxPresentation {
    #[default]
    FullTab,
    Sidebar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WebScope {
    #[default]
    FullRepo,
    LocalNeighbors,
}

#[derive(Clone, Copy, Debug)]
pub struct Camera2D {
    pub pan: Vec2,
    pub zoom: f32,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 0.95,
        }
    }
}

impl Camera2D {
    pub fn world_to_screen(self, world: Vec2, viewport: Vec2) -> Vec2 {
        (world - self.pan) * self.zoom + viewport * 0.5
    }

    pub fn screen_to_world(self, screen: Vec2, viewport: Vec2) -> Vec2 {
        (screen - viewport * 0.5) / self.zoom + self.pan
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct MinimapInfo {
    pub bounds: Bounds<Pixels>,
    pub content_origin: Vec2,
    pub world_min: Vec2,
    pub scale: f32,
}

impl MinimapInfo {
    fn screen_to_world(self, position: Point<Pixels>) -> Vec2 {
        let local_x = f32::from(position.x) - self.content_origin.x;
        let local_y = f32::from(position.y) - self.content_origin.y;
        Vec2::new(
            self.world_min.x + local_x / self.scale.max(0.0001),
            self.world_min.y + local_y / self.scale.max(0.0001),
        )
    }
}

#[derive(Clone, Copy, Debug)]
enum DragState {
    PanCanvas {
        last_pos: Point<Pixels>,
    },
    MoveNode {
        id: NodeId,
        start_pos: Point<Pixels>,
        last_pos: Point<Pixels>,
        moved: bool,
    },
    ScrubMinimap,
}

pub struct GridBoxView {
    project: Entity<Project>,
    workspace: WeakEntity<Workspace>,
    focus_handle: FocusHandle,
    pub presentation: GridBoxPresentation,
    pub web_scope: WebScope,
    pub nodes: Vec<GridNode>,
    pub edges: Vec<GridEdge>,
    node_degrees: HashMap<NodeId, u16>,
    last_editor_path: Option<ProjectPath>,
    pub camera: Camera2D,
    camera_target: Camera2D,
    pub layout_mode: GridLayoutMode,
    pub show_co_changes: bool,
    pub positions: HashMap<NodeId, Vec2>,
    velocities: HashMap<NodeId, Vec2>,
    simulation_alpha: f32,
    pulse_started_at: Option<Instant>,
    pub clusters: Vec<ClusterBounds>,
    pub selected: HashSet<NodeId>,
    pub hovered_node: Option<NodeId>,
    pub active_editor_node: Option<NodeId>,
    pub pinned_nodes: HashSet<NodeId>,
    pub filter_query: String,
    filter_editing: bool,
    pending_fit: bool,
    last_viewport: Vec2,
    minimap_info: Option<MinimapInfo>,
    status_toast: Option<String>,
    drag: Option<DragState>,
    persisted: PersistedLayout,
    _subscriptions: Vec<Subscription>,
    _index_task: Option<Task<()>>,
    _pending_reindex: Option<Task<()>>,
    _layout_task: Option<Task<()>>,
    _layout_animation: Option<Task<()>>,
    _frame_loop: Option<Task<()>>,
    _toast_task: Option<Task<()>>,
}

impl GridBoxView {
    pub fn new(
        project: Entity<Project>,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::create(project, workspace, GridBoxPresentation::FullTab, cx)
    }

    pub fn new_sidebar(
        project: Entity<Project>,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::create(project, workspace, GridBoxPresentation::Sidebar, cx)
    }

    fn create(
        project: Entity<Project>,
        workspace: WeakEntity<Workspace>,
        presentation: GridBoxPresentation,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = vec![cx.subscribe(
            &project,
            |this: &mut Self, _project, event: &project::Event, cx| match event {
                project::Event::WorktreeUpdatedEntries(..) => this.reindex(cx),
                project::Event::BufferEdited { .. } => this.schedule_reindex(cx),
                _ => {}
            },
        )];

        if let Some(workspace_entity) = workspace.upgrade() {
            subscriptions.push(cx.subscribe(
                &workspace_entity,
                |this: &mut Self, _workspace, event: &workspace::Event, cx| {
                    if matches!(event, workspace::Event::ActiveItemChanged) {
                        this.sync_active_editor_node(cx);
                    }
                },
            ));
        }

        let initial_viewport = if presentation == GridBoxPresentation::Sidebar {
            Vec2::new(280.0, 560.0)
        } else {
            Vec2::new(1200.0, 720.0)
        };

        let initial_editor_path = workspace
            .read_with(cx, |workspace, cx| {
                let item = workspace.active_item(cx)?;
                if item.downcast::<GridBoxView>().is_some() {
                    return None;
                }
                item.project_path(cx)
            })
            .ok()
            .flatten();

        let mut this = Self {
            project,
            workspace,
            focus_handle: cx.focus_handle(),
            presentation,
            web_scope: WebScope::FullRepo,
            nodes: Vec::new(),
            edges: Vec::new(),
            node_degrees: HashMap::new(),
            last_editor_path: initial_editor_path,
            camera: Camera2D::default(),
            camera_target: Camera2D::default(),
            layout_mode: GridLayoutMode::ForceDirectedGraph,
            show_co_changes: true,
            positions: HashMap::new(),
            velocities: HashMap::new(),
            simulation_alpha: 0.0,
            pulse_started_at: None,
            clusters: Vec::new(),
            selected: HashSet::new(),
            hovered_node: None,
            active_editor_node: None,
            pinned_nodes: HashSet::new(),
            filter_query: String::new(),
            filter_editing: false,
            pending_fit: true,
            last_viewport: initial_viewport,
            minimap_info: None,
            status_toast: None,
            drag: None,
            persisted: PersistedLayout::default(),
            _subscriptions: subscriptions,
            _index_task: None,
            _pending_reindex: None,
            _layout_task: None,
            _layout_animation: None,
            _frame_loop: None,
            _toast_task: None,
        };

        let key = this.persistence_key(cx);
        this.persisted = PersistedLayout::load(cx, &key);
        this.layout_mode = if presentation == GridBoxPresentation::Sidebar {
            GridLayoutMode::ForceDirectedGraph
        } else {
            this.persisted.layout_mode
        };
        this.show_co_changes = this.persisted.show_co_changes;
        this.reindex(cx);
        this
    }

    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(active_grid_box) = workspace
            .active_pane()
            .read(cx)
            .active_item()
            .and_then(|item| item.downcast::<GridBoxView>())
        {
            workspace.active_pane().update(cx, |pane, cx| {
                pane.close_item_by_id(
                    active_grid_box.entity_id(),
                    SaveIntent::Skip,
                    window,
                    cx,
                )
                .detach_and_log_err(cx);
            });
            return;
        }

        let existing = workspace.items_of_type::<GridBoxView>(cx).next();
        if let Some(existing) = existing {
            workspace.activate_item(&existing, true, true, window, cx);
            return;
        }

        let project = workspace.project().clone();
        let workspace_handle = workspace.weak_handle();
        let view = cx.new(|cx| GridBoxView::new(project, workspace_handle, cx));
        workspace.active_pane().update(cx, |pane, cx| {
            pane.add_item(Box::new(view), true, true, None, window, cx);
        });
        cx.notify();
    }

    pub fn register(workspace: &mut Workspace, _window: &mut Window, _cx: &mut Context<Workspace>) {
        workspace.register_action(|workspace, _: &ToggleGridBox, window, cx| {
            Self::open(workspace, window, cx);
        });
    }

    pub(crate) fn set_last_viewport(&mut self, viewport: Vec2) {
        if viewport.x > 1.0 && viewport.y > 1.0 {
            self.last_viewport = viewport;
        }
    }

    pub(crate) fn set_minimap_info(&mut self, info: Option<MinimapInfo>) {
        self.minimap_info = info;
    }

    pub(crate) fn active_pulse(&self) -> f32 {
        let Some(started) = self.pulse_started_at else {
            return 0.45;
        };
        let elapsed = started.elapsed().as_secs_f32();
        if elapsed >= PULSE_DURATION_SECS {
            return 0.45;
        }
        let fade = 1.0 - (elapsed / PULSE_DURATION_SECS) * 0.55;
        let wave = 0.5 + 0.5 * (elapsed * std::f32::consts::TAU * 1.15).sin();
        (wave * fade).clamp(0.15, 1.0)
    }

    pub(crate) fn visible_scope_nodes(&self) -> Option<HashSet<NodeId>> {
        if self.web_scope != WebScope::LocalNeighbors {
            return None;
        }
        let center_id = self
            .active_editor_node
            .or_else(|| self.selected.iter().next().copied())
            .or_else(|| self.nodes.first().map(|node| node.id))?;

        let mut visible = HashSet::new();
        visible.insert(center_id);
        for edge in &self.edges {
            if !self.show_co_changes && matches!(edge.kind, EdgeKind::GitCoChange { .. }) {
                continue;
            }
            if edge.from == center_id {
                visible.insert(edge.to);
            } else if edge.to == center_id {
                visible.insert(edge.from);
            }
        }
        // Expand one extra hop if the direct neighborhood is tiny so the web still feels rich.
        if visible.len() < 8 {
            let first_hop: Vec<NodeId> = visible.iter().copied().collect();
            for edge in &self.edges {
                if !self.show_co_changes && matches!(edge.kind, EdgeKind::GitCoChange { .. }) {
                    continue;
                }
                if first_hop.contains(&edge.from) {
                    visible.insert(edge.to);
                } else if first_hop.contains(&edge.to) {
                    visible.insert(edge.from);
                }
            }
        }
        Some(visible)
    }

    pub(crate) fn apply_pending_fit(&mut self, viewport: Vec2) -> bool {
        if !self.pending_fit || self.positions.is_empty() || viewport.x <= 1.0 || viewport.y <= 1.0
        {
            return false;
        }
        self.pending_fit = false;
        self.fit_to_viewport(viewport, true);
        true
    }

    fn fit_to_viewport(&mut self, viewport: Vec2, immediate: bool) {
        let scope = self.visible_scope_nodes();
        let mut filtered_positions = HashMap::new();
        for (&id, &pos) in &self.positions {
            if scope.as_ref().is_none_or(|allowed| allowed.contains(&id)) {
                filtered_positions.insert(id, pos);
            }
        }
        let layout = Layout {
            positions: filtered_positions,
            clusters: self.clusters.clone(),
        };
        let bounds = if self.layout_mode == GridLayoutMode::ForceDirectedGraph {
            layout.bounding_box_for_web()
        } else {
            layout.bounding_box()
        };
        let Some((min, max)) = bounds else {
            self.camera_target = Camera2D::default();
            if immediate {
                self.camera = self.camera_target;
            }
            return;
        };
        let padding = if self.presentation == GridBoxPresentation::Sidebar {
            48.0
        } else {
            96.0
        };
        let content_width = (max.x - min.x).max(1.0) + padding;
        let content_height = (max.y - min.y).max(1.0) + padding;
        let zoom_x = viewport.x / content_width;
        let zoom_y = viewport.y / content_height;
        self.camera_target.zoom = zoom_x.min(zoom_y).clamp(0.24, 1.55);
        self.camera_target.pan = (min + max) * 0.5;
        if immediate {
            self.camera = self.camera_target;
        }
    }

    fn center_on_node(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if let Some(&pos) = self.positions.get(&id) {
            let target_pos = if self.layout_mode == GridLayoutMode::ForceDirectedGraph {
                pos
            } else {
                pos + NODE_SIZE * 0.5
            };
            self.camera_target.pan = target_pos;
            self.camera_target.zoom = self.camera_target.zoom.max(0.95);
            self.ensure_frame_loop(cx);
        }
    }

    fn sync_active_editor_node(&mut self, cx: &mut Context<Self>) {
        enum ActiveEditorLookup {
            KeepCurrent,
            Path(Option<ProjectPath>),
        }

        let self_id = cx.entity_id();
        let lookup = self
            .workspace
            .read_with(cx, |workspace, cx| {
                let Some(item) = workspace.active_item(cx) else {
                    return ActiveEditorLookup::Path(None);
                };
                // Guard against re-entrant Entity<GridBoxView>::read while this view is being updated
                // (e.g. when opening the Full-Web Tab triggers ActiveItemChanged or when reindex finishes).
                if item.item_id() == self_id || item.downcast::<GridBoxView>().is_some() {
                    return ActiveEditorLookup::KeepCurrent;
                }
                ActiveEditorLookup::Path(item.project_path(cx))
            })
            .unwrap_or(ActiveEditorLookup::KeepCurrent);

        let active_path = match lookup {
            ActiveEditorLookup::KeepCurrent => self.last_editor_path.clone(),
            ActiveEditorLookup::Path(path) => {
                self.last_editor_path = path.clone();
                path
            }
        };

        let matched = active_path.and_then(|path| {
            self.nodes
                .iter()
                .find(|node| node.path == path)
                .map(|node| node.id)
        });

        if matched != self.active_editor_node {
            self.active_editor_node = matched;
            if matched.is_some() {
                self.pulse_started_at = Some(Instant::now());
                if self.web_scope == WebScope::LocalNeighbors {
                    self.fit_to_viewport(self.last_viewport, false);
                }
                self.ensure_frame_loop(cx);
            }
            cx.notify();
        }
    }

    fn rebuild_degree_cache(&mut self) {
        self.node_degrees.clear();
        for edge in &self.edges {
            if !self.show_co_changes && matches!(edge.kind, EdgeKind::GitCoChange { .. }) {
                continue;
            }
            let weight = if matches!(edge.kind, EdgeKind::Import) {
                2u16
            } else {
                1u16
            };
            let from_deg = self.node_degrees.entry(edge.from).or_default();
            *from_deg = from_deg.saturating_add(weight);
            let to_deg = self.node_degrees.entry(edge.to).or_default();
            *to_deg = to_deg.saturating_add(weight);
        }
    }

    fn reheat_simulation(&mut self, alpha: f32, cx: &mut Context<Self>) {
        if self.layout_mode == GridLayoutMode::ForceDirectedGraph {
            self.simulation_alpha = self.simulation_alpha.max(alpha);
            self.ensure_frame_loop(cx);
        }
    }

    fn ensure_frame_loop(&mut self, cx: &mut Context<Self>) {
        if self._frame_loop.is_some() {
            return;
        }
        self._frame_loop = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(FRAME_STEP).await;
            let keep_going = this
                .update(cx, |view, cx| view.tick_animation_frame(cx))
                .unwrap_or(false);
            if !keep_going {
                this.update(cx, |view, _| {
                    view._frame_loop = None;
                })
                .ok();
                break;
            }
        }));
    }

    fn tick_animation_frame(&mut self, cx: &mut Context<Self>) -> bool {
        let mut active = false;

        // 1. Live Obsidian spring-damper physics step.
        if self.layout_mode == GridLayoutMode::ForceDirectedGraph && !self.nodes.is_empty() {
            let dragged = match self.drag {
                Some(DragState::MoveNode { id, .. }) => Some(id),
                _ => None,
            };
            if dragged.is_some() {
                self.simulation_alpha = self.simulation_alpha.max(0.42);
            }
            if self.simulation_alpha > 0.008 {
                layout::step_obsidian_physics(
                    &mut self.positions,
                    &mut self.velocities,
                    &self.nodes,
                    &self.edges,
                    &self.pinned_nodes,
                    dragged,
                    self.simulation_alpha,
                );
                if dragged.is_none() {
                    self.simulation_alpha *= 0.94;
                }
                active = true;
            } else {
                self.simulation_alpha = 0.0;
            }
        }

        // 2. Smooth spring-damped camera pan & zoom interpolation.
        let pan_delta = self.camera_target.pan - self.camera.pan;
        let zoom_delta = self.camera_target.zoom - self.camera.zoom;
        if pan_delta.length() > 0.35 || zoom_delta.abs() > 0.0015 {
            self.camera.pan = self.camera.pan.lerp(self.camera_target.pan, 0.28);
            self.camera.zoom += zoom_delta * 0.28;
            active = true;
        } else {
            self.camera = self.camera_target;
        }

        // 3. Soft pulse halo on active editor file change (auto-stops after 2.4s).
        if let Some(started) = self.pulse_started_at {
            if started.elapsed().as_secs_f32() < PULSE_DURATION_SECS {
                active = true;
            } else {
                self.pulse_started_at = None;
            }
        }

        if active {
            cx.notify();
        }
        active
    }

    fn persistence_key(&self, cx: &App) -> String {
        let roots: Vec<String> = self
            .project
            .read(cx)
            .worktrees(cx)
            .map(|worktree| worktree.read(cx).abs_path().to_string_lossy().into_owned())
            .collect();
        if roots.is_empty() {
            "empty".to_string()
        } else {
            roots.join("|")
        }
    }

    fn save_persistence(&mut self, cx: &App) {
        if self.presentation == GridBoxPresentation::FullTab {
            self.persisted.layout_mode = self.layout_mode;
        }
        self.persisted.show_co_changes = self.show_co_changes;
        let key = self.persistence_key(cx);
        self.persisted.save(cx, key);
    }

    fn collect_source_files(&self, cx: &App) -> (Vec<SourceFile>, Vec<PathBuf>) {
        let mut files = Vec::new();
        let mut roots = Vec::new();
        let mut next_id = 0;

        for worktree in self.project.read(cx).worktrees(cx) {
            let worktree = worktree.read(cx);
            let worktree_id = worktree.id();
            let root = worktree.abs_path().to_path_buf();
            roots.push(root.clone());

            for entry in worktree.files(false, 0) {
                if files.len() >= indexer::MAX_FILES_TO_INDEX {
                    break;
                }
                let relative = entry.path.as_std_path();
                if !indexer::is_indexable_source(relative) {
                    continue;
                }
                files.push(SourceFile {
                    id: NodeId(next_id),
                    project_path: ProjectPath {
                        worktree_id,
                        path: entry.path.clone(),
                    },
                    abs_path: root.join(relative),
                });
                next_id += 1;
            }
        }
        (files, roots)
    }

    fn schedule_reindex(&mut self, cx: &mut Context<Self>) {
        self._pending_reindex = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REINDEX_DEBOUNCE).await;
            this.update(cx, |view, cx| view.reindex(cx)).ok();
        }));
    }

    pub fn reindex(&mut self, cx: &mut Context<Self>) {
        self._pending_reindex = None;
        let (files, roots) = self.collect_source_files(cx);
        let mode = self.layout_mode;
        let is_first_load = self.nodes.is_empty();

        let indexing = cx.background_spawn(async move {
            let (nodes, mut edges) = indexer::index(files);
            let co_changes = indexer::collect_git_co_changes(&roots, &nodes);
            edges.extend(co_changes);
            let layout = layout_for(mode, &nodes, &edges);
            (nodes, edges, layout)
        });

        self._index_task = Some(cx.spawn(async move |this, cx| {
            let (nodes, edges, mut layout) = indexing.await;
            this.update(cx, |view, cx| {
                view.nodes = nodes;
                view.edges = edges;
                view.rebuild_degree_cache();
                view.velocities.clear();
                view.apply_persisted(&mut layout);
                view.sync_active_editor_node(cx);
                if is_first_load {
                    view.positions = layout.positions;
                    view.clusters = layout.clusters;
                    view.pending_fit = true;
                    view.reheat_simulation(0.35, cx);
                    cx.notify();
                } else {
                    view.animate_to(layout, cx);
                }
            })
            .ok();
        }));
    }

    fn apply_persisted(&mut self, layout: &mut Layout) {
        self.pinned_nodes.clear();
        for node in &self.nodes {
            if let Some(pos) = self.persisted.position(&node.path_display) {
                layout.positions.insert(node.id, pos);
                self.pinned_nodes.insert(node.id);
            }
        }
    }

    fn recompute_layout(&mut self, cx: &mut Context<Self>) {
        let nodes = self.nodes.clone();
        let edges = self.edges.clone();
        let mode = self.layout_mode;
        let layout_task = cx.background_spawn(async move { layout_for(mode, &nodes, &edges) });

        self._layout_task = Some(cx.spawn(async move |this, cx| {
            let mut layout = layout_task.await;
            this.update(cx, |view, cx| {
                view.velocities.clear();
                view.apply_persisted(&mut layout);
                view.animate_to(layout, cx);
                view.fit_to_viewport(view.last_viewport, false);
                view.reheat_simulation(0.28, cx);
            })
            .ok();
        }));
    }

    fn animate_to(&mut self, target: Layout, cx: &mut Context<Self>) {
        if self.positions.is_empty() {
            self.positions = target.positions;
            self.clusters = target.clusters;
            cx.notify();
            return;
        }
        let start = Layout {
            positions: self.positions.clone(),
            clusters: target.clusters.clone(),
        };
        let steps = (LAYOUT_ANIMATION_DURATION.as_millis() / FRAME_STEP.as_millis()).max(1) as u32;

        self._layout_animation = Some(cx.spawn(async move |this, cx| {
            for step in 1..=steps {
                let t = step as f32 / steps as f32;
                let eased = 1.0 - (1.0 - t).powi(3);
                let frame = layout::lerp(&start, &target, eased);
                let alive = this.update(cx, |view, cx| {
                    view.positions = frame.positions;
                    view.clusters = frame.clusters;
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
                if step < steps {
                    cx.background_executor().timer(FRAME_STEP).await;
                }
            }
        }));
    }

    fn set_layout_mode(&mut self, mode: GridLayoutMode, cx: &mut Context<Self>) {
        if self.layout_mode == mode {
            return;
        }
        self.layout_mode = mode;
        self.save_persistence(cx);
        self.recompute_layout(cx);
    }

    pub fn set_web_scope(&mut self, scope: WebScope, cx: &mut Context<Self>) {
        if self.web_scope == scope {
            return;
        }
        self.web_scope = scope;
        self.fit_to_viewport(self.last_viewport, false);
        self.reheat_simulation(0.24, cx);
        cx.notify();
    }

    fn toggle_pin_selected(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            return;
        }
        let any_unpinned = self
            .selected
            .iter()
            .any(|id| !self.pinned_nodes.contains(id));

        for id in &self.selected {
            let Some(node) = self.nodes.iter().find(|n| n.id == *id) else {
                continue;
            };
            if any_unpinned {
                if let Some(&pos) = self.positions.get(id) {
                    self.persisted.pinned.insert(
                        node.path_display.clone(),
                        PinnedNode { x: pos.x, y: pos.y },
                    );
                    self.pinned_nodes.insert(*id);
                }
            } else {
                self.persisted.pinned.remove(&node.path_display);
                self.pinned_nodes.remove(id);
            }
        }
        self.save_persistence(cx);
        if !any_unpinned {
            self.reheat_simulation(0.45, cx);
        }
        cx.notify();
    }

    fn clear_all_pins(&mut self, cx: &mut Context<Self>) {
        if self.persisted.pinned.is_empty() {
            return;
        }
        self.persisted.pinned.clear();
        self.pinned_nodes.clear();
        self.save_persistence(cx);
        self.recompute_layout(cx);
    }

    fn copy_token_for_selected(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(node_id) = self.selected.iter().next().copied() else {
            return;
        };
        let Some(node) = self.nodes.iter().find(|n| n.id == node_id) else {
            return;
        };
        let token = format!("@{kind}:{}", node.path_display);
        cx.write_to_clipboard(ClipboardItem::new_string(token));
        self.flash_toast(format!("Copied @{kind}:{}", node.label), cx);
    }

    fn flash_toast(&mut self, message: String, cx: &mut Context<Self>) {
        self.status_toast = Some(message);
        cx.notify();
        self._toast_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            this.update(cx, |view, cx| {
                view.status_toast = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn open_node(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self
            .nodes
            .iter()
            .find(|node| node.id == id)
            .map(|node| node.path.clone())
        else {
            return;
        };
        if let Some(workspace) = self.workspace.upgrade() {
            workspace.update(cx, |workspace, cx| {
                workspace
                    .open_path(path, None, true, window, cx)
                    .detach_and_log_err(cx);
            });
        }
    }

    fn first_filtered_node(&self) -> Option<NodeId> {
        let query = self.filter_query.trim().to_ascii_lowercase();
        if query.is_empty() {
            return None;
        }
        self.nodes
            .iter()
            .find(|node| {
                node.path_display.to_ascii_lowercase().contains(&query)
                    || node.cluster.to_ascii_lowercase().contains(&query)
            })
            .map(|node| node.id)
    }

    fn filter_match_count(&self) -> usize {
        let query = self.filter_query.trim().to_ascii_lowercase();
        if query.is_empty() {
            return self.nodes.len();
        }
        self.nodes
            .iter()
            .filter(|node| {
                node.path_display.to_ascii_lowercase().contains(&query)
                    || node.cluster.to_ascii_lowercase().contains(&query)
            })
            .count()
    }

    fn node_degree(&self, id: NodeId) -> u16 {
        self.node_degrees.get(&id).copied().unwrap_or(0)
    }

    fn node_at_screen_pos(&self, bounds: Bounds<Pixels>, position: Point<Pixels>) -> Option<NodeId> {
        let viewport = Vec2::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
        let local = Vec2::new(
            f32::from(position.x - bounds.origin.x),
            f32::from(position.y - bounds.origin.y),
        );
        let scope = self.visible_scope_nodes();

        if self.layout_mode == GridLayoutMode::ForceDirectedGraph {
            let mut closest: Option<(NodeId, f32)> = None;
            for node in &self.nodes {
                if let Some(allowed) = &scope
                    && !allowed.contains(&node.id)
                {
                    continue;
                }
                let Some(&world_pos) = self.positions.get(&node.id) else {
                    continue;
                };
                let screen = self.camera.world_to_screen(world_pos, viewport);
                let hit_radius =
                    web_node_radius(self.node_degree(node.id), self.camera.zoom) + 7.5;
                let dist = (screen - local).length();
                if dist <= hit_radius && closest.is_none_or(|(_, best)| dist < best) {
                    closest = Some((node.id, dist));
                }
            }
            return closest.map(|(id, _)| id);
        }

        let world = self.camera.screen_to_world(local, viewport);
        self.nodes
            .iter()
            .rev()
            .find(|node| {
                let Some(&pos) = self.positions.get(&node.id) else {
                    return false;
                };
                world.x >= pos.x
                    && world.x <= pos.x + NODE_SIZE.x
                    && world.y >= pos.y
                    && world.y <= pos.y + NODE_SIZE.y
            })
            .map(|node| node.id)
    }

    pub(crate) fn mouse_down(
        &mut self,
        bounds: Bounds<Pixels>,
        button: MouseButton,
        position: Point<Pixels>,
        shift: bool,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        self.filter_editing = false;

        if button == MouseButton::Left
            && let Some(minimap) = self.minimap_info
            && minimap.bounds.contains(&position)
        {
            self.camera_target.pan = minimap.screen_to_world(position);
            self.camera.pan = self.camera_target.pan;
            self.drag = Some(DragState::ScrubMinimap);
            cx.notify();
            return;
        }

        if button == MouseButton::Middle {
            self.drag = Some(DragState::PanCanvas { last_pos: position });
            return;
        }
        if button != MouseButton::Left {
            return;
        }

        if let Some(hit_id) = self.node_at_screen_pos(bounds, position) {
            if click_count >= 2 {
                self.open_node(hit_id, window, cx);
                return;
            }
            if shift {
                if !self.selected.insert(hit_id) {
                    self.selected.remove(&hit_id);
                }
            } else {
                self.selected.clear();
                self.selected.insert(hit_id);
            }
            self.drag = Some(DragState::MoveNode {
                id: hit_id,
                start_pos: position,
                last_pos: position,
                moved: false,
            });
            self.reheat_simulation(0.65, cx);
            cx.notify();
        } else {
            if !shift {
                self.selected.clear();
            }
            self.drag = Some(DragState::PanCanvas { last_pos: position });
            cx.notify();
        }
    }

    pub(crate) fn mouse_move(
        &mut self,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        cx: &mut Context<Self>,
    ) {
        if pressed_button.is_none() {
            self.drag = None;
            let hit = if bounds.contains(&position) {
                self.node_at_screen_pos(bounds, position)
            } else {
                None
            };
            if hit != self.hovered_node {
                self.hovered_node = hit;
                cx.notify();
            }
            return;
        }

        let Some(drag) = self.drag else {
            return;
        };

        match drag {
            DragState::ScrubMinimap => {
                if let Some(minimap) = self.minimap_info {
                    self.camera_target.pan = minimap.screen_to_world(position);
                    self.camera.pan = self.camera_target.pan;
                    cx.notify();
                }
            }
            DragState::PanCanvas { last_pos } => {
                let delta_x = f32::from(position.x - last_pos.x);
                let delta_y = f32::from(position.y - last_pos.y);
                let pan_delta = Vec2::new(delta_x / self.camera.zoom, delta_y / self.camera.zoom);
                self.camera.pan -= pan_delta;
                self.camera_target.pan = self.camera.pan;
                self.drag = Some(DragState::PanCanvas { last_pos: position });
                cx.notify();
            }
            DragState::MoveNode {
                id,
                start_pos,
                last_pos,
                mut moved,
            } => {
                let delta_x = f32::from(position.x - last_pos.x);
                let delta_y = f32::from(position.y - last_pos.y);
                let total_dist = (f32::from(position.x - start_pos.x).powi(2)
                    + f32::from(position.y - start_pos.y).powi(2))
                .sqrt();
                if total_dist > 4.0 {
                    moved = true;
                }
                if let Some(pos) = self.positions.get_mut(&id) {
                    pos.x += delta_x / self.camera.zoom;
                    pos.y += delta_y / self.camera.zoom;
                }
                self.drag = Some(DragState::MoveNode {
                    id,
                    start_pos,
                    last_pos: position,
                    moved,
                });
                self.reheat_simulation(0.70, cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn mouse_up(
        &mut self,
        _bounds: Bounds<Pixels>,
        _position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if let DragState::MoveNode { id, moved, .. } = drag {
            if !moved {
                // Single click in Sidebar Obsidian Web immediately opens the file like a file tree.
                if self.presentation == GridBoxPresentation::Sidebar {
                    self.open_node(id, window, cx);
                }
                return;
            }
            if self.layout_mode == GridLayoutMode::StructuredGrid {
                if let Some(pos) = self.positions.get(&id).copied()
                    && let Some(node) = self.nodes.iter().find(|n| n.id == id)
                {
                    self.persisted.pinned.insert(
                        node.path_display.clone(),
                        PinnedNode { x: pos.x, y: pos.y },
                    );
                    self.pinned_nodes.insert(id);
                    self.save_persistence(cx);
                }
            } else {
                // In Obsidian Web, releasing a dragged node lets the spring web settle elastically!
                self.reheat_simulation(0.45, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn scroll_wheel(
        &mut self,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        delta_y: f32,
        cx: &mut Context<Self>,
    ) {
        if delta_y.abs() < 0.001 {
            return;
        }
        let viewport = Vec2::new(f32::from(bounds.size.width), f32::from(bounds.size.height));
        let cursor_local = Vec2::new(
            f32::from(position.x - bounds.origin.x),
            f32::from(position.y - bounds.origin.y),
        );
        let world_before = self.camera_target.screen_to_world(cursor_local, viewport);
        let factor = (1.0 + delta_y * 0.09).clamp(0.75, 1.35);
        self.camera_target.zoom = (self.camera_target.zoom * factor).clamp(0.18, 2.8);
        let world_after = self.camera_target.screen_to_world(cursor_local, viewport);
        self.camera_target.pan += world_before - world_after;
        self.ensure_frame_loop(cx);
        cx.notify();
    }

    fn handle_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.filter_editing {
            if event.keystroke.key == "/" && event.keystroke.modifiers == Default::default() {
                self.filter_editing = true;
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }

        if event.keystroke.key == "escape" {
            self.filter_editing = false;
            self.filter_query.clear();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if event.keystroke.key == "enter" {
            self.filter_editing = false;
            if let Some(first_match) = self.first_filtered_node() {
                self.selected.clear();
                self.selected.insert(first_match);
                self.center_on_node(first_match, cx);
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if event.keystroke.key == "backspace" {
            self.filter_query.pop();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.platform
            && !event.keystroke.modifiers.alt
            && let Some(ch) = &event.keystroke.key_char
        {
            self.filter_query.push_str(ch);
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn render_sidebar_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors();
        let workspace = self.workspace.clone();

        h_flex()
            .w_full()
            .px_2()
            .py_1()
            .gap_1()
            .justify_between()
            .items_center()
            .border_b_1()
            .border_color(colors.border_variant)
            .child(
                h_flex()
                    .gap_0p5()
                    .items_center()
                    .child(
                        Button::new("sidebar-web-all", t!("All"))
                            .label_size(LabelSize::XSmall)
                            .style(if self.web_scope == WebScope::FullRepo {
                                ButtonStyle::Tinted(TintColor::Accent)
                            } else {
                                ButtonStyle::Subtle
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_web_scope(WebScope::FullRepo, cx);
                            })),
                    )
                    .child(
                        Button::new("sidebar-web-local", t!("Local"))
                            .label_size(LabelSize::XSmall)
                            .style(if self.web_scope == WebScope::LocalNeighbors {
                                ButtonStyle::Tinted(TintColor::Accent)
                            } else {
                                ButtonStyle::Subtle
                            })
                            .tooltip(Tooltip::text(t!(
                                "Show connected web around active file"
                            )))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_web_scope(WebScope::LocalNeighbors, cx);
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_0p5()
                    .items_center()
                    .child(
                        IconButton::new("sidebar-web-filter", IconName::MagnifyingGlass)
                            .icon_size(IconSize::XSmall)
                            .toggle_state(self.filter_editing || !self.filter_query.is_empty())
                            .tooltip(Tooltip::text(t!("Filter (/)")))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.focus_handle.focus(window, cx);
                                view.filter_editing = !view.filter_editing;
                                cx.notify();
                            })),
                    )
                    .child(
                        IconButton::new("sidebar-web-fit", IconName::Crosshair)
                            .icon_size(IconSize::XSmall)
                            .tooltip(Tooltip::text(t!("Fit Graph to View")))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.fit_to_viewport(view.last_viewport, false);
                                view.ensure_frame_loop(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        IconButton::new("sidebar-web-expand", IconName::Maximize)
                            .icon_size(IconSize::XSmall)
                            .tooltip(Tooltip::text(t!("Open Full Web Tab")))
                            .on_click(move |_, window, cx| {
                                if let Some(ws) = workspace.upgrade() {
                                    ws.update(cx, |workspace, cx| {
                                        GridBoxView::open(workspace, window, cx);
                                    });
                                }
                            }),
                    ),
            )
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors();
        let import_count = self
            .edges
            .iter()
            .filter(|edge| matches!(edge.kind, EdgeKind::Import))
            .count();
        let co_change_count = self
            .edges
            .iter()
            .filter(|edge| matches!(edge.kind, EdgeKind::GitCoChange { .. }))
            .count();
        let zoom_pct = format!("{}%", (self.camera.zoom * 100.0).round() as i32);

        let stats_text = if !self.filter_query.trim().is_empty() {
            format!("{} / {} matches", self.filter_match_count(), self.nodes.len())
        } else {
            format!("{} files · {} links", self.nodes.len(), import_count)
        };

        let filter_label = if !self.filter_query.is_empty() {
            if self.filter_editing {
                format!("/ {}|", self.filter_query)
            } else {
                format!("/ {}", self.filter_query)
            }
        } else if self.filter_editing {
            t!("Type to filter…").to_string()
        } else {
            t!("Filter (/)").to_string()
        };

        h_flex()
            .w_full()
            .px_3()
            .py_1p5()
            .gap_2()
            .justify_between()
            .items_center()
            .bg(colors.toolbar_background)
            .border_b_1()
            .border_color(colors.border_variant)
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .child(
                        Button::new("grid-mode-force", t!("Web"))
                            .label_size(LabelSize::Small)
                            .style(if self.layout_mode == GridLayoutMode::ForceDirectedGraph {
                                ButtonStyle::Tinted(TintColor::Accent)
                            } else {
                                ButtonStyle::Subtle
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_layout_mode(GridLayoutMode::ForceDirectedGraph, cx);
                            })),
                    )
                    .child(
                        Button::new("grid-mode-structured", t!("Grid"))
                            .label_size(LabelSize::Small)
                            .style(if self.layout_mode == GridLayoutMode::StructuredGrid {
                                ButtonStyle::Tinted(TintColor::Accent)
                            } else {
                                ButtonStyle::Subtle
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.set_layout_mode(GridLayoutMode::StructuredGrid, cx);
                            })),
                    )
                    .when(self.layout_mode == GridLayoutMode::ForceDirectedGraph, |row| {
                        row.child(
                            Button::new("grid-scope-local", t!("Local"))
                                .label_size(LabelSize::Small)
                                .style(if self.web_scope == WebScope::LocalNeighbors {
                                    ButtonStyle::Tinted(TintColor::Accent)
                                } else {
                                    ButtonStyle::Subtle
                                })
                                .tooltip(Tooltip::text(t!(
                                    "Show connected web around active file"
                                )))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    let next = if view.web_scope == WebScope::LocalNeighbors {
                                        WebScope::FullRepo
                                    } else {
                                        WebScope::LocalNeighbors
                                    };
                                    view.set_web_scope(next, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("grid-co-changes", t!("Co-Changes"))
                            .label_size(LabelSize::Small)
                            .style(if self.show_co_changes {
                                ButtonStyle::Tinted(TintColor::Warning)
                            } else {
                                ButtonStyle::Subtle
                            })
                            .tooltip(Tooltip::text(format!(
                                "Toggle Git co-change edges ({co_change_count})"
                            )))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.show_co_changes = !view.show_co_changes;
                                view.rebuild_degree_cache();
                                view.save_persistence(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Label::new(stats_text)
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new("grid-filter-btn", filter_label)
                            .label_size(LabelSize::Small)
                            .start_icon(
                                Icon::new(IconName::MagnifyingGlass).size(IconSize::XSmall),
                            )
                            .style(if self.filter_editing || !self.filter_query.is_empty() {
                                ButtonStyle::Tinted(TintColor::Accent)
                            } else {
                                ButtonStyle::Subtle
                            })
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.focus_handle.focus(window, cx);
                                view.filter_editing = !view.filter_editing;
                                cx.notify();
                            })),
                    )
                    .when(!self.filter_query.is_empty(), |row| {
                        row.child(
                            IconButton::new("grid-filter-clear", IconName::Close)
                                .icon_size(IconSize::XSmall)
                                .tooltip(Tooltip::text(t!("Clear filter")))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.filter_query.clear();
                                    view.filter_editing = false;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("grid-fit-btn", t!("Fit"))
                            .label_size(LabelSize::Small)
                            .style(ButtonStyle::Subtle)
                            .tooltip(Tooltip::for_action_title(
                                t!("Fit Graph to View"),
                                &FitToView,
                            ))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.fit_to_viewport(view.last_viewport, false);
                                view.ensure_frame_loop(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("grid-zoom-out", "-")
                            .label_size(LabelSize::Small)
                            .style(ButtonStyle::Subtle)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.camera_target.zoom =
                                    (view.camera_target.zoom / 1.25).clamp(0.18, 2.8);
                                view.ensure_frame_loop(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Label::new(zoom_pct)
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .child(
                        Button::new("grid-zoom-in", "+")
                            .label_size(LabelSize::Small)
                            .style(ButtonStyle::Subtle)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.camera_target.zoom =
                                    (view.camera_target.zoom * 1.25).clamp(0.18, 2.8);
                                view.ensure_frame_loop(cx);
                                cx.notify();
                            })),
                    )
                    .when(!self.persisted.pinned.is_empty(), |row| {
                        row.child(
                            Button::new("grid-reset-pins", t!("Unpin All"))
                                .label_size(LabelSize::Small)
                                .style(ButtonStyle::Subtle)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.clear_all_pins(cx);
                                })),
                        )
                    })
                    .child(
                        IconButton::new("grid-refresh-btn", IconName::ArrowCircle)
                            .icon_size(IconSize::XSmall)
                            .tooltip(Tooltip::text(t!("Re-index Project Graph")))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.reindex(cx);
                            })),
                    ),
            )
    }

    fn render_sidebar_footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors();
        let active_id = self
            .hovered_node
            .or(self.active_editor_node)
            .or_else(|| self.selected.iter().next().copied());
        let active_node = active_id.and_then(|id| self.nodes.iter().find(|n| n.id == id));

        h_flex()
            .w_full()
            .px_2()
            .py_1()
            .gap_1p5()
            .justify_between()
            .items_center()
            .border_t_1()
            .border_color(colors.border_variant)
            .child(if self.filter_editing || !self.filter_query.is_empty() {
                let text = if self.filter_editing {
                    format!("/ {}|", self.filter_query)
                } else {
                    format!("/ {}", self.filter_query)
                };
                Label::new(text)
                    .size(LabelSize::XSmall)
                    .color(Color::Accent)
                    .truncate()
            } else if let Some(node) = active_node {
                Label::new(node.path_display.clone())
                    .size(LabelSize::XSmall)
                    .color(Color::Muted)
                    .truncate()
            } else {
                Label::new(t!("Click node to open · Drag to pull web"))
                    .size(LabelSize::XSmall)
                    .color(Color::Muted)
                    .truncate()
            })
    }

    fn render_inspector_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors();
        let active_id = self
            .selected
            .iter()
            .next()
            .copied()
            .or(self.hovered_node)
            .or(self.active_editor_node);
        let active_node = active_id.and_then(|id| self.nodes.iter().find(|n| n.id == id));

        let bar = h_flex()
            .w_full()
            .px_3()
            .py_1p5()
            .gap_2()
            .justify_between()
            .items_center()
            .bg(colors.surface_background)
            .border_t_1()
            .border_color(colors.border_variant);

        if let Some(node) = active_node {
            let incoming = self
                .edges
                .iter()
                .filter(|e| e.to == node.id && matches!(e.kind, EdgeKind::Import))
                .count();
            let outgoing = self
                .edges
                .iter()
                .filter(|e| e.from == node.id && matches!(e.kind, EdgeKind::Import))
                .count();
            let co_changes = self
                .edges
                .iter()
                .filter(|e| {
                    (e.from == node.id || e.to == node.id)
                        && matches!(e.kind, EdgeKind::GitCoChange { .. })
                })
                .count();
            let is_pinned = self.pinned_nodes.contains(&node.id);
            let node_id = node.id;

            let relation_summary = if co_changes > 0 {
                format!("in {incoming} · out {outgoing} · co {co_changes}")
            } else {
                format!("in {incoming} · out {outgoing}")
            };

            bar.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Label::new(node.path_display.clone())
                            .size(LabelSize::Small)
                            .color(Color::Default),
                    )
                    .child(
                        Label::new(relation_summary)
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .when_some(self.status_toast.clone(), |row, toast| {
                        row.child(Label::new(toast).size(LabelSize::XSmall).color(Color::Accent))
                    }),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .when(!self.selected.is_empty(), |row| {
                        row.child(
                            Button::new("grid-open-file", t!("Open File"))
                                .label_size(LabelSize::Small)
                                .style(ButtonStyle::Tinted(TintColor::Accent))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.open_node(node_id, window, cx);
                                })),
                        )
                        .child(
                            Button::new("grid-copy-skeleton", t!("Copy @skeleton"))
                                .label_size(LabelSize::Small)
                                .style(ButtonStyle::OutlinedGhost)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.copy_token_for_selected("skeleton", cx);
                                })),
                        )
                        .child(
                            Button::new("grid-copy-subgraph", t!("Copy @subgraph"))
                                .label_size(LabelSize::Small)
                                .style(ButtonStyle::OutlinedGhost)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.copy_token_for_selected("subgraph", cx);
                                })),
                        )
                        .child(
                            Button::new(
                                "grid-toggle-pin",
                                if is_pinned { t!("Unpin") } else { t!("Pin") },
                            )
                            .label_size(LabelSize::Small)
                            .style(ButtonStyle::Subtle)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.toggle_pin_selected(cx);
                            })),
                        )
                    }),
            )
        } else {
            bar.child(
                Label::new(t!(
                    "Drag nodes to pull the web · Scroll to zoom · Double-click to open"
                ))
                .size(LabelSize::XSmall)
                .color(Color::Muted),
            )
            .when_some(self.status_toast.clone(), |row, toast| {
                row.child(Label::new(toast).size(LabelSize::XSmall).color(Color::Accent))
            })
        }
    }
}

impl Focusable for GridBoxView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<ItemEvent> for GridBoxView {}

impl Render for GridBoxView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_sidebar = self.presentation == GridBoxPresentation::Sidebar;
        let background = if is_sidebar {
            cx.theme().colors().panel_background
        } else {
            cx.theme().colors().editor_background
        };
        let cache_key = if is_sidebar {
            "grid-box-sidebar-labels"
        } else {
            "grid-box-labels"
        };
        let labels = window.use_keyed_state(cache_key, cx, |_, _| LabelCache::default());
        let is_empty = self.nodes.is_empty();
        let key_context = if self.filter_editing {
            "GridBoxFilter"
        } else {
            "GridBox"
        };

        v_flex()
            .id(if is_sidebar {
                "GridBoxSidebar"
            } else {
                "GridBox"
            })
            .key_context(key_context)
            .track_focus(&self.focus_handle(cx))
            .on_key_down(cx.listener(|view, event, _window, cx| {
                view.handle_key_down(event, cx);
            }))
            .on_action(cx.listener(|view, _: &ToggleLayoutMode, _window, cx| {
                let next = match view.layout_mode {
                    GridLayoutMode::StructuredGrid => GridLayoutMode::ForceDirectedGraph,
                    GridLayoutMode::ForceDirectedGraph => GridLayoutMode::StructuredGrid,
                };
                view.set_layout_mode(next, cx);
            }))
            .on_action(cx.listener(|view, _: &PinSelectedNodes, _window, cx| {
                view.toggle_pin_selected(cx);
            }))
            .on_action(cx.listener(|view, _: &FitToView, _window, cx| {
                view.fit_to_viewport(view.last_viewport, false);
                view.ensure_frame_loop(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &ZoomIn, _window, cx| {
                view.camera_target.zoom = (view.camera_target.zoom * 1.25).clamp(0.18, 2.8);
                view.ensure_frame_loop(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &ZoomOut, _window, cx| {
                view.camera_target.zoom = (view.camera_target.zoom / 1.25).clamp(0.18, 2.8);
                view.ensure_frame_loop(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &ResetPins, _window, cx| {
                view.clear_all_pins(cx);
            }))
            .on_action(cx.listener(|view, _: &ToggleCoChanges, _window, cx| {
                view.show_co_changes = !view.show_co_changes;
                view.rebuild_degree_cache();
                view.save_persistence(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &OpenSelectedNode, window, cx| {
                if let Some(id) = view.selected.iter().next().copied() {
                    view.open_node(id, window, cx);
                }
            }))
            .on_action(cx.listener(|view, _: &ClearSelection, _window, cx| {
                view.filter_editing = false;
                if !view.filter_query.is_empty() {
                    view.filter_query.clear();
                } else {
                    view.selected.clear();
                }
                cx.notify();
            }))
            .size_full()
            .bg(background)
            .child(if is_sidebar {
                self.render_sidebar_toolbar(cx).into_any_element()
            } else {
                self.render_toolbar(cx).into_any_element()
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .child(canvas_element::render_canvas(cx.entity(), labels))
                    .when(is_empty, |container| {
                        container.child(
                            v_flex()
                                .size_full()
                                .px_4()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .child(
                                    Icon::new(IconName::GridBox)
                                        .size(IconSize::XLarge)
                                        .color(Color::Muted),
                                )
                                .child(
                                    Label::new(t!("No source files indexed yet"))
                                        .size(LabelSize::Small),
                                )
                                .child(
                                    Label::new(t!(
                                        "Open a project folder to view its file web"
                                    ))
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                                ),
                        )
                    }),
            )
            .child(if is_sidebar {
                self.render_sidebar_footer(cx).into_any_element()
            } else {
                self.render_inspector_bar(cx).into_any_element()
            })
    }
}

impl Item for GridBoxView {
    type Event = ItemEvent;

    fn tab_content_text(&self, _detail: usize, _cx: &App) -> SharedString {
        SharedString::from("File Web")
    }

    fn tab_icon(&self, _window: &Window, _cx: &App) -> Option<Icon> {
        Some(Icon::new(IconName::GridBox))
    }

    fn to_item_events(event: &Self::Event, f: &mut dyn FnMut(ItemEvent)) {
        f(*event);
    }
}

fn layout_for(mode: GridLayoutMode, nodes: &[GridNode], edges: &[GridEdge]) -> Layout {
    match mode {
        GridLayoutMode::StructuredGrid => layout::structured_grid(nodes, edges),
        GridLayoutMode::ForceDirectedGraph => layout::force_directed(nodes, edges),
    }
}
