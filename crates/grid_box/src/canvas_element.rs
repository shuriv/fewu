//! GPU canvas renderer for fewu's Obsidian-style File Web and Grid-Box views.
//!
//! Renders either:
//! - **Obsidian Web (`ForceDirectedGraph`)**: glowing degree-scaled circular nodes,
//!   silky file-to-file import/module/co-change threads, active-editor halo pulse,
//!   hover spotlighting, centered zoom-adaptive labels, and optional minimap;
//! - **Structured Grid (`StructuredGrid`)**: architectural blueprint grid with
//!   grouped module frames and language-badged file cards.

use std::collections::{HashMap, HashSet};

use gpui::{
    App, Bounds, DispatchPhase, Entity, Font, Hsla, IntoElement, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, Pixels, Point, ScrollDelta, ScrollWheelEvent, ShapedLine,
    SharedString, Styled, TextAlign, TextRun, TransformationMatrix, Window, canvas, fill, point,
    px, size,
};
use theme::{ActiveTheme, Appearance};
use util::ResultExt as _;

use crate::file_visuals;
use crate::grid_box_view::{
    EdgeKind, GridBoxPresentation, GridBoxView, GridLayoutMode, MinimapInfo, NodeId,
};
use crate::layout::{NODE_SIZE, Vec2};

const CLUSTER_RADIUS: f32 = 10.0;
const NODE_RADIUS: f32 = 7.0;
const ACCENT_BAR_WIDTH: f32 = 3.5;
const EDGE_HIGHLIGHT_THICKNESS: f32 = 2.0;
const EDGE_NORMAL_THICKNESS: f32 = 1.25;
const LABEL_ZOOM_THRESHOLD: f32 = 0.32;
const SUBTITLE_ZOOM_THRESHOLD: f32 = 0.54;
const BADGE_ZOOM_THRESHOLD: f32 = 0.62;
const CLUSTER_LABEL_THRESHOLD: f32 = 0.22;
const MAX_CACHED_LABELS: usize = 2048;

const MINIMAP_WIDTH: f32 = 168.0;
const MINIMAP_HEIGHT: f32 = 108.0;
const MINIMAP_MARGIN: f32 = 14.0;
const MINIMAP_PADDING: f32 = 10.0;

#[derive(Default)]
pub struct LabelCache {
    is_dark: Option<bool>,
    accent_rgba: Option<u32>,
    entries: HashMap<(SharedString, u8, u8), ShapedLine>,
}

impl LabelCache {
    fn ensure_theme(&mut self, is_dark: bool, accent: Hsla) {
        let rgba = accent.to_rgb();
        let packed = (((rgba.r * 255.0) as u32) << 16)
            | (((rgba.g * 255.0) as u32) << 8)
            | ((rgba.b * 255.0) as u32);
        if self.is_dark != Some(is_dark) || self.accent_rgba != Some(packed) {
            self.entries.clear();
            self.is_dark = Some(is_dark);
            self.accent_rgba = Some(packed);
        } else if self.entries.len() > MAX_CACHED_LABELS {
            self.entries.clear();
        }
    }

    pub fn invalidate(&mut self) {
        self.entries.clear();
    }
}

pub fn render_canvas(view: Entity<GridBoxView>, labels: Entity<LabelCache>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| prepaint(&view, &labels, bounds, window, cx),
        move |bounds, state, window, cx| paint(bounds, state, window, cx),
    )
    .size_full()
}

pub(crate) fn web_node_radius(total_degree: u16, zoom: f32) -> f32 {
    let base = (10.0 + (total_degree as f32).sqrt() * 1.85).clamp(10.0, 17.5);
    base * zoom.clamp(0.55, 1.75)
}

fn prepaint(
    view: &Entity<GridBoxView>,
    labels: &Entity<LabelCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> PaintState {
    let viewport = Vec2::new(f32::from(bounds.size.width), f32::from(bounds.size.height));

    view.update(cx, |view, _| {
        view.set_last_viewport(viewport);
        view.apply_pending_fit(viewport);
    });

    let read = view.read(cx);
    let camera = read.camera;
    let layout_mode = read.layout_mode;
    let presentation = read.presentation;
    let selected = read.selected.clone();
    let hovered = read.hovered_node;
    let active_editor_node = read.active_editor_node;
    let active_pulse = read.active_pulse();
    let show_co_changes = read.show_co_changes;
    let filter_query = read.filter_query.trim().to_ascii_lowercase();
    let has_filter = !filter_query.is_empty();
    let visible_scope = read.visible_scope_nodes();

    let focus_node = hovered.or_else(|| selected.iter().next().copied());
    let mut active_neighbors: HashSet<NodeId> = HashSet::new();
    let mut degree_map: HashMap<NodeId, (u16, u16)> = HashMap::new();
    let mut web_degree: HashMap<NodeId, u16> = HashMap::new();

    for edge in &read.edges {
        if !show_co_changes && matches!(edge.kind, EdgeKind::GitCoChange { .. }) {
            continue;
        }
        if let Some(scope) = &visible_scope
            && (!scope.contains(&edge.from) || !scope.contains(&edge.to))
        {
            continue;
        }
        if matches!(edge.kind, EdgeKind::Import) {
            degree_map.entry(edge.from).or_default().1 += 1;
            degree_map.entry(edge.to).or_default().0 += 1;
            *web_degree.entry(edge.from).or_default() += 2;
            *web_degree.entry(edge.to).or_default() += 2;
        } else {
            *web_degree.entry(edge.from).or_default() += 1;
            *web_degree.entry(edge.to).or_default() += 1;
        }
        if let Some(focus_id) = focus_node {
            if edge.from == focus_id {
                active_neighbors.insert(edge.to);
            } else if edge.to == focus_id {
                active_neighbors.insert(edge.from);
            }
        }
    }
    if let Some(focus_id) = focus_node {
        active_neighbors.insert(focus_id);
    }

    let mut matching_nodes: HashSet<NodeId> = HashSet::new();
    let mut node_meta: HashMap<
        NodeId,
        (
            SharedString,
            SharedString,
            SharedString,
            SharedString,
            SharedString,
            bool,
        ),
    > = HashMap::with_capacity(read.nodes.len());

    let is_web = layout_mode == GridLayoutMode::ForceDirectedGraph;
    let card_screen_width = NODE_SIZE.x * camera.zoom;
    let label_max_chars = if is_web {
        if presentation == GridBoxPresentation::Sidebar {
            22
        } else {
            26
        }
    } else {
        ((card_screen_width - 54.0) / (6.8 * camera.zoom.clamp(0.75, 1.25)))
            .floor()
            .clamp(9.0, 20.0) as usize
    };
    let sub_max_chars = (label_max_chars + 4).clamp(12, 26);

    for node in &read.nodes {
        if let Some(scope) = &visible_scope
            && !scope.contains(&node.id)
        {
            continue;
        }
        let dir_label: SharedString = node
            .path_display
            .rsplit_once('/')
            .map(|(dir, _)| truncate_left(dir, sub_max_chars))
            .unwrap_or_default()
            .into();
        let file_label: SharedString = truncate_right(&node.label, label_max_chars).into();
        let file_name: SharedString = node.label.clone().into();
        let ext: SharedString = node.extension.clone().into();
        let badge_text: SharedString = short_lang_badge(&node.extension).into();
        let pinned = read.pinned_nodes.contains(&node.id);

        if !has_filter
            || node.path_display.to_ascii_lowercase().contains(&filter_query)
            || node.cluster.to_ascii_lowercase().contains(&filter_query)
        {
            matching_nodes.insert(node.id);
        }
        node_meta.insert(
            node.id,
            (file_label, file_name, dir_label, ext, badge_text, pinned),
        );
    }

    let to_screen = |world: Vec2| -> Point<Pixels> {
        let screen = camera.world_to_screen(world, viewport);
        point(bounds.origin.x + px(screen.x), bounds.origin.y + px(screen.y))
    };

    let mut painted_web_nodes: Vec<PaintedWebNode> = Vec::new();
    let mut painted_card_nodes: Vec<PaintedCardNode> = Vec::new();
    let mut web_centers: HashMap<NodeId, Point<Pixels>> = HashMap::new();
    let mut card_rects: HashMap<NodeId, Bounds<Pixels>> = HashMap::new();
    let mut visible_edges: Vec<PaintedEdge> = Vec::new();
    let mut cluster_screen_bounds: Vec<PaintedCluster> = Vec::new();

    if is_web {
        for (id, &world_pos) in &read.positions {
            if let Some(scope) = &visible_scope
                && !scope.contains(id)
            {
                continue;
            }
            let center = to_screen(world_pos);
            web_centers.insert(*id, center);

            let Some((label, file_name, _sublabel, ext, _badge, pinned)) = node_meta.get(id) else {
                continue;
            };
            let total_degree = web_degree.get(id).copied().unwrap_or(0);
            let radius = web_node_radius(total_degree, camera.zoom);
            let hit_bounds = Bounds::centered_at(center, size(px(radius * 4.0), px(radius * 4.0)));
            if !rects_intersect(hit_bounds, bounds) {
                continue;
            }
            let dimmed = (has_filter && !matching_nodes.contains(id))
                || (focus_node.is_some() && !has_filter && !active_neighbors.contains(id));
            let is_active_editor = active_editor_node == Some(*id);
            let is_selected = selected.contains(id);
            let is_hovered = hovered == Some(*id);
            let is_neighbor = focus_node.is_some() && active_neighbors.contains(id);

            painted_web_nodes.push(PaintedWebNode {
                id: *id,
                center,
                radius,
                label: label.clone(),
                file_name: file_name.clone(),
                extension: ext.clone(),
                total_degree,
                pinned: *pinned,
                dimmed,
                is_selected,
                is_hovered,
                is_active_editor,
                is_neighbor,
            });
        }

        // Paint order: dimmed first -> normal -> hubs -> active/selected -> hovered on top.
        painted_web_nodes.sort_by_key(|node| {
            if node.is_hovered {
                4u8
            } else if node.is_selected || node.is_active_editor {
                3u8
            } else if !node.dimmed {
                2u8
            } else {
                1u8
            }
        });

        for edge in &read.edges {
            if !show_co_changes && matches!(edge.kind, EdgeKind::GitCoChange { .. }) {
                continue;
            }
            let (Some(&from_center), Some(&to_center)) =
                (web_centers.get(&edge.from), web_centers.get(&edge.to))
            else {
                continue;
            };
            let edge_bounds = Bounds::from_corners(from_center, to_center).dilate(px(16.0));
            if rects_intersect(edge_bounds, bounds) {
                let related = focus_node.is_some_and(|f| f == edge.from || f == edge.to);
                let outgoing = focus_node == Some(edge.from);
                visible_edges.push(PaintedEdge {
                    from: from_center,
                    to: to_center,
                    kind: edge.kind,
                    highlighted: related,
                    outgoing,
                    dimmed: focus_node.is_some() && !related,
                });
            }
        }
    } else {
        let node_screen_size = size(px(NODE_SIZE.x * camera.zoom), px(NODE_SIZE.y * camera.zoom));
        for (id, &world_pos) in &read.positions {
            let top_left = to_screen(world_pos);
            let node_rect = Bounds::new(top_left, node_screen_size);
            card_rects.insert(*id, node_rect);
            if rects_intersect(node_rect, bounds)
                && let Some((label, file_name, sublabel, ext, badge_text, pinned)) = node_meta.get(id)
            {
                let dimmed = (has_filter && !matching_nodes.contains(id))
                    || (focus_node.is_some() && !has_filter && !active_neighbors.contains(id));
                let degree = degree_map.get(id).copied().unwrap_or((0, 0));
                painted_card_nodes.push(PaintedCardNode {
                    id: *id,
                    bounds: node_rect,
                    label: label.clone(),
                    file_name: file_name.clone(),
                    sublabel: sublabel.clone(),
                    extension: ext.clone(),
                    badge: badge_text.clone(),
                    degree_in: degree.0,
                    degree_out: degree.1,
                    pinned: *pinned,
                    dimmed,
                    is_selected: selected.contains(id),
                    is_hovered: hovered == Some(*id),
                });
            }
        }

        for cluster in &read.clusters {
            let origin = to_screen(cluster.origin);
            let rect = Bounds::new(
                origin,
                size(
                    px(cluster.size.x * camera.zoom),
                    px(cluster.size.y * camera.zoom),
                ),
            );
            if rects_intersect(rect, bounds) {
                cluster_screen_bounds.push(PaintedCluster {
                    bounds: rect,
                    label: SharedString::from(truncate_right(&cluster.label, 28)),
                });
            }
        }

        for edge in &read.edges {
            if !show_co_changes && matches!(edge.kind, EdgeKind::GitCoChange { .. }) {
                continue;
            }
            if matches!(edge.kind, EdgeKind::DirectoryLink) {
                continue;
            }
            let (Some(&from_bounds), Some(&to_bounds)) =
                (card_rects.get(&edge.from), card_rects.get(&edge.to))
            else {
                continue;
            };
            let (from_point, to_point) = port_points(from_bounds, to_bounds);
            let edge_bounds = Bounds::from_corners(from_point, to_point).dilate(px(36.0));
            if rects_intersect(edge_bounds, bounds) {
                let related = focus_node.is_some_and(|f| f == edge.from || f == edge.to);
                let outgoing = focus_node == Some(edge.from);
                visible_edges.push(PaintedEdge {
                    from: from_point,
                    to: to_point,
                    kind: edge.kind,
                    highlighted: related,
                    outgoing,
                    dimmed: focus_node.is_some() && !related,
                });
            }
        }
    }

    let minimap = if presentation == GridBoxPresentation::FullTab {
        compute_minimap(
            bounds,
            viewport,
            camera,
            is_web,
            &read.positions,
            &read.clusters,
            &selected,
            active_editor_node,
        )
    } else {
        None
    };
    let minimap_info = minimap.as_ref().map(|m| m.info);

    let _ = read;
    view.update(cx, |view, _| {
        view.set_minimap_info(minimap_info);
    });

    let (
        is_dark,
        label_color,
        label_dim_color,
        sublabel_color,
        sublabel_dim_color,
        cluster_text_color,
        badge_color,
        accent_color,
    ) = {
        let theme = cx.theme();
        (
            theme.appearance() == Appearance::Dark,
            theme.colors().text,
            theme.colors().text.opacity(0.45),
            theme.colors().text_muted,
            theme.colors().text_muted.opacity(0.38),
            theme.colors().text_accent,
            theme.colors().text_muted,
            theme.colors().text_accent,
        )
    };

    let font = window.text_style().font();
    let mut shaped_labels = HashMap::new();
    let mut shaped_sublabels = HashMap::new();
    let mut shaped_badges = HashMap::new();
    let mut shaped_clusters = Vec::new();

    labels.update(cx, |cache, _| {
        cache.ensure_theme(is_dark, accent_color);

        if is_web {
            let web_font_size = if presentation == GridBoxPresentation::Sidebar {
                (10.5 * camera.zoom.clamp(0.82, 1.18)).clamp(9.5, 12.5)
            } else {
                (11.0 * camera.zoom.clamp(0.78, 1.25)).clamp(9.5, 13.5)
            };
            let web_bucket = (web_font_size * 2.0).round() as u8;
            let show_all_threshold = if presentation == GridBoxPresentation::Sidebar {
                0.78
            } else {
                0.68
            };
            let hub_threshold = if presentation == GridBoxPresentation::Sidebar {
                0.48
            } else {
                0.42
            };

            for node in &painted_web_nodes {
                let force_show = node.is_hovered
                    || node.is_selected
                    || node.is_active_editor
                    || node.is_neighbor
                    || (has_filter && !node.dimmed);
                let show_by_zoom = !node.dimmed
                    && (camera.zoom >= show_all_threshold
                        || (node.total_degree >= 5 && camera.zoom >= hub_threshold));
                if !force_show && !show_by_zoom {
                    continue;
                }
                let (role, color) = if node.is_hovered || node.is_active_editor || node.is_selected
                {
                    (10u8, label_color)
                } else if node.is_neighbor || (has_filter && !node.dimmed) {
                    (11u8, label_color.opacity(0.88))
                } else {
                    (12u8, sublabel_color.opacity(0.82))
                };
                let key = (node.label.clone(), role, web_bucket);
                let shaped = cache
                    .entries
                    .entry(key)
                    .or_insert_with(|| shape_text(window, &node.label, web_font_size, &font, color))
                    .clone();
                shaped_labels.insert(node.id, shaped);
            }
        } else {
            let font_size = (12.0 * camera.zoom).clamp(9.0, 14.5);
            let sub_font_size = (10.0 * camera.zoom).clamp(8.0, 11.5);
            let badge_font_size = (8.5 * camera.zoom).clamp(7.5, 10.0);
            let cluster_font_size = (11.0 * camera.zoom).clamp(9.0, 13.0);

            let font_bucket = (font_size * 2.0).round() as u8;
            let sub_bucket = (sub_font_size * 2.0).round() as u8;
            let badge_bucket = (badge_font_size * 2.0).round() as u8;
            let cluster_bucket = (cluster_font_size * 2.0).round() as u8;

            if camera.zoom >= LABEL_ZOOM_THRESHOLD {
                for node in &painted_card_nodes {
                    let role = if node.dimmed { 1u8 } else { 0u8 };
                    let color = if node.dimmed {
                        label_dim_color
                    } else {
                        label_color
                    };
                    let key = (node.label.clone(), role, font_bucket);
                    let shaped = cache
                        .entries
                        .entry(key)
                        .or_insert_with(|| shape_text(window, &node.label, font_size, &font, color))
                        .clone();
                    shaped_labels.insert(node.id, shaped);
                }
            }
            if camera.zoom >= SUBTITLE_ZOOM_THRESHOLD {
                for node in &painted_card_nodes {
                    if node.sublabel.is_empty() {
                        continue;
                    }
                    let role = if node.dimmed { 3u8 } else { 2u8 };
                    let color = if node.dimmed {
                        sublabel_dim_color
                    } else {
                        sublabel_color
                    };
                    let key = (node.sublabel.clone(), role, sub_bucket);
                    let shaped = cache
                        .entries
                        .entry(key)
                        .or_insert_with(|| {
                            shape_text(window, &node.sublabel, sub_font_size, &font, color)
                        })
                        .clone();
                    shaped_sublabels.insert(node.id, shaped);
                }
            }
            if camera.zoom >= BADGE_ZOOM_THRESHOLD {
                for node in &painted_card_nodes {
                    if node.badge.is_empty() {
                        continue;
                    }
                    let badge_text = if node.degree_in + node.degree_out > 0
                        && (node.is_hovered || node.is_selected)
                    {
                        SharedString::from(format!("{}/{}", node.degree_in, node.degree_out))
                    } else {
                        node.badge.clone()
                    };
                    let role = if node.dimmed { 5u8 } else { 4u8 };
                    let color = if node.dimmed {
                        badge_color.opacity(0.4)
                    } else {
                        badge_color
                    };
                    let key = (badge_text.clone(), role, badge_bucket);
                    let shaped = cache
                        .entries
                        .entry(key)
                        .or_insert_with(|| {
                            shape_text(window, &badge_text, badge_font_size, &font, color)
                        })
                        .clone();
                    shaped_badges.insert(node.id, shaped);
                }
            }
            if camera.zoom >= CLUSTER_LABEL_THRESHOLD {
                for cluster in &cluster_screen_bounds {
                    let key = (cluster.label.clone(), 6u8, cluster_bucket);
                    let shaped = cache
                        .entries
                        .entry(key)
                        .or_insert_with(|| {
                            shape_text(
                                window,
                                &cluster.label,
                                cluster_font_size,
                                &font,
                                cluster_text_color,
                            )
                        })
                        .clone();
                    shaped_clusters.push((cluster.bounds.origin, shaped));
                }
            }
        }
    });

    PaintState {
        view: view.clone(),
        is_web,
        presentation,
        camera_pan: camera.pan,
        camera_zoom: camera.zoom,
        active_pulse,
        clusters: cluster_screen_bounds,
        edges: visible_edges,
        web_nodes: painted_web_nodes,
        card_nodes: painted_card_nodes,
        node_labels: shaped_labels,
        node_sublabels: shaped_sublabels,
        node_badges: shaped_badges,
        cluster_labels: shaped_clusters,
        minimap,
    }
}

struct PaintedCluster {
    bounds: Bounds<Pixels>,
    label: SharedString,
}

struct PaintedWebNode {
    id: NodeId,
    center: Point<Pixels>,
    radius: f32,
    label: SharedString,
    file_name: SharedString,
    extension: SharedString,
    total_degree: u16,
    pinned: bool,
    dimmed: bool,
    is_selected: bool,
    is_hovered: bool,
    is_active_editor: bool,
    is_neighbor: bool,
}

struct PaintedCardNode {
    id: NodeId,
    bounds: Bounds<Pixels>,
    label: SharedString,
    file_name: SharedString,
    sublabel: SharedString,
    extension: SharedString,
    badge: SharedString,
    degree_in: u16,
    degree_out: u16,
    pinned: bool,
    dimmed: bool,
    is_selected: bool,
    is_hovered: bool,
}

struct PaintedEdge {
    from: Point<Pixels>,
    to: Point<Pixels>,
    kind: EdgeKind,
    highlighted: bool,
    outgoing: bool,
    dimmed: bool,
}

struct PaintedMinimap {
    info: MinimapInfo,
    clusters: Vec<Bounds<Pixels>>,
    nodes: Vec<(Bounds<Pixels>, bool, bool)>,
    viewport_rect: Bounds<Pixels>,
}

struct PaintState {
    view: Entity<GridBoxView>,
    is_web: bool,
    presentation: GridBoxPresentation,
    camera_pan: Vec2,
    camera_zoom: f32,
    active_pulse: f32,
    clusters: Vec<PaintedCluster>,
    edges: Vec<PaintedEdge>,
    web_nodes: Vec<PaintedWebNode>,
    card_nodes: Vec<PaintedCardNode>,
    node_labels: HashMap<NodeId, ShapedLine>,
    node_sublabels: HashMap<NodeId, ShapedLine>,
    node_badges: HashMap<NodeId, ShapedLine>,
    cluster_labels: Vec<(Point<Pixels>, ShapedLine)>,
    minimap: Option<PaintedMinimap>,
}

fn paint(bounds: Bounds<Pixels>, state: PaintState, window: &mut Window, cx: &mut App) {
    let theme = cx.theme();
    let colors = theme.colors();
    let status = theme.status();
    let is_dark = theme.appearance() == Appearance::Dark;

    let canvas_bg = if state.presentation == GridBoxPresentation::Sidebar {
        colors.panel_background
    } else {
        colors.editor_background
    };
    let grid_line_color = if is_dark {
        colors.border_variant.opacity(if state.is_web { 0.14 } else { 0.30 })
    } else {
        colors.border_variant.opacity(if state.is_web { 0.18 } else { 0.42 })
    };
    let cluster_fill = colors.surface_background.opacity(0.68);
    let cluster_border = colors.border_variant;
    let node_fill = colors.elevated_surface_background;
    let node_fill_dimmed = colors.surface_background.opacity(0.45);
    let node_border = colors.border;
    let selected_border = colors.text_accent;
    let hovered_border = colors.border_focused;
    let import_edge = colors.text_muted.opacity(0.32);
    let dir_edge = colors.border.opacity(if is_dark { 0.34 } else { 0.42 });
    let import_edge_out = colors.text_accent;
    let import_edge_in = status.info;
    let co_change_edge = status.warning.opacity(0.30);
    let co_change_edge_hl = status.warning.opacity(0.88);
    let pinned_dot_color = colors.text_accent;
    let text_accent = colors.text_accent;
    let label_pill_bg = canvas_bg.opacity(0.86);
    let minimap_bg = colors.elevated_surface_background.opacity(0.92);
    let minimap_border = colors.border;
    let minimap_cluster = colors.border_variant.opacity(0.5);
    let minimap_node = colors.text_muted.opacity(0.75);
    let minimap_viewport_fill = colors.text_accent.opacity(0.14);

    window.paint_layer(bounds, |window| {
        window.paint_quad(fill(bounds, canvas_bg));
        paint_blueprint_grid(
            window,
            bounds,
            state.camera_pan,
            state.camera_zoom,
            grid_line_color,
        );

        if state.is_web {
            paint_obsidian_web(
                window,
                cx,
                &state,
                node_fill,
                canvas_bg,
                import_edge,
                dir_edge,
                import_edge_out,
                import_edge_in,
                co_change_edge,
                co_change_edge_hl,
                text_accent,
                label_pill_bg,
                node_border,
                is_dark,
            );
        } else {
            paint_structured_grid(
                window,
                cx,
                &state,
                cluster_fill,
                cluster_border,
                node_fill,
                node_fill_dimmed,
                node_border,
                selected_border,
                hovered_border,
                import_edge,
                import_edge_out,
                import_edge_in,
                co_change_edge,
                co_change_edge_hl,
                pinned_dot_color,
                is_dark,
            );
        }

        if let Some(minimap) = &state.minimap {
            window.paint_quad(
                fill(minimap.info.bounds, minimap_bg)
                    .corner_radii(px(8.0))
                    .border_widths(px(1.0))
                    .border_color(minimap_border),
            );
            for rect in &minimap.clusters {
                window.paint_quad(fill(*rect, minimap_cluster).corner_radii(px(2.0)));
            }
            for (rect, is_selected, is_active) in &minimap.nodes {
                let color = if *is_active || *is_selected {
                    text_accent
                } else {
                    minimap_node
                };
                window.paint_quad(fill(*rect, color).corner_radii(px(2.0)));
            }
            window.paint_quad(
                fill(minimap.viewport_rect, minimap_viewport_fill)
                    .corner_radii(px(2.0))
                    .border_widths(px(1.25))
                    .border_color(text_accent),
            );
        }
    });

    register_mouse_handlers(bounds, &state.view, window);
}

#[allow(clippy::too_many_arguments)]
fn paint_obsidian_web(
    window: &mut Window,
    cx: &mut App,
    state: &PaintState,
    node_surface: Hsla,
    canvas_bg: Hsla,
    import_edge: Hsla,
    dir_edge: Hsla,
    import_edge_out: Hsla,
    import_edge_in: Hsla,
    co_change_edge: Hsla,
    co_change_edge_hl: Hsla,
    text_accent: Hsla,
    label_pill_bg: Hsla,
    node_border: Hsla,
    is_dark: bool,
) {
    // 1. Batched silky web threads from file to file (non-highlighted first, highlighted on top).
    let mut dir_dim = PathBuilder::stroke(px(0.75));
    let mut dir_norm = PathBuilder::stroke(px(0.9));
    let mut imp_dim = PathBuilder::stroke(px(0.8));
    let mut imp_norm = PathBuilder::stroke(px(1.15));
    let mut co_dim = PathBuilder::stroke(px(0.75));
    let mut co_norm = PathBuilder::stroke(px(1.0));
    let mut dir_hl = PathBuilder::stroke(px(1.35));
    let mut imp_hl_out = PathBuilder::stroke(px(2.0));
    let mut imp_hl_in = PathBuilder::stroke(px(2.0));
    let mut co_hl = PathBuilder::stroke(px(1.7));

    let mut counts = [0usize; 10];
    for edge in &state.edges {
        let (builder, slot) = match edge.kind {
            EdgeKind::DirectoryLink => {
                if edge.highlighted {
                    (&mut dir_hl, 6)
                } else if edge.dimmed {
                    (&mut dir_dim, 0)
                } else {
                    (&mut dir_norm, 1)
                }
            }
            EdgeKind::Import => {
                if edge.highlighted {
                    if edge.outgoing {
                        (&mut imp_hl_out, 7)
                    } else {
                        (&mut imp_hl_in, 8)
                    }
                } else if edge.dimmed {
                    (&mut imp_dim, 2)
                } else {
                    (&mut imp_norm, 3)
                }
            }
            EdgeKind::GitCoChange { .. } => {
                if edge.highlighted {
                    (&mut co_hl, 9)
                } else if edge.dimmed {
                    (&mut co_dim, 4)
                } else {
                    (&mut co_norm, 5)
                }
            }
        };
        builder.move_to(edge.from);
        builder.line_to(edge.to);
        counts[slot] += 1;
    }

    let batches = [
        (dir_dim, counts[0], dir_edge.opacity(0.09)),
        (dir_norm, counts[1], dir_edge.opacity(0.42)),
        (imp_dim, counts[2], import_edge.opacity(0.11)),
        (imp_norm, counts[3], import_edge.opacity(0.64)),
        (co_dim, counts[4], co_change_edge.opacity(0.09)),
        (co_norm, counts[5], co_change_edge),
        (dir_hl, counts[6], import_edge_out.opacity(0.55)),
        (imp_hl_out, counts[7], import_edge_out.opacity(0.94)),
        (imp_hl_in, counts[8], import_edge_in.opacity(0.90)),
        (co_hl, counts[9], co_change_edge_hl),
    ];
    for (builder, count, color) in batches {
        if count > 0
            && let Ok(built) = builder.build()
        {
            window.paint_path(built, color);
        }
    }

    // 2. Crisp SVG language/file-type icon medallions (never plain dots!).
    let pulse = state.active_pulse;
    let medallion_bg = if is_dark {
        node_surface.opacity(0.94)
    } else {
        node_surface.opacity(0.98)
    };
    let dimmed_medallion_bg = canvas_bg.opacity(0.84);

    for node in &state.web_nodes {
        let visual = file_visuals::resolve_file_visual(
            node.file_name.as_ref(),
            node.extension.as_ref(),
            is_dark,
        );
        let lang_color = visual.color;
        let r = node.radius;

        // Ambient halo for active editor file, hovered/selected nodes, or major hubs.
        if node.is_active_editor {
            let outer_r = r * (1.72 + 0.36 * pulse);
            let outer_bounds =
                Bounds::centered_at(node.center, size(px(outer_r * 2.0), px(outer_r * 2.0)));
            window.paint_quad(
                fill(outer_bounds, text_accent.opacity(0.12 + 0.10 * pulse))
                    .corner_radii(px(outer_r)),
            );
            let inner_r = r * 1.28;
            let inner_bounds =
                Bounds::centered_at(node.center, size(px(inner_r * 2.0), px(inner_r * 2.0)));
            window.paint_quad(
                fill(inner_bounds, text_accent.opacity(0.24)).corner_radii(px(inner_r)),
            );
        } else if node.is_hovered || node.is_selected {
            let glow_r = r * 1.52;
            let glow_bounds =
                Bounds::centered_at(node.center, size(px(glow_r * 2.0), px(glow_r * 2.0)));
            window.paint_quad(
                fill(glow_bounds, lang_color.opacity(0.24)).corner_radii(px(glow_r)),
            );
        } else if !node.dimmed && node.total_degree >= 5 {
            let halo_r = r * 1.32;
            let halo_bounds =
                Bounds::centered_at(node.center, size(px(halo_r * 2.0), px(halo_r * 2.0)));
            window.paint_quad(fill(halo_bounds, lang_color.opacity(0.12)).corner_radii(px(halo_r)));
        }

        // Circular medallion shell with crisp language-tinted ring.
        let circle_bounds = Bounds::centered_at(node.center, size(px(r * 2.0), px(r * 2.0)));
        let (shell_bg, ring_color, ring_width) = if node.is_active_editor {
            (medallion_bg, text_accent, 2.0)
        } else if node.is_hovered || node.is_selected {
            (medallion_bg, text_accent, 1.75)
        } else if node.pinned && !node.dimmed {
            (medallion_bg, text_accent.opacity(0.85), 1.6)
        } else if node.dimmed {
            (dimmed_medallion_bg, lang_color.opacity(0.24), 1.0)
        } else {
            (medallion_bg, lang_color.opacity(0.62), 1.25)
        };

        window.paint_quad(
            fill(circle_bounds, shell_bg)
                .corner_radii(px(r))
                .border_widths(px(ring_width))
                .border_color(ring_color),
        );

        // Centered SVG language / media / document icon (quantized to even px to avoid GPU atlas thrashing).
        let icon_px = ((r * 1.24 / 2.0).round() * 2.0).clamp(10.0, 22.0);
        let icon_bounds = Bounds::centered_at(node.center, size(px(icon_px), px(icon_px)));
        let icon_tint = if node.dimmed {
            lang_color.opacity(0.32)
        } else if node.is_active_editor || node.is_hovered || node.is_selected {
            lang_color
        } else {
            lang_color.opacity(0.95)
        };
        window
            .paint_svg(
                icon_bounds,
                SharedString::from(visual.svg_path),
                None,
                TransformationMatrix::unit(),
                icon_tint,
                cx,
            )
            .log_err();

        // Centered Obsidian-style filename label right under the icon medallion.
        if let Some(label) = state.node_labels.get(&node.id) {
            let label_x = node.center.x - label.width * 0.5;
            let label_y = node.center.y + px(r + 4.5);
            if node.is_hovered || node.is_selected || node.is_active_editor {
                let pill_bounds = Bounds::new(
                    point(label_x - px(5.0), label_y - px(1.5)),
                    size(label.width + px(10.0), px(15.5)),
                );
                window.paint_quad(
                    fill(pill_bounds, label_pill_bg)
                        .corner_radii(px(4.0))
                        .border_widths(px(1.0))
                        .border_color(if node.is_active_editor || node.is_hovered {
                            text_accent.opacity(0.48)
                        } else {
                            node_border.opacity(0.5)
                        }),
                );
            }
            label
                .paint(
                    point(label_x, label_y),
                    px(13.0),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .log_err();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_structured_grid(
    window: &mut Window,
    cx: &mut App,
    state: &PaintState,
    cluster_fill: Hsla,
    cluster_border: Hsla,
    node_fill: Hsla,
    node_fill_dimmed: Hsla,
    node_border: Hsla,
    selected_border: Hsla,
    hovered_border: Hsla,
    import_edge: Hsla,
    import_edge_out: Hsla,
    import_edge_in: Hsla,
    co_change_edge: Hsla,
    co_change_edge_hl: Hsla,
    pinned_dot_color: Hsla,
    is_dark: bool,
) {
    for cluster in &state.clusters {
        window.paint_quad(
            fill(cluster.bounds, cluster_fill)
                .corner_radii(px(CLUSTER_RADIUS))
                .border_widths(px(1.0))
                .border_color(cluster_border),
        );
    }

    for (origin, shaped) in &state.cluster_labels {
        shaped
            .paint(
                point(origin.x + px(12.0), origin.y + px(8.0)),
                px(14.0),
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .log_err();
    }

    for pass in [false, true] {
        for edge in &state.edges {
            if edge.highlighted != pass {
                continue;
            }
            let (color, thickness) = match edge.kind {
                EdgeKind::Import => {
                    if edge.highlighted {
                        let c = if edge.outgoing {
                            import_edge_out
                        } else {
                            import_edge_in
                        };
                        (c, EDGE_HIGHLIGHT_THICKNESS)
                    } else if edge.dimmed {
                        (import_edge.opacity(0.08), 1.0)
                    } else {
                        (import_edge, EDGE_NORMAL_THICKNESS)
                    }
                }
                EdgeKind::DirectoryLink => continue,
                EdgeKind::GitCoChange { .. } => {
                    if edge.highlighted {
                        (co_change_edge_hl, EDGE_HIGHLIGHT_THICKNESS)
                    } else if edge.dimmed {
                        (co_change_edge.opacity(0.08), 1.0)
                    } else {
                        (co_change_edge, EDGE_NORMAL_THICKNESS)
                    }
                }
            };
            paint_curved_edge(
                window,
                edge.from,
                edge.to,
                color,
                thickness,
                matches!(edge.kind, EdgeKind::Import) && edge.highlighted,
            );
        }
    }

    for node in &state.card_nodes {
        if node.is_selected {
            let glow = node.bounds.dilate(px(3.0));
            window.paint_quad(
                fill(glow, selected_border.opacity(0.16)).corner_radii(px(NODE_RADIUS + 2.5)),
            );
        }

        let bg = if node.dimmed {
            node_fill_dimmed
        } else {
            node_fill
        };
        let (border, border_width) = if node.is_selected {
            (selected_border, 1.75)
        } else if node.is_hovered {
            (hovered_border, 1.5)
        } else if node.dimmed {
            (node_border.opacity(0.38), 1.0)
        } else {
            (node_border, 1.0)
        };

        window.paint_quad(
            fill(node.bounds, bg)
                .corner_radii(px(NODE_RADIUS))
                .border_widths(px(border_width))
                .border_color(border),
        );

        let visual = file_visuals::resolve_file_visual(
            node.file_name.as_ref(),
            node.extension.as_ref(),
            is_dark,
        );
        let stripe_alpha = if node.dimmed {
            visual.color.opacity(0.32)
        } else {
            visual.color
        };
        let stripe_bounds = Bounds::new(
            point(node.bounds.origin.x + px(2.0), node.bounds.origin.y + px(5.0)),
            size(
                px(ACCENT_BAR_WIDTH * state.camera_zoom.clamp(0.65, 1.2)),
                (node.bounds.size.height - px(10.0)).max(px(2.0)),
            ),
        );
        window.paint_quad(fill(stripe_bounds, stripe_alpha).corner_radii(px(2.0)));

        let card_icon_px = ((14.0 * state.camera_zoom / 2.0).round() * 2.0).clamp(10.0, 18.0);
        let card_icon_center = point(
            node.bounds.origin.x + px(14.0 * state.camera_zoom.clamp(0.7, 1.25)),
            node.bounds.origin.y + node.bounds.size.height * 0.5,
        );
        let card_icon_bounds =
            Bounds::centered_at(card_icon_center, size(px(card_icon_px), px(card_icon_px)));
        window
            .paint_svg(
                card_icon_bounds,
                SharedString::from(visual.svg_path),
                None,
                TransformationMatrix::unit(),
                stripe_alpha,
                cx,
            )
            .log_err();

        if node.pinned {
            let dot_size = px((6.0 * state.camera_zoom).clamp(4.0, 7.5));
            let dot_bounds = Bounds::new(
                point(
                    node.bounds.origin.x + node.bounds.size.width - dot_size - px(6.0),
                    node.bounds.origin.y + px(6.0),
                ),
                size(dot_size, dot_size),
            );
            window.paint_quad(fill(dot_bounds, pinned_dot_color).corner_radii(px(4.0)));
        } else if let Some(badge) = state.node_badges.get(&node.id) {
            let badge_x = node.bounds.origin.x + node.bounds.size.width
                - badge.width
                - px(7.0 * state.camera_zoom.clamp(0.7, 1.2));
            if badge_x > node.bounds.origin.x + px(54.0 * state.camera_zoom) {
                badge
                    .paint(
                        point(badge_x, node.bounds.origin.y + px(7.0 * state.camera_zoom)),
                        px(10.0 * state.camera_zoom),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    )
                    .log_err();
            }
        }

        let text_left = node.bounds.origin.x + px(26.0 * state.camera_zoom.clamp(0.68, 1.25));
        if let Some(label) = state.node_labels.get(&node.id) {
            let y_offset = if state.node_sublabels.contains_key(&node.id) {
                px(9.0 * state.camera_zoom)
            } else {
                (node.bounds.size.height - px(14.0 * state.camera_zoom.clamp(0.7, 1.1))) * 0.5
            };
            label
                .paint(
                    point(text_left, node.bounds.origin.y + y_offset),
                    px(14.0 * state.camera_zoom),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .log_err();
        }
        if let Some(sublabel) = state.node_sublabels.get(&node.id) {
            sublabel
                .paint(
                    point(text_left, node.bounds.origin.y + px(29.0 * state.camera_zoom)),
                    px(11.0 * state.camera_zoom),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                )
                .log_err();
        }
    }
}

fn paint_blueprint_grid(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    pan: Vec2,
    zoom: f32,
    color: Hsla,
) {
    let mut spacing = 52.0 * zoom;
    while spacing < 38.0 {
        spacing *= 2.0;
    }
    while spacing > 96.0 {
        spacing *= 0.5;
    }

    let origin_x = f32::from(bounds.origin.x);
    let origin_y = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);

    let offset_x = (width * 0.5 - pan.x * zoom).rem_euclid(spacing);
    let offset_y = (height * 0.5 - pan.y * zoom).rem_euclid(spacing);

    let mut x = origin_x + offset_x;
    let end_x = origin_x + width;
    while x < end_x {
        window.paint_quad(fill(
            Bounds::new(
                point(px(x), bounds.origin.y),
                size(px(1.0), bounds.size.height),
            ),
            color,
        ));
        x += spacing;
    }

    let mut y = origin_y + offset_y;
    let end_y = origin_y + height;
    while y < end_y {
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.origin.x, px(y)),
                size(bounds.size.width, px(1.0)),
            ),
            color,
        ));
        y += spacing;
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_minimap(
    bounds: Bounds<Pixels>,
    viewport: Vec2,
    camera: crate::Camera2D,
    is_web: bool,
    positions: &HashMap<NodeId, Vec2>,
    clusters: &[crate::layout::ClusterBounds],
    selected: &HashSet<NodeId>,
    active_editor_node: Option<NodeId>,
) -> Option<PaintedMinimap> {
    if positions.is_empty() || viewport.x < 440.0 || viewport.y < 260.0 {
        return None;
    }

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for pos in positions.values() {
        min_x = min_x.min(pos.x);
        min_y = min_y.min(pos.y);
        if is_web {
            max_x = max_x.max(pos.x);
            max_y = max_y.max(pos.y);
        } else {
            max_x = max_x.max(pos.x + NODE_SIZE.x);
            max_y = max_y.max(pos.y + NODE_SIZE.y);
        }
    }
    for cluster in clusters {
        min_x = min_x.min(cluster.origin.x);
        min_y = min_y.min(cluster.origin.y);
        max_x = max_x.max(cluster.origin.x + cluster.size.x);
        max_y = max_y.max(cluster.origin.y + cluster.size.y);
    }
    if !min_x.is_finite() {
        return None;
    }

    let pad = if is_web { 32.0 } else { 40.0 };
    let world_min = Vec2::new(min_x - pad, min_y - pad);
    let world_max = Vec2::new(max_x + pad, max_y + pad);
    let world_w = (world_max.x - world_min.x).max(1.0);
    let world_h = (world_max.y - world_min.y).max(1.0);

    let map_bounds = Bounds::new(
        point(
            bounds.origin.x + bounds.size.width - px(MINIMAP_WIDTH + MINIMAP_MARGIN),
            bounds.origin.y + bounds.size.height - px(MINIMAP_HEIGHT + MINIMAP_MARGIN),
        ),
        size(px(MINIMAP_WIDTH), px(MINIMAP_HEIGHT)),
    );
    let inner_w = MINIMAP_WIDTH - MINIMAP_PADDING * 2.0;
    let inner_h = MINIMAP_HEIGHT - MINIMAP_PADDING * 2.0;
    let scale = (inner_w / world_w).min(inner_h / world_h);
    let content_w = world_w * scale;
    let content_h = world_h * scale;
    let offset_x = f32::from(map_bounds.origin.x) + (MINIMAP_WIDTH - content_w) * 0.5;
    let offset_y = f32::from(map_bounds.origin.y) + (MINIMAP_HEIGHT - content_h) * 0.5;

    let map_point = |world: Vec2| -> Point<Pixels> {
        point(
            px(offset_x + (world.x - world_min.x) * scale),
            px(offset_y + (world.y - world_min.y) * scale),
        )
    };

    let mini_clusters = clusters
        .iter()
        .map(|cluster| {
            let p = map_point(cluster.origin);
            Bounds::new(
                p,
                size(
                    px((cluster.size.x * scale).max(2.0)),
                    px((cluster.size.y * scale).max(2.0)),
                ),
            )
        })
        .collect();

    let mini_nodes = positions
        .iter()
        .map(|(id, &pos)| {
            let p = map_point(pos);
            let rect = if is_web {
                Bounds::centered_at(p, size(px(3.2), px(3.2)))
            } else {
                Bounds::new(
                    p,
                    size(
                        px((NODE_SIZE.x * scale).max(2.5)),
                        px((NODE_SIZE.y * scale).max(2.0)),
                    ),
                )
            };
            (rect, selected.contains(id), active_editor_node == Some(*id))
        })
        .collect();

    let view_top_left = camera.screen_to_world(Vec2::ZERO, viewport);
    let view_bottom_right = camera.screen_to_world(viewport, viewport);
    let raw_vp = Bounds::from_corners(map_point(view_top_left), map_point(view_bottom_right));
    let clamped_left = raw_vp.origin.x.max(map_bounds.origin.x + px(2.0));
    let clamped_top = raw_vp.origin.y.max(map_bounds.origin.y + px(2.0));
    let clamped_right = (raw_vp.origin.x + raw_vp.size.width)
        .min(map_bounds.origin.x + map_bounds.size.width - px(2.0));
    let clamped_bottom = (raw_vp.origin.y + raw_vp.size.height)
        .min(map_bounds.origin.y + map_bounds.size.height - px(2.0));
    let viewport_rect = Bounds::new(
        point(clamped_left, clamped_top),
        size(
            (clamped_right - clamped_left).max(px(8.0)),
            (clamped_bottom - clamped_top).max(px(6.0)),
        ),
    );

    Some(PaintedMinimap {
        info: MinimapInfo {
            bounds: map_bounds,
            content_origin: Vec2::new(offset_x, offset_y),
            world_min,
            scale,
        },
        clusters: mini_clusters,
        nodes: mini_nodes,
        viewport_rect,
    })
}

fn port_points(from: Bounds<Pixels>, to: Bounds<Pixels>) -> (Point<Pixels>, Point<Pixels>) {
    let from_center = from.center();
    let to_center = to.center();
    let dx = f32::from(to_center.x - from_center.x);
    let dy = f32::from(to_center.y - from_center.y);

    if dx.abs() >= dy.abs() {
        if dx >= 0.0 {
            (
                point(from.right(), from_center.y),
                point(to.left(), to_center.y),
            )
        } else {
            (
                point(from.left(), from_center.y),
                point(to.right(), to_center.y),
            )
        }
    } else if dy >= 0.0 {
        (
            point(from_center.x, from.bottom()),
            point(to_center.x, to.top()),
        )
    } else {
        (
            point(from_center.x, from.top()),
            point(to_center.x, to.bottom()),
        )
    }
}

fn paint_curved_edge(
    window: &mut Window,
    from: Point<Pixels>,
    to: Point<Pixels>,
    color: Hsla,
    thickness: f32,
    draw_arrow: bool,
) {
    let fx = f32::from(from.x);
    let fy = f32::from(from.y);
    let tx = f32::from(to.x);
    let ty = f32::from(to.y);
    let dx = tx - fx;
    let dy = ty - fy;

    let (ctrl_a, ctrl_b) = if dx.abs() >= dy.abs() {
        let handle = (dx.abs() * 0.42).clamp(24.0, 120.0);
        let sign = if dx >= 0.0 { 1.0 } else { -1.0 };
        (
            point(px(fx + handle * sign), px(fy)),
            point(px(tx - handle * sign), px(ty)),
        )
    } else {
        let handle = (dy.abs() * 0.42).clamp(24.0, 120.0);
        let sign = if dy >= 0.0 { 1.0 } else { -1.0 };
        (
            point(px(fx), px(fy + handle * sign)),
            point(px(tx), px(ty - handle * sign)),
        )
    };

    let mut path = PathBuilder::stroke(px(thickness));
    path.move_to(from);
    path.cubic_bezier_to(to, ctrl_a, ctrl_b);
    if let Ok(built) = path.build() {
        window.paint_path(built, color);
    }

    if draw_arrow {
        let tangent_x = tx - f32::from(ctrl_b.x);
        let tangent_y = ty - f32::from(ctrl_b.y);
        let len = (tangent_x * tangent_x + tangent_y * tangent_y)
            .sqrt()
            .max(1.0);
        let ux = tangent_x / len;
        let uy = tangent_y / len;
        let arrow_len = 6.5_f32;
        let arrow_half = 3.2_f32;
        let base_x = tx - ux * arrow_len;
        let base_y = ty - uy * arrow_len;
        let left = point(px(base_x - uy * arrow_half), px(base_y + ux * arrow_half));
        let right = point(px(base_x + uy * arrow_half), px(base_y - ux * arrow_half));

        let mut head = PathBuilder::fill();
        head.move_to(to);
        head.line_to(left);
        head.line_to(right);
        head.line_to(to);
        if let Ok(built) = head.build() {
            window.paint_path(built, color);
        }
    }
}

fn register_mouse_handlers(bounds: Bounds<Pixels>, view: &Entity<GridBoxView>, window: &mut Window) {
    let down_view = view.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !bounds.contains(&event.position) {
            return;
        }
        let (button, position) = (event.button, event.position);
        let (shift, click_count) = (event.modifiers.shift, event.click_count);
        down_view.update(cx, |view, cx| {
            view.mouse_down(bounds, button, position, shift, click_count, window, cx);
        });
        cx.stop_propagation();
    });

    let move_view = view.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let (position, pressed_button) = (event.position, event.pressed_button);
        move_view.update(cx, |view, cx| {
            view.mouse_move(bounds, position, pressed_button, cx);
        });
    });

    let up_view = view.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let position = event.position;
        up_view.update(cx, |view, cx| {
            view.mouse_up(bounds, position, window, cx);
        });
    });

    let wheel_view = view.clone();
    window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
        if phase != DispatchPhase::Bubble || !bounds.contains(&event.position) {
            return;
        }
        let delta_y = match event.delta {
            ScrollDelta::Lines(lines) => lines.y * 24.0,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y),
        };
        let position = event.position;
        let line_height = f32::from(window.line_height());
        let normalized = if delta_y.abs() > 0.001 {
            delta_y / line_height.max(12.0)
        } else {
            0.0
        };
        wheel_view.update(cx, |view, cx| {
            view.scroll_wheel(bounds, position, normalized, cx);
        });
        cx.stop_propagation();
    });
}

fn shape_text(
    window: &Window,
    text: &str,
    font_size: f32,
    font: &Font,
    color: Hsla,
) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::from(text.to_string()), px(font_size), &[run], None)
}

fn short_lang_badge(ext: &str) -> &'static str {
    match ext {
        "rs" => "RS",
        "ts" | "mts" | "cts" => "TS",
        "tsx" => "TSX",
        "js" | "mjs" | "cjs" => "JS",
        "jsx" => "JSX",
        "py" | "pyi" => "PY",
        "rb" => "RB",
        "cpp" | "cc" | "cxx" => "C++",
        "hpp" | "hh" | "hxx" => "HPP",
        "c" => "C",
        "h" => "H",
        "cs" | "csx" => "C#",
        "go" => "GO",
        "java" => "JAVA",
        "kt" | "kts" => "KT",
        "swift" => "SWFT",
        "php" => "PHP",
        "lua" | "luau" => "LUA",
        "zig" => "ZIG",
        "sql" | "sqlite" => "SQL",
        "svelte" => "SV",
        "vue" => "VUE",
        "html" | "htm" => "HTML",
        "css" => "CSS",
        "scss" | "sass" => "SCSS",
        "md" | "mdx" => "MD",
        "txt" => "TXT",
        "pdf" => "PDF",
        "doc" | "docx" => "DOCX",
        "xls" | "xlsx" => "XLSX",
        "csv" => "CSV",
        "ppt" | "pptx" => "PPTX",
        "json" | "jsonc" => "JSON",
        "yaml" | "yml" => "YAML",
        "toml" => "TOML",
        "xml" => "XML",
        "svg" => "SVG",
        "png" => "PNG",
        "jpg" | "jpeg" => "JPG",
        "webp" => "WEBP",
        "gif" => "GIF",
        "mp3" | "wav" | "ogg" | "flac" => "AUDIO",
        "mp4" | "mov" | "mkv" | "webm" => "VIDEO",
        "zip" | "tar" | "gz" | "7z" => "ZIP",
        "wasm" => "WASM",
        _ => "",
    }
}

fn rects_intersect(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    a.origin.x <= b.origin.x + b.size.width
        && a.origin.x + a.size.width >= b.origin.x
        && a.origin.y <= b.origin.y + b.size.height
        && a.origin.y + a.size.height >= b.origin.y
}

fn truncate_right(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let prefix: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{prefix}…")
}

fn truncate_left(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_string();
    }
    let skip = count.saturating_sub(max_chars.saturating_sub(1));
    let suffix: String = text.chars().skip(skip).collect();
    format!("…{suffix}")
}
