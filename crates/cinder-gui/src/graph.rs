use crate::app_state::{GraphNodePhysics, GuiState};
use crate::backend::BackendHandle;
use crate::icons::Icon;
use crate::theme::{
    badge, empty_state_block, ghost_button, input_frame, primary_button, secondary_button,
    CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Pos2, Stroke, Vec2};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

const MAX_GRAPH_NODES: usize = 1200;
const BH_THETA: f32 = 0.65;
const BH_MAX_DEPTH: usize = 24;
const GHOST_PREFIX: &str = "missing:";

#[derive(Clone)]
struct RenderNode {
    id: String,
    label: String,
    rel_path: Option<String>,
    is_ghost: bool,
    is_active: bool,
    degree: usize,
    tags: Vec<String>,
}

pub fn render_graph_view(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        ui.label("Loading knowledge graph...");
        return;
    };

    if snap.vault.notes.is_empty() {
        empty_state_block(
            ui,
            p,
            Icon::File,
            "No Markdown notes in workspace",
            "Create .md files with [[wikilinks]] and #tags, or open a Daily Note to grow your workspace graph.",
            Some("Open Today's Daily Note"),
        )
        .then(|| backend.open_daily_note());
        return;
    }

    let active_rel = state
        .active_tab_path
        .as_deref()
        .filter(|rel| {
            let l = rel.to_ascii_lowercase();
            l.ends_with(".md") || l.ends_with(".markdown")
        })
        .map(str::to_string);

    // Compute structural signature to refresh physics settling on vault edits / filter changes
    let total_links: usize = snap
        .vault
        .notes
        .iter()
        .map(|n| n.outgoing_links.len())
        .sum();
    let vault_sig = snap.vault.notes.len().wrapping_mul(131)
        ^ total_links.wrapping_mul(37)
        ^ usize::from(state.graph_state.scope_hops)
        ^ usize::from(state.graph_state.hide_orphans)
        ^ state
            .graph_state
            .selected_folder
            .as_ref()
            .map(|f| f.len().wrapping_mul(17))
            .unwrap_or(0);
    if state.graph_state.last_vault_sig != vault_sig {
        state.graph_state.last_vault_sig = vault_sig;
        state.graph_state.settled_steps = 0;
    }

    let folders: BTreeSet<String> = snap
        .vault
        .notes
        .iter()
        .filter_map(|n| n.rel_path.split('/').next().filter(|_| n.rel_path.contains('/')))
        .map(str::to_string)
        .collect();

    // Controls bar
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
        for (hops, label) in [(0u8, "Full Vault"), (1u8, "1-hop"), (2u8, "2-hop")] {
            let active = state.graph_state.scope_hops == hops;
            let clicked = if active {
                primary_button(ui, p, label).clicked()
            } else {
                secondary_button(ui, p, label).clicked()
            };
            if clicked {
                state.graph_state.scope_hops = hops;
                state.graph_state.settled_steps = 0;
            }
        }

        let orphans_clicked = if state.graph_state.hide_orphans {
            primary_button(ui, p, "Hide orphans").clicked()
        } else {
            secondary_button(ui, p, "Hide orphans").clicked()
        };
        if orphans_clicked {
            state.graph_state.hide_orphans = !state.graph_state.hide_orphans;
            state.graph_state.settled_steps = 0;
        }

        if !folders.is_empty() {
            let selected_label = state
                .graph_state
                .selected_folder
                .as_deref()
                .unwrap_or("All folders")
                .to_string();
            egui::ComboBox::from_id_salt("graph_folder_filter")
                .selected_text(selected_label)
                .width(120.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(state.graph_state.selected_folder.is_none(), "All folders")
                        .clicked()
                    {
                        state.graph_state.selected_folder = None;
                        state.graph_state.settled_steps = 0;
                    }
                    for folder in &folders {
                        let is_sel = state.graph_state.selected_folder.as_deref() == Some(folder.as_str());
                        if ui.selectable_label(is_sel, folder).clicked() {
                            state.graph_state.selected_folder = Some(folder.clone());
                            state.graph_state.settled_steps = 0;
                        }
                    }
                });
        }

        input_frame(p, false).show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.graph_state.filter_query)
                    .hint_text("Filter notes or #tag...")
                    .desired_width(140.0)
                    .frame(false),
            );
        });

        if let Some(tag) = state.graph_state.selected_tag.clone() {
            if ghost_button(
                ui,
                p,
                egui::RichText::new(format!("#{tag} ×"))
                    .small()
                    .color(p.accent_hot),
            )
            .on_hover_text("Clear #tag filter")
            .clicked()
            {
                state.graph_state.selected_tag = None;
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if secondary_button(ui, p, "Reset").clicked() {
                state.graph_state.zoom = 1.0;
                state.graph_state.pan = Vec2::ZERO;
                state.graph_state.nodes.clear();
                state.graph_state.settled_steps = 0;
            }
            if ghost_button(ui, p, "+").clicked() {
                state.graph_state.zoom = (state.graph_state.zoom * 1.18).clamp(0.35, 2.8);
            }
            ui.label(
                egui::RichText::new(format!("{:.0}%", state.graph_state.zoom * 100.0))
                    .small()
                    .color(p.muted),
            );
            if ghost_button(ui, p, "−").clicked() {
                state.graph_state.zoom = (state.graph_state.zoom / 1.18).clamp(0.35, 2.8);
            }
            if secondary_button(ui, p, "Daily Note").clicked() {
                backend.open_daily_note();
            }
        });
    });

    if !snap.vault.tag_counts.is_empty() {
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
            for (tag, count) in snap.vault.tag_counts.iter().take(8) {
                let active = state.graph_state.selected_tag.as_deref() == Some(tag.as_str());
                let lbl = egui::RichText::new(format!("#{tag} ({count})"))
                    .small()
                    .color(if active { p.accent_hot } else { p.muted });
                if ghost_button(ui, p, lbl).clicked() {
                    state.graph_state.selected_tag = if active { None } else { Some(tag.clone()) };
                }
            }
        });
    }
    ui.add_space(6.0);

    // Filter notes into graph node/edge topology
    let local_scope: Option<HashSet<String>> = if state.graph_state.scope_hops > 0 {
        active_rel
            .as_deref()
            .map(|rel| snap.vault.neighborhood_paths_hops(rel, state.graph_state.scope_hops))
    } else {
        None
    };

    let q_filter = state.graph_state.filter_query.trim().to_ascii_lowercase();
    let tag_filter = state
        .graph_state
        .selected_tag
        .as_deref()
        .or_else(|| q_filter.strip_prefix('#'))
        .map(harness_tools::vault::normalize_tag)
        .filter(|t| !t.is_empty());
    let folder_prefix = state
        .graph_state
        .selected_folder
        .as_ref()
        .map(|f| format!("{f}/"));

    let mut candidate_notes: Vec<&harness_tools::vault::VaultNote> = snap
        .vault
        .notes
        .iter()
        .filter(|n| {
            if let Some(ref scope) = local_scope {
                if !scope.contains(&n.rel_path) {
                    return false;
                }
            }
            if state.graph_state.hide_orphans
                && n.outgoing_links.is_empty()
                && n.backlinks.is_empty()
            {
                return false;
            }
            if let Some(ref prefix) = folder_prefix {
                if !n.rel_path.starts_with(prefix) {
                    return false;
                }
            }
            if let Some(ref tf) = tag_filter {
                if !n
                    .tags
                    .iter()
                    .any(|t| t == tf || t.starts_with(&format!("{tf}/")))
                {
                    return false;
                }
            }
            if !q_filter.is_empty() && !q_filter.starts_with('#') {
                let title_m = n.title.to_ascii_lowercase().contains(&q_filter);
                let path_m = n.rel_path.to_ascii_lowercase().contains(&q_filter);
                let tag_m = n.tags.iter().any(|t| t.contains(&q_filter));
                if !title_m && !path_m && !tag_m {
                    return false;
                }
            }
            true
        })
        .collect();

    candidate_notes.sort_by(|a, b| {
        let deg_a = a.outgoing_links.len() + a.backlinks.len();
        let deg_b = b.outgoing_links.len() + b.backlinks.len();
        deg_b.cmp(&deg_a).then_with(|| a.rel_path.cmp(&b.rel_path))
    });
    candidate_notes.truncate(MAX_GRAPH_NODES);

    let allowed_real: HashSet<String> = candidate_notes.iter().map(|n| n.rel_path.clone()).collect();
    let mut node_map: HashMap<String, RenderNode> = HashMap::new();
    let mut edges: Vec<(String, String)> = Vec::new();
    let mut edge_dedup: HashSet<(String, String)> = HashSet::new();

    for n in &candidate_notes {
        node_map.insert(
            n.rel_path.clone(),
            RenderNode {
                id: n.rel_path.clone(),
                label: n.title.clone(),
                rel_path: Some(n.rel_path.clone()),
                is_ghost: false,
                is_active: active_rel.as_deref() == Some(n.rel_path.as_str()),
                degree: 0,
                tags: n.tags.clone(),
            },
        );
    }

    for n in &candidate_notes {
        for link in &n.outgoing_links {
            if let Some(ref target_rel) = link.resolved_rel_path {
                if target_rel != &n.rel_path && allowed_real.contains(target_rel) {
                    let pair = (n.rel_path.clone(), target_rel.clone());
                    if edge_dedup.insert(pair.clone()) {
                        edges.push(pair);
                    }
                }
            } else if node_map.len() < MAX_GRAPH_NODES && !link.target_note.trim().is_empty() {
                let ghost_id = format!("{GHOST_PREFIX}{}", link.target_note.trim());
                node_map.entry(ghost_id.clone()).or_insert_with(|| RenderNode {
                    id: ghost_id.clone(),
                    label: link.target_note.trim().to_string(),
                    rel_path: None,
                    is_ghost: true,
                    is_active: false,
                    degree: 0,
                    tags: Vec::new(),
                });
                let pair = (n.rel_path.clone(), ghost_id);
                if edge_dedup.insert(pair.clone()) {
                    edges.push(pair);
                }
            }
        }
    }

    for (u, v) in &edges {
        if let Some(nu) = node_map.get_mut(u) {
            nu.degree += 1;
        }
        if let Some(nv) = node_map.get_mut(v) {
            nv.degree += 1;
        }
    }

    let mut nodes: Vec<RenderNode> = node_map.into_values().collect();
    nodes.sort_by(|a, b| a.id.cmp(&b.id));

    // Seed positions for new nodes and prune stale nodes
    let live_ids: HashSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    state.graph_state.nodes.retain(|k, _| live_ids.contains(k.as_str()));
    for (idx, node) in nodes.iter().enumerate() {
        state
            .graph_state
            .nodes
            .entry(node.id.clone())
            .or_insert_with(|| {
                let angle = idx as f32 * 2.399_963_2;
                let radius = if node.is_active {
                    0.0
                } else {
                    42.0 + 24.0 * ((idx + 1) as f32).sqrt()
                };
                GraphNodePhysics {
                    pos: Vec2::new(radius * angle.cos(), radius * angle.sin()),
                    vel: Vec2::ZERO,
                }
            });
    }

    // One bounded physics step per frame until settled
    let is_dragging_node = state.graph_state.dragging_node.is_some();
    if state.graph_state.settled_steps < 180 && !is_dragging_node && !nodes.is_empty() {
        step_force_layout(&nodes, &edges, &mut state.graph_state.nodes);
        state.graph_state.settled_steps += 1;
        ctx.request_repaint();
    }

    // Stats strip
    ui.horizontal(|ui| {
        let note_cnt = nodes.iter().filter(|n| !n.is_ghost).count();
        let ghost_cnt = nodes.iter().filter(|n| n.is_ghost).count();
        badge(
            ui,
            &format!("{note_cnt} notes · {} links", edges.len()),
            p.accent_hot,
            p.bg_elev,
        );
        if ghost_cnt > 0 {
            badge(ui, &format!("{ghost_cnt} unresolved"), p.muted, p.bg_elev);
        }
        if state.graph_state.scope_hops > 0 && active_rel.is_none() {
            ui.label(
                egui::RichText::new(format!(
                    "Open any .md note in Editor to focus {}-hop local neighborhood",
                    state.graph_state.scope_hops
                ))
                .small()
                .color(p.muted),
            );
        }
    });
    ui.add_space(4.0);

    // Canvas
    let avail = ui.available_size().max(Vec2::new(240.0, 240.0));
    Frame::new()
        .fill(p.bg_elev)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let (rect, resp) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
            let painter = ui.painter_at(rect);
            let center = rect.center() + state.graph_state.pan;
            let zoom = state.graph_state.zoom;

            let world_to_screen = |w: Vec2| -> Pos2 { center + w * zoom };
            let screen_to_world = |s: Pos2| -> Vec2 { (s - center) / zoom };

            // Zoom on scroll wheel when hovered
            if resp.hovered() {
                let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                if scroll_y.abs() > 0.1 {
                    let factor = if scroll_y > 0.0 { 1.08 } else { 0.92 };
                    state.graph_state.zoom = (state.graph_state.zoom * factor).clamp(0.35, 2.8);
                }
            }

            // Hit test hovered node
            let pointer_pos = resp.hover_pos();
            let hovered_id: Option<String> = pointer_pos.and_then(|pt| {
                nodes.iter().rev().find_map(|n| {
                    let phys = state.graph_state.nodes.get(&n.id)?;
                    let sp = world_to_screen(phys.pos);
                    let r = node_radius(n) * zoom.sqrt() + 4.0;
                    (sp.distance(pt) <= r).then(|| n.id.clone())
                })
            });

            // Drag handling: node drag or canvas pan
            if resp.drag_started() {
                if let Some(ref hid) = hovered_id {
                    state.graph_state.dragging_node = Some(hid.clone());
                } else {
                    state.graph_state.dragging_node = None;
                }
            }
            if resp.dragged() {
                if let Some(ref drag_id) = state.graph_state.dragging_node {
                    if let Some(pt) = ctx.input(|i| i.pointer.interact_pos()) {
                        let w = screen_to_world(pt);
                        if let Some(phys) = state.graph_state.nodes.get_mut(drag_id) {
                            phys.pos = w;
                            phys.vel = Vec2::ZERO;
                        }
                    }
                } else {
                    state.graph_state.pan += resp.drag_delta();
                }
            }
            if resp.drag_stopped() {
                state.graph_state.dragging_node = None;
            }

            // Collect neighbor set for hover highlight
            let mut hovered_neighbors: HashSet<&str> = HashSet::new();
            if let Some(ref hid) = hovered_id {
                hovered_neighbors.insert(hid.as_str());
                for (u, v) in &edges {
                    if u == hid {
                        hovered_neighbors.insert(v.as_str());
                    } else if v == hid {
                        hovered_neighbors.insert(u.as_str());
                    }
                }
            }

            // Draw subtle grid dots in background
            let step = (44.0 * zoom).clamp(24.0, 96.0);
            let dot_col = Color32::from_rgba_unmultiplied(
                p.border_strong.r(),
                p.border_strong.g(),
                p.border_strong.b(),
                70,
            );
            let mut gx = rect.left() + ((center.x - rect.left()).rem_euclid(step));
            while gx < rect.right() {
                let mut gy = rect.top() + ((center.y - rect.top()).rem_euclid(step));
                while gy < rect.bottom() {
                    painter.circle_filled(Pos2::new(gx, gy), 1.0, dot_col);
                    gy += step;
                }
                gx += step;
            }

            // Draw edges
            for (u, v) in &edges {
                let (Some(pu), Some(pv)) =
                    (state.graph_state.nodes.get(u), state.graph_state.nodes.get(v))
                else {
                    continue;
                };
                let su = world_to_screen(pu.pos);
                let sv = world_to_screen(pv.pos);
                let is_hi = hovered_id
                    .as_deref()
                    .map(|h| h == u || h == v)
                    .unwrap_or(false);
                let col = if is_hi {
                    p.accent_hot
                } else if hovered_id.is_some() {
                    Color32::from_rgba_unmultiplied(p.border.r(), p.border.g(), p.border.b(), 80)
                } else {
                    p.border_strong
                };
                painter.line_segment(
                    [su, sv],
                    Stroke::new(if is_hi { 1.8_f32 } else { 1.0_f32 }, col),
                );
            }

            // Draw nodes
            for n in &nodes {
                let Some(phys) = state.graph_state.nodes.get(&n.id) else {
                    continue;
                };
                let sp = world_to_screen(phys.pos);
                if !rect.expand(40.0).contains(sp) {
                    continue;
                }
                let r = node_radius(n) * zoom.clamp(0.75, 1.35);
                let is_hov = hovered_id.as_deref() == Some(n.id.as_str());
                let is_adj = hovered_neighbors.contains(n.id.as_str());
                let dim = hovered_id.is_some() && !is_adj;

                let base_fill = if n.is_ghost {
                    p.bg_card
                } else if n.is_active {
                    p.accent_hot
                } else if !n.tags.is_empty() {
                    p.accent
                } else {
                    p.green
                };
                let fill = if dim {
                    Color32::from_rgba_unmultiplied(
                        base_fill.r(),
                        base_fill.g(),
                        base_fill.b(),
                        85,
                    )
                } else {
                    base_fill
                };

                painter.circle_filled(sp, r, fill);
                if n.is_ghost {
                    painter.circle_stroke(sp, r, Stroke::new(1.2_f32, p.muted));
                } else if n.is_active || is_hov {
                    painter.circle_stroke(sp, r + 2.5, Stroke::new(2.0_f32, p.accent_hot));
                } else {
                    painter.circle_stroke(sp, r, Stroke::new(1.0_f32, p.bg_card));
                }

                let show_lbl = is_hov || n.is_active || zoom >= 0.78 || n.degree >= 2;
                if show_lbl {
                    let lbl_col = if dim || n.is_ghost { p.muted } else { p.text };
                    painter.text(
                        Pos2::new(sp.x, sp.y + r + 10.0),
                        egui::Align2::CENTER_TOP,
                        &n.label,
                        egui::FontId::proportional((11.5 * zoom.clamp(0.85, 1.15)).clamp(10.0, 14.0)),
                        lbl_col,
                    );
                }
            }

            if hovered_id.is_some() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }

            // Click node to open or create note
            if resp.clicked() {
                if let Some(ref hid) = hovered_id {
                    if let Some(node) = nodes.iter().find(|n| &n.id == hid) {
                        if let Some(ref rel) = node.rel_path {
                            backend.load_workspace_file(rel.clone());
                        } else if let Some(raw_target) = node.id.strip_prefix(GHOST_PREFIX) {
                            state.navigate_to_wikilink(backend, raw_target);
                        }
                    }
                }
            }

            if let Some(ref hid) = hovered_id {
                if let Some(node) = nodes.iter().find(|n| &n.id == hid) {
                    let mut neighbor_names: Vec<&str> = hovered_neighbors
                        .iter()
                        .filter(|&&nid| nid != hid.as_str())
                        .filter_map(|&nid| nodes.iter().find(|n| n.id == nid).map(|n| n.label.as_str()))
                        .collect();
                    neighbor_names.sort();
                    resp.on_hover_ui(|ui| {
                        ui.label(egui::RichText::new(&node.label).strong().color(p.text));
                        if let Some(ref rel) = node.rel_path {
                            ui.label(egui::RichText::new(rel).small().color(p.muted));
                        } else {
                            ui.label(egui::RichText::new("Unresolved note (click to create)").small().color(p.amber));
                        }
                        if !node.tags.is_empty() {
                            let tag_str = node
                                .tags
                                .iter()
                                .take(5)
                                .map(|t| format!("#{t}"))
                                .collect::<Vec<_>>()
                                .join(" ");
                            ui.label(egui::RichText::new(tag_str).small().color(p.accent));
                        }
                        ui.label(
                            egui::RichText::new(format!("{} connections", node.degree))
                                .small()
                                .color(p.muted),
                        );
                        for nb in neighbor_names.iter().take(4) {
                            ui.label(egui::RichText::new(format!("• {nb}")).small().color(p.text));
                        }
                        if neighbor_names.len() > 4 {
                            ui.label(
                                egui::RichText::new(format!("+{} more", neighbor_names.len() - 4))
                                    .small()
                                    .color(p.muted),
                            );
                        }
                    });
                }
            }
        });
}

fn node_radius(n: &RenderNode) -> f32 {
    if n.is_ghost {
        5.5
    } else {
        (6.0 + (n.degree as f32) * 1.3).min(14.5)
    }
}

struct QuadNode {
    center: Vec2,
    half_size: f32,
    mass: f32,
    com: Vec2,
    body_idx: Option<usize>,
    children: Option<Box<[Option<QuadNode>; 4]>>,
}

impl QuadNode {
    fn new(center: Vec2, half_size: f32) -> Self {
        Self {
            center,
            half_size,
            mass: 0.0,
            com: Vec2::ZERO,
            body_idx: None,
            children: None,
        }
    }

    fn quadrant_index(&self, pos: Vec2) -> usize {
        let east = usize::from(pos.x >= self.center.x);
        let south = usize::from(pos.y >= self.center.y);
        south * 2 + east
    }

    fn child_center(&self, q: usize) -> Vec2 {
        let qh = self.half_size * 0.5;
        let dx = if q % 2 == 1 { qh } else { -qh };
        let dy = if q >= 2 { qh } else { -qh };
        self.center + Vec2::new(dx, dy)
    }

    fn insert(&mut self, idx: usize, pos: Vec2, positions: &[Vec2], depth: usize) {
        if self.mass == 0.0 && self.body_idx.is_none() && self.children.is_none() {
            self.mass = 1.0;
            self.com = pos;
            self.body_idx = Some(idx);
            return;
        }

        if depth >= BH_MAX_DEPTH || self.half_size < 0.5 {
            let new_mass = self.mass + 1.0;
            self.com = (self.com * self.mass + pos) / new_mass;
            self.mass = new_mass;
            self.body_idx = None;
            return;
        }

        if self.children.is_none() {
            let mut arr: [Option<QuadNode>; 4] = [None, None, None, None];
            if let Some(prev_idx) = self.body_idx.take() {
                let prev_pos = positions[prev_idx];
                let q = self.quadrant_index(prev_pos);
                let mut child = QuadNode::new(self.child_center(q), self.half_size * 0.5);
                child.insert(prev_idx, prev_pos, positions, depth + 1);
                arr[q] = Some(child);
            }
            self.children = Some(Box::new(arr));
        }

        let q = self.quadrant_index(pos);
        let child_ctr = self.child_center(q);
        let child_half = self.half_size * 0.5;
        if let Some(ref mut children) = self.children {
            if children[q].is_none() {
                children[q] = Some(QuadNode::new(child_ctr, child_half));
            }
            if let Some(ref mut child) = children[q] {
                child.insert(idx, pos, positions, depth + 1);
            }
        }

        let new_mass = self.mass + 1.0;
        self.com = (self.com * self.mass + pos) / new_mass;
        self.mass = new_mass;
    }

    fn accumulate_repulsion(
        &self,
        body_idx: usize,
        pos: Vec2,
        theta: f32,
        repulsion_k: f32,
        acc: &mut Vec2,
    ) {
        if self.mass == 0.0 || self.body_idx == Some(body_idx) {
            return;
        }
        let mut delta = pos - self.com;
        let mut dist_sq = delta.length_sq();
        if dist_sq < 4.0 && self.children.is_none() {
            delta = Vec2::new(((body_idx % 5) as f32) - 2.0, ((body_idx % 7) as f32) - 3.0)
                + Vec2::X;
            dist_sq = delta.length_sq().max(4.0);
        }

        let width = self.half_size * 2.0;
        if self.children.is_none() || (width * width < theta * theta * dist_sq) {
            if dist_sq > 260_000.0 || dist_sq <= 1e-4 {
                return;
            }
            let dist = dist_sq.sqrt();
            let f = (repulsion_k * self.mass / dist_sq).min(24.0 * self.mass.min(6.0));
            *acc += (delta / dist) * f;
            return;
        }

        if let Some(ref children) = self.children {
            for child in children.iter().flatten() {
                child.accumulate_repulsion(body_idx, pos, theta, repulsion_k, acc);
            }
        }
    }
}

fn step_force_layout(
    nodes: &[RenderNode],
    edges: &[(String, String)],
    physics: &mut HashMap<String, GraphNodePhysics>,
) {
    let n = nodes.len();
    if n == 0 {
        return;
    }
    let idx_of: HashMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();
    let mut positions: Vec<Vec2> = nodes
        .iter()
        .map(|node| physics.get(&node.id).map(|p| p.pos).unwrap_or(Vec2::ZERO))
        .collect();
    let mut forces = vec![Vec2::ZERO; n];

    // Build Barnes-Hut Quadtree bounding box
    let mut min_pt = positions[0];
    let mut max_pt = positions[0];
    for &p in &positions {
        min_pt = min_pt.min(p);
        max_pt = max_pt.max(p);
    }
    let center = (min_pt + max_pt) * 0.5;
    let span = (max_pt - min_pt).max_elem();
    let half_size = (span * 0.5 + 32.0).max(64.0);
    let mut quadtree = QuadNode::new(center, half_size);
    for (i, &pos) in positions.iter().enumerate() {
        quadtree.insert(i, pos, &positions, 0);
    }

    // Repulsion via Barnes-Hut (O(N log N)) + mild gravity toward origin
    let repulsion_k = 3600.0_f32;
    for i in 0..n {
        quadtree.accumulate_repulsion(i, positions[i], BH_THETA, repulsion_k, &mut forces[i]);
        forces[i] -= positions[i] * 0.018;
    }

    // Spring attraction along edges
    let ideal_len = 115.0_f32;
    for (u, v) in edges {
        let (Some(&iu), Some(&iv)) = (idx_of.get(u.as_str()), idx_of.get(v.as_str())) else {
            continue;
        };
        let delta = positions[iv] - positions[iu];
        let dist = delta.length().max(1.0);
        let f = (dist - ideal_len) * 0.055;
        let dir = delta / dist;
        forces[iu] += dir * f;
        forces[iv] -= dir * f;
    }

    for (i, node) in nodes.iter().enumerate() {
        if let Some(phys) = physics.get_mut(&node.id) {
            let force = if forces[i].is_finite() {
                forces[i]
            } else {
                Vec2::ZERO
            };
            phys.vel = (phys.vel + force) * 0.78;
            let len = phys.vel.length();
            if len > 14.0 {
                phys.vel *= 14.0 / len;
            }
            positions[i] += phys.vel;
            phys.pos = positions[i];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barnes_hut_quadtree_handles_1200_nodes_fast_and_finitely() {
        let count = 1200usize;
        let mut nodes = Vec::with_capacity(count);
        let mut physics = HashMap::new();
        let mut edges = Vec::new();
        for i in 0..count {
            let id = format!("note_{i}.md");
            let angle = (i as f32) * 2.399_963_2;
            let radius = 30.0 + 18.0 * ((i + 1) as f32).sqrt();
            physics.insert(
                id.clone(),
                GraphNodePhysics {
                    pos: Vec2::new(radius * angle.cos(), radius * angle.sin()),
                    vel: Vec2::ZERO,
                },
            );
            nodes.push(RenderNode {
                id: id.clone(),
                label: format!("Note {i}"),
                rel_path: Some(id.clone()),
                is_ghost: false,
                is_active: i == 0,
                degree: 2,
                tags: Vec::new(),
            });
            if i > 0 {
                edges.push((format!("note_{}.md", i - 1), id));
            }
        }

        let started = std::time::Instant::now();
        for _ in 0..5 {
            step_force_layout(&nodes, &edges, &mut physics);
        }
        let elapsed = started.elapsed();

        assert_eq!(physics.len(), count);
        for phys in physics.values() {
            assert!(phys.pos.is_finite(), "node position must remain finite");
            assert!(phys.vel.is_finite(), "node velocity must remain finite");
        }
        assert!(
            elapsed < std::time::Duration::from_millis(500),
            "5 Barnes-Hut ticks on 1200 nodes took {elapsed:?}"
        );
    }
}
