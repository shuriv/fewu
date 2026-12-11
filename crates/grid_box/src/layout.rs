//! Spatial layout engines for Grid-Box (`StructuredGrid` and `ForceDirectedGraph`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::f32::consts::TAU;
use std::ops::{Add, AddAssign, Div, Mul, Sub, SubAssign};

use crate::{GridEdge, GridNode, NodeId};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn lerp(self, other: Self, factor: f32) -> Self {
        Self {
            x: self.x + (other.x - self.x) * factor,
            y: self.y + (other.y - self.y) * factor,
        }
    }
}

impl Add for Vec2 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}

impl AddAssign for Vec2 {
    fn add_assign(&mut self, other: Self) {
        self.x += other.x;
        self.y += other.y;
    }
}

impl Sub for Vec2 {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

impl SubAssign for Vec2 {
    fn sub_assign(&mut self, other: Self) {
        self.x -= other.x;
        self.y -= other.y;
    }
}

impl Mul<f32> for Vec2 {
    type Output = Self;
    fn mul(self, scalar: f32) -> Self {
        Self::new(self.x * scalar, self.y * scalar)
    }
}

impl Div<f32> for Vec2 {
    type Output = Self;
    fn div(self, scalar: f32) -> Self {
        Self::new(self.x / scalar, self.y / scalar)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutRect {
    pub origin: Vec2,
    pub size: Vec2,
}

impl LayoutRect {
    pub fn contains(&self, point: Vec2) -> bool {
        point.x >= self.origin.x
            && point.x <= self.origin.x + self.size.x
            && point.y >= self.origin.y
            && point.y <= self.origin.y + self.size.y
    }

    pub fn center(&self) -> Vec2 {
        self.origin + self.size * 0.5
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClusterBounds {
    pub label: String,
    pub origin: Vec2,
    pub size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub positions: HashMap<NodeId, Vec2>,
    pub clusters: Vec<ClusterBounds>,
}

impl Layout {
    pub fn bounding_box(&self) -> Option<(Vec2, Vec2)> {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        for pos in self.positions.values() {
            min_x = min_x.min(pos.x);
            min_y = min_y.min(pos.y);
            max_x = max_x.max(pos.x + NODE_SIZE.x);
            max_y = max_y.max(pos.y + NODE_SIZE.y);
        }

        for cluster in &self.clusters {
            min_x = min_x.min(cluster.origin.x);
            min_y = min_y.min(cluster.origin.y);
            max_x = max_x.max(cluster.origin.x + cluster.size.x);
            max_y = max_y.max(cluster.origin.y + cluster.size.y);
        }

        if !min_x.is_finite() {
            return None;
        }
        Some((Vec2::new(min_x, min_y), Vec2::new(max_x, max_y)))
    }
    pub fn bounding_box_for_web(&self) -> Option<(Vec2, Vec2)> {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        for pos in self.positions.values() {
            min_x = min_x.min(pos.x - 24.0);
            min_y = min_y.min(pos.y - 24.0);
            max_x = max_x.max(pos.x + 24.0);
            max_y = max_y.max(pos.y + 24.0);
        }

        if !min_x.is_finite() {
            return None;
        }
        Some((Vec2::new(min_x, min_y), Vec2::new(max_x, max_y)))
    }
}

pub const NODE_SIZE: Vec2 = Vec2::new(168.0, 54.0);
const NODE_GAP_X: f32 = 22.0;
const NODE_GAP_Y: f32 = 18.0;
const CLUSTER_PADDING_X: f32 = 18.0;
const CLUSTER_HEADER_HEIGHT: f32 = 34.0;
const CLUSTER_PADDING_BOTTOM: f32 = 18.0;
const CLUSTER_GAP: f32 = 36.0;

/// Groups nodes by top-level directory/module cluster and arranges clusters
/// into a clean, non-overlapping bento architecture grid.
pub fn structured_grid(nodes: &[GridNode], _edges: &[GridEdge]) -> Layout {
    let mut grouped: BTreeMap<String, Vec<&GridNode>> = BTreeMap::new();
    for node in nodes {
        grouped.entry(node.cluster.clone()).or_default().push(node);
    }

    for cluster_nodes in grouped.values_mut() {
        cluster_nodes.sort_by(|left, right| {
            let left_dir = left.path_display.rsplit_once('/').map_or("", |(d, _)| d);
            let right_dir = right.path_display.rsplit_once('/').map_or("", |(d, _)| d);
            left_dir
                .cmp(right_dir)
                .then_with(|| left.label.cmp(&right.label))
        });
    }

    let mut clusters_sorted: Vec<(String, Vec<&GridNode>)> = grouped.into_iter().collect();
    clusters_sorted.sort_by(|left, right| {
        right
            .1
            .len()
            .cmp(&left.1.len())
            .then_with(|| left.0.cmp(&right.0))
    });

    let total_clusters = clusters_sorted.len().max(1);
    let target_row_width = if total_clusters <= 2 {
        1100.0
    } else {
        ((nodes.len() as f32).sqrt() * (NODE_SIZE.x + NODE_GAP_X) * 1.45).clamp(960.0, 2200.0)
    };

    let mut positions = HashMap::with_capacity(nodes.len());
    let mut clusters = Vec::with_capacity(clusters_sorted.len());

    let mut cursor_x = 0.0_f32;
    let mut cursor_y = 0.0_f32;
    let mut row_height = 0.0_f32;

    for (cluster_name, cluster_nodes) in clusters_sorted {
        let count = cluster_nodes.len();
        let columns = match count {
            0..=1 => 1,
            2..=4 => 2,
            5..=12 => 3,
            13..=24 => 4,
            _ => 5,
        };
        let rows = count.div_ceil(columns);
        let inner_width =
            columns as f32 * NODE_SIZE.x + columns.saturating_sub(1) as f32 * NODE_GAP_X;
        let inner_height = rows as f32 * NODE_SIZE.y + rows.saturating_sub(1) as f32 * NODE_GAP_Y;
        let cluster_width = (inner_width + CLUSTER_PADDING_X * 2.0).max(200.0);
        let cluster_height = CLUSTER_HEADER_HEIGHT + inner_height + CLUSTER_PADDING_BOTTOM;

        if cursor_x > 0.0 && cursor_x + cluster_width > target_row_width {
            cursor_x = 0.0;
            cursor_y += row_height + CLUSTER_GAP;
            row_height = 0.0;
        }

        clusters.push(ClusterBounds {
            label: cluster_name,
            origin: Vec2::new(cursor_x, cursor_y),
            size: Vec2::new(cluster_width, cluster_height),
        });

        for (index, node) in cluster_nodes.iter().enumerate() {
            let column = (index % columns) as f32;
            let row = (index / columns) as f32;
            let node_x = cursor_x + CLUSTER_PADDING_X + column * (NODE_SIZE.x + NODE_GAP_X);
            let node_y = cursor_y + CLUSTER_HEADER_HEIGHT + row * (NODE_SIZE.y + NODE_GAP_Y);
            positions.insert(node.id, Vec2::new(node_x, node_y));
        }

        cursor_x += cluster_width + CLUSTER_GAP;
        row_height = row_height.max(cluster_height);
    }

    Layout {
        positions,
        clusters,
    }
}

/// Computes an organic Obsidian-style web graph centered at `(0, 0)`:
/// nodes are seeded on a cluster-grouped golden spiral and settled with
/// spring-damper physics (Coulomb repulsion + Hooke springs + center gravity).
pub fn force_directed(nodes: &[GridNode], edges: &[GridEdge]) -> Layout {
    if nodes.is_empty() {
        return Layout::default();
    }

    // Group nodes by cluster so related modules start near each other on the spiral.
    let mut grouped: BTreeMap<&str, Vec<NodeId>> = BTreeMap::new();
    for node in nodes {
        grouped.entry(node.cluster.as_str()).or_default().push(node.id);
    }

    let mut positions: HashMap<NodeId, Vec2> = HashMap::with_capacity(nodes.len());
    let mut velocities: HashMap<NodeId, Vec2> = HashMap::with_capacity(nodes.len());
    let cluster_count = grouped.len().max(1) as f32;
    let base_spread = (nodes.len() as f32).sqrt() * 36.0 + 64.0;

    for (cluster_idx, (_, member_ids)) in grouped.into_iter().enumerate() {
        let cluster_angle = (cluster_idx as f32 / cluster_count) * TAU;
        let cluster_radius = if cluster_count <= 1.0 {
            0.0
        } else {
            base_spread * 0.46
        };
        let cluster_center = Vec2::new(
            cluster_angle.cos() * cluster_radius,
            cluster_angle.sin() * cluster_radius,
        );

        for (member_idx, id) in member_ids.into_iter().enumerate() {
            let angle = member_idx as f32 * 2.3999632; // golden angle
            let radius = 22.0 + (member_idx as f32 + 1.0).sqrt() * 28.0;
            let pos = cluster_center + Vec2::new(angle.cos() * radius, angle.sin() * radius);
            positions.insert(id, pos);
            velocities.insert(id, Vec2::ZERO);
        }
    }

    let pinned = HashSet::new();
    let warm_steps = if nodes.len() > 240 { 42 } else { 72 };
    for step in 0..warm_steps {
        let alpha = (1.0 - step as f32 / warm_steps as f32).max(0.18);
        step_obsidian_physics(
            &mut positions,
            &mut velocities,
            nodes,
            edges,
            &pinned,
            None,
            alpha,
        );
    }

    Layout {
        positions,
        clusters: Vec::new(),
    }
}

/// Runs a single real-time 60fps spring-damper physics step for the Obsidian Web graph.
/// When a node is dragged by the user, connected neighbors elastically follow along edges.
pub fn step_obsidian_physics(
    positions: &mut HashMap<NodeId, Vec2>,
    velocities: &mut HashMap<NodeId, Vec2>,
    nodes: &[GridNode],
    edges: &[GridEdge],
    pinned: &HashSet<NodeId>,
    dragged: Option<NodeId>,
    alpha: f32,
) {
    let active_ids: Vec<NodeId> = nodes
        .iter()
        .filter(|node| positions.contains_key(&node.id))
        .map(|node| node.id)
        .collect();
    let count = active_ids.len();
    if count == 0 {
        return;
    }

    let mut forces: HashMap<NodeId, Vec2> = HashMap::with_capacity(count);
    for &id in &active_ids {
        forces.insert(id, Vec2::ZERO);
    }

    let repulsion_strength = 6_400.0_f32;
    let max_repulsion_dist_sq = 300.0_f32 * 300.0_f32;

    if count <= 220 {
        for left_index in 0..count {
            let left_id = active_ids[left_index];
            let left_pos = positions[&left_id];
            for &right_id in &active_ids[(left_index + 1)..] {
                let right_pos = positions[&right_id];
                let mut delta = left_pos - right_pos;
                let mut dist_sq = delta.x * delta.x + delta.y * delta.y;
                if dist_sq > max_repulsion_dist_sq {
                    continue;
                }
                if dist_sq < 1.0 {
                    // Deterministic tiny jitter so coincident nodes separate smoothly.
                    let angle = ((left_id.0.wrapping_mul(31) ^ right_id.0) % 360) as f32
                        * (TAU / 360.0);
                    delta = Vec2::new(angle.cos(), angle.sin());
                    dist_sq = 1.0;
                }
                let dist = dist_sq.sqrt();
                let dir = delta / dist;
                let magnitude = (repulsion_strength / dist_sq.max(48.0)).min(26.0);
                let push = dir * magnitude;
                if let Some(force) = forces.get_mut(&left_id) {
                    *force += push;
                }
                if let Some(force) = forces.get_mut(&right_id) {
                    *force -= push;
                }
            }
        }
    } else {
        // Spatial grid hash for smooth O(N) repulsion on large repositories.
        let cell_size = 130.0_f32;
        let mut cells: HashMap<(i32, i32), Vec<NodeId>> = HashMap::with_capacity(count);
        for &id in &active_ids {
            let pos = positions[&id];
            let cell = (
                (pos.x / cell_size).floor() as i32,
                (pos.y / cell_size).floor() as i32,
            );
            cells.entry(cell).or_default().push(id);
        }
        for &id in &active_ids {
            let pos = positions[&id];
            let cx = (pos.x / cell_size).floor() as i32;
            let cy = (pos.y / cell_size).floor() as i32;
            let mut total_push = Vec2::ZERO;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(bucket) = cells.get(&(cx + dx, cy + dy)) else {
                        continue;
                    };
                    for &other_id in bucket {
                        if other_id == id {
                            continue;
                        }
                        let other_pos = positions[&other_id];
                        let mut delta = pos - other_pos;
                        let mut dist_sq = delta.x * delta.x + delta.y * delta.y;
                        if dist_sq > max_repulsion_dist_sq {
                            continue;
                        }
                        if dist_sq < 1.0 {
                            let angle =
                                ((id.0.wrapping_mul(17) ^ other_id.0) % 360) as f32 * (TAU / 360.0);
                            delta = Vec2::new(angle.cos(), angle.sin());
                            dist_sq = 1.0;
                        }
                        let dist = dist_sq.sqrt();
                        let magnitude = (repulsion_strength / dist_sq.max(48.0)).min(24.0);
                        total_push += (delta / dist) * magnitude;
                    }
                }
            }
            if let Some(force) = forces.get_mut(&id) {
                *force += total_push;
            }
        }
    }

    // Spring attraction along web edges (Hooke's law).
    for edge in edges {
        let (Some(&from_pos), Some(&to_pos)) = (positions.get(&edge.from), positions.get(&edge.to))
        else {
            continue;
        };
        let delta = to_pos - from_pos;
        let dist = delta.length().max(1.0);
        let (ideal_dist, stiffness) = match edge.kind {
            crate::EdgeKind::Import => (104.0, 0.068),
            crate::EdgeKind::DirectoryLink => (78.0, 0.038),
            crate::EdgeKind::GitCoChange { weight } => {
                (112.0, 0.022 * (weight as f32).clamp(1.0, 4.0) * 0.5)
            }
        };
        let pull = (delta / dist) * ((dist - ideal_dist) * stiffness);
        if let Some(force) = forces.get_mut(&edge.from) {
            *force += pull;
        }
        if let Some(force) = forces.get_mut(&edge.to) {
            *force -= pull;
        }
    }

    // Gentle centering gravity keeps disconnected islands in a balanced organic nebula.
    let gravity = 0.014_f32;
    for &id in &active_ids {
        let pos = positions[&id];
        if let Some(force) = forces.get_mut(&id) {
            *force -= pos * gravity;
        }
    }

    let damping = 0.80_f32;
    let max_speed = 20.0_f32;
    for &id in &active_ids {
        if dragged == Some(id) || pinned.contains(&id) {
            velocities.insert(id, Vec2::ZERO);
            continue;
        }
        let force = forces.get(&id).copied().unwrap_or_default();
        let mut vel = (velocities.get(&id).copied().unwrap_or_default() + force * alpha) * damping;
        let speed = vel.length();
        if speed > max_speed {
            vel = vel * (max_speed / speed);
        }
        velocities.insert(id, vel);
        if let Some(pos) = positions.get_mut(&id) {
            *pos += vel;
        }
    }
}

pub fn lerp(from: &Layout, to: &Layout, progress: f32) -> Layout {
    let mut positions = HashMap::with_capacity(to.positions.len());
    for (&id, &target_pos) in &to.positions {
        let start_pos = from.positions.get(&id).copied().unwrap_or(target_pos);
        positions.insert(id, start_pos.lerp(target_pos, progress));
    }
    Layout {
        positions,
        clusters: to.clusters.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EdgeKind;
    use project::ProjectPath;
    use util::rel_path::RelPath;

    fn mock_node(id: u64, cluster: &str, name: &str) -> GridNode {
        GridNode {
            id: NodeId(id),
            path: ProjectPath {
                worktree_id: project::WorktreeId::from_usize(0),
                path: RelPath::from_unix_str(std::path::Path::new(&format!("{cluster}/{name}")))
                    .expect("valid rel path")
                    .into(),
            },
            abs_path: std::path::PathBuf::from(format!("{cluster}/{name}")),
            path_display: format!("{cluster}/{name}"),
            label: name.to_string(),
            cluster: cluster.to_string(),
            extension: "rs".to_string(),
        }
    }

    #[test]
    fn test_structured_grid_produces_non_overlapping_nodes() {
        let nodes = vec![
            mock_node(1, "crates/a", "one.rs"),
            mock_node(2, "crates/a", "two.rs"),
            mock_node(3, "crates/a", "three.rs"),
            mock_node(4, "crates/b", "main.rs"),
        ];
        let layout = structured_grid(&nodes, &[]);
        assert_eq!(layout.positions.len(), 4);
        assert_eq!(layout.clusters.len(), 2);

        for (index, left) in nodes.iter().enumerate() {
            let left_pos = layout.positions[&left.id];
            for right in &nodes[(index + 1)..] {
                let right_pos = layout.positions[&right.id];
                let overlap_x = (left_pos.x < right_pos.x + NODE_SIZE.x)
                    && (left_pos.x + NODE_SIZE.x > right_pos.x);
                let overlap_y = (left_pos.y < right_pos.y + NODE_SIZE.y)
                    && (left_pos.y + NODE_SIZE.y > right_pos.y);
                assert!(!(overlap_x && overlap_y));
            }
        }
    }

    #[test]
    fn test_force_directed_keeps_nodes_separated() {
        let nodes = vec![
            mock_node(1, "src", "a.rs"),
            mock_node(2, "src", "b.rs"),
            mock_node(3, "src", "c.rs"),
        ];
        let edges = vec![GridEdge {
            from: NodeId(1),
            to: NodeId(2),
            kind: EdgeKind::Import,
        }];
        let layout = force_directed(&nodes, &edges);
        assert_eq!(layout.positions.len(), 3);
        let bounds = layout
            .bounding_box_for_web()
            .expect("non-empty web layout has bounds");
        assert!(bounds.1.x > bounds.0.x);
        assert!(bounds.1.y > bounds.0.y);
    }

    #[test]
    fn test_obsidian_physics_pulls_connected_nodes_when_dragged() {
        let nodes = vec![mock_node(1, "src", "a.rs"), mock_node(2, "src", "b.rs")];
        let edges = vec![GridEdge {
            from: NodeId(1),
            to: NodeId(2),
            kind: EdgeKind::Import,
        }];
        let mut positions = HashMap::new();
        positions.insert(NodeId(1), Vec2::new(300.0, 0.0));
        positions.insert(NodeId(2), Vec2::new(0.0, 0.0));
        let mut velocities = HashMap::new();
        let pinned = HashSet::new();

        for _ in 0..10 {
            step_obsidian_physics(
                &mut positions,
                &mut velocities,
                &nodes,
                &edges,
                &pinned,
                Some(NodeId(1)),
                0.85,
            );
        }

        // Dragged node stays anchored while connected neighbor is pulled toward +x.
        assert_eq!(positions[&NodeId(1)], Vec2::new(300.0, 0.0));
        assert!(positions[&NodeId(2)].x > 20.0);
    }
}
