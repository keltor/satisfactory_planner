//! A flow diagram of a [`Plan`]: raw resources and inputs on the left,
//! recipes in the middle, products on the right, with item flows between them.
//!
//! [`build`] lays the diagram out in abstract pixels (at 100% zoom); the UI
//! only scales and draws it.

use std::collections::HashMap;

use crate::data::{GameData, POWER_ITEM};
use crate::model::{EPSILON, Plan};
use crate::report::num;
use crate::settings::{Objective, Settings};

pub const NODE_WIDTH: f64 = 270.0;
const COLUMN_GAP: f64 = 170.0;
const ROW_GAP: f64 = 28.0;
const MARGIN: f64 = 40.0;
const TITLE_HEIGHT: f64 = 30.0;
const LINE_HEIGHT: f64 = 19.0;
const PADDING: f64 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    /// A raw resource extracted from the map.
    Resource,
    /// An item supplied from outside (settings inputs).
    Input,
    /// A recipe, with its machines.
    Recipe,
    /// A requested or maximised output.
    Product,
    /// An item left over that nobody asked for.
    Byproduct,
    /// Items sent to the AWESOME Sink (when maximising sink points).
    Sink,
    /// Power produced by generators.
    Power,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    /// Item or recipe key.
    pub key: String,
    pub title: String,
    pub lines: Vec<String>,
    pub layer: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub item: String,
    pub item_name: String,
    pub rate: f64,
    /// "1.5/min", "250 m³/min" or "1200 MW".
    pub rate_text: String,
    /// Vertical offset of the attachment point from the top of each node.
    pub from_port: f64,
    pub to_port: f64,
}

impl Edge {
    pub fn start(&self, nodes: &[Node]) -> (f64, f64) {
        let n = &nodes[self.from];
        (n.x + n.width, n.y + self.from_port)
    }

    pub fn end(&self, nodes: &[Node]) -> (f64, f64) {
        let n = &nodes[self.to];
        (n.x, n.y + self.to_port)
    }

    /// The edge as a cubic Bézier: start, control 1, control 2, end (the end
    /// stops short of the target node to leave room for the arrowhead).
    pub fn curve(&self, nodes: &[Node]) -> [(f64, f64); 4] {
        let (x1, y1) = self.start(nodes);
        let (x2, y2) = self.end(nodes);
        let x2 = x2 - ARROW_LENGTH;
        let reach = ((x2 - x1).abs() * 0.45).max(60.0);
        [(x1, y1), (x1 + reach, y1), (x2 - reach, y2), (x2, y2)]
    }

    /// Where to centre the edge's label: in the column gap nearest the middle
    /// of the edge, so labels on long edges do not sit on top of nodes.
    pub fn label_position(&self, nodes: &[Node]) -> (f64, f64) {
        let c = self.curve(nodes);
        let (from, to) = (&nodes[self.from], &nodes[self.to]);
        if to.layer <= from.layer {
            return bezier(&c, 0.5);
        }
        let gap = (from.layer + to.layer) / 2; // gap after this layer
        let x = MARGIN + gap as f64 * (NODE_WIDTH + COLUMN_GAP) + NODE_WIDTH + COLUMN_GAP / 2.0;
        // x(t) increases along the curve; find t by bisection.
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if bezier(&c, mid).0 < x { lo = mid } else { hi = mid }
        }
        bezier(&c, (lo + hi) / 2.0)
    }
}

pub const ARROW_LENGTH: f64 = 9.0;

fn bezier(c: &[(f64, f64); 4], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    (
        w.iter().zip(c).map(|(w, p)| w * p.0).sum(),
        w.iter().zip(c).map(|(w, p)| w * p.1).sum(),
    )
}

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub width: f64,
    pub height: f64,
}

/// Units for an item's rate.
pub fn rate_text(data: &GameData, item: &str, rate: f64) -> String {
    if item.starts_with(POWER_ITEM) {
        return format!("{} MW", num(rate));
    }
    match data.item(item).and_then(|i| i.form.as_deref()) {
        Some("RF_LIQUID" | "RF_GAS") => format!("{} m³/min", num(rate)),
        _ => format!("{}/min", num(rate)),
    }
}

/// "9× Refinery", "8 @ 100%", "1 @ 57.143%".
pub fn machine_lines(machines: f64, machine_name: &str) -> Vec<String> {
    let full = (machines + 1e-6).floor();
    let partial = machines - full;
    let has_partial = partial > 1e-4;
    let total = full as u64 + u64::from(has_partial);
    let mut lines = vec![format!("{total}× {machine_name}")];
    if full >= 1.0 {
        lines.push(format!("{} @ 100%", full as u64));
    }
    if has_partial {
        let pct = format!("{:.3}", partial * 100.0);
        let pct = pct.trim_end_matches('0').trim_end_matches('.');
        lines.push(format!("1 @ {pct}%"));
    }
    lines
}

pub fn build(data: &GameData, settings: &Settings, plan: &Plan) -> Graph {
    let mut g = Builder::default();

    // Sources.
    for (key, amount) in &plan.resources_needed {
        g.supply(key, NodeKind::Resource, *amount, data, "Resource");
    }
    for (key, amount) in &plan.items_needed {
        if data.is_resource(key) {
            g.supply(key, NodeKind::Resource, *amount, data, "Resource");
        }
    }
    for (key, amount) in &plan.items_input {
        g.supply(key, NodeKind::Input, *amount, data, "Input");
    }

    // Recipes, and what each produces and consumes.
    let mut produced: HashMap<&str, Vec<(usize, f64)>> = HashMap::new();
    let mut consumed: HashMap<&str, Vec<(usize, f64)>> = HashMap::new();
    for (key, machines) in &plan.recipes_used {
        let Some(recipe) = data.recipes.get(key) else {
            continue;
        };
        let machine = data
            .machines
            .get(&recipe.machine)
            .map_or(recipe.machine.as_str(), |m| m.name.as_str());
        let node = g.add(Node {
            kind: NodeKind::Recipe,
            key: key.clone(),
            title: recipe.name.clone(),
            lines: machine_lines(*machines, machine),
            ..Node::blank()
        });
        let rate = recipe.crafts_per_minute() * machines;
        for p in &recipe.products {
            if is_power_category(&p.item) {
                continue;
            }
            produced.entry(&p.item).or_default().push((node, p.amount * rate));
        }
        for i in &recipe.ingredients {
            consumed.entry(&i.item).or_default().push((node, i.amount * rate));
        }
    }

    // Outputs.
    let wanted = |k: &str| {
        settings.outputs.get(k).is_some_and(|v| *v > 0.0)
            || matches!(&settings.max_item, Objective::MaximizeItem(m) if m == k)
    };
    let mut outputs: HashMap<&str, (usize, f64)> = HashMap::new();
    for (key, amount) in &plan.items_output {
        if data.is_resource(key) || is_power_category(key) {
            continue;
        }
        let (kind, label) = if key == POWER_ITEM {
            (NodeKind::Power, "Power")
        } else if wanted(key) {
            (NodeKind::Product, "Product")
        } else if settings.max_item == Objective::MaximizeSinkPoints
            && data
                .items
                .get(key)
                .is_some_and(|i| i.points > 0.0 && i.is_solid())
        {
            (NodeKind::Sink, "Sink")
        } else {
            (NodeKind::Byproduct, "Byproduct")
        };
        let node = g.add(Node {
            kind,
            key: key.clone(),
            title: data.name(key).to_string(),
            lines: vec![format!("{label} · {}", rate_text(data, key, *amount))],
            ..Node::blank()
        });
        outputs.insert(key, (node, *amount));
    }

    // Edges: split each item's supply among its consumers in proportion.
    let mut items: Vec<String> = produced
        .keys()
        .chain(consumed.keys())
        .map(|k| k.to_string())
        .collect();
    items.extend(g.sources.keys().cloned());
    items.sort_unstable();
    items.dedup();
    for item in &items {
        let item = item.as_str();
        // The model does not feed raw resources a recipe makes (e.g. Water from
        // Alumina Solution) back into the factory; show them as left over.
        if data.is_resource(item) {
            let made = produced.get(item).cloned().unwrap_or_default();
            let total: f64 = made.iter().map(|m| m.1).sum();
            if total > EPSILON {
                let node = g.add(Node {
                    kind: NodeKind::Byproduct,
                    key: item.to_string(),
                    title: data.name(item).to_string(),
                    lines: vec![format!("Byproduct · {}", rate_text(data, item, total))],
                    ..Node::blank()
                });
                for (from, rate) in made {
                    g.edges.push(Edge {
                        from,
                        to: node,
                        item: item.to_string(),
                        item_name: data.name(item).to_string(),
                        rate,
                        rate_text: rate_text(data, item, rate),
                        from_port: 0.0,
                        to_port: 0.0,
                    });
                }
            }
        }
        let mut supply: Vec<(usize, f64)> = if data.is_resource(item) {
            Vec::new()
        } else {
            produced.get(item).cloned().unwrap_or_default()
        };
        if let Some(&(node, amount)) = g.sources.get(item) {
            supply.push((node, amount));
        }
        let mut demand: Vec<(usize, f64)> = consumed.get(item).cloned().unwrap_or_default();
        if let Some(&(node, amount)) = outputs.get(item) {
            demand.push((node, amount));
        }
        let total: f64 = supply.iter().map(|s| s.1).sum();
        if total <= EPSILON {
            continue;
        }
        for &(from, s) in &supply {
            for &(to, d) in &demand {
                let rate = s * d / total;
                if rate > EPSILON && from != to {
                    g.edges.push(Edge {
                        from,
                        to,
                        item: item.to_string(),
                        item_name: data.name(item).to_string(),
                        rate,
                        rate_text: rate_text(data, item, rate),
                        from_port: 0.0,
                        to_port: 0.0,
                    });
                }
            }
        }
    }

    let mut graph = Graph {
        nodes: g.nodes,
        edges: g.edges,
        width: 0.0,
        height: 0.0,
    };
    layout(&mut graph);
    graph
}

/// The old data's `Power_Produced_Other/Fuel/Nuclear` duplicates of `Power_Produced`.
fn is_power_category(key: &str) -> bool {
    key.starts_with(POWER_ITEM) && key != POWER_ITEM
}

#[derive(Default)]
struct Builder {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    /// Item -> (source node, amount); one per item.
    sources: HashMap<String, (usize, f64)>,
}

impl Builder {
    fn add(&mut self, node: Node) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn supply(&mut self, key: &str, kind: NodeKind, amount: f64, data: &GameData, label: &str) {
        if self.sources.contains_key(key) || amount <= EPSILON {
            return;
        }
        let node = self.add(Node {
            kind,
            key: key.to_string(),
            title: data.name(key).to_string(),
            lines: vec![format!("{label} · {}", rate_text(data, key, amount))],
            ..Node::blank()
        });
        self.sources.insert(key.to_string(), (node, amount));
    }
}

impl Node {
    fn blank() -> Self {
        Node {
            kind: NodeKind::Recipe,
            key: String::new(),
            title: String::new(),
            lines: Vec::new(),
            layer: 0,
            x: 0.0,
            y: 0.0,
            width: NODE_WIDTH,
            height: 0.0,
        }
    }
}

// MARK: layout

fn layout(g: &mut Graph) {
    let n = g.nodes.len();
    if n == 0 {
        return;
    }
    for node in &mut g.nodes {
        node.height = TITLE_HEIGHT + LINE_HEIGHT * node.lines.len() as f64 + PADDING;
    }

    // Unique adjacency, ignoring flows that close a cycle.
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for e in &g.edges {
        if !succ[e.from].contains(&e.to) {
            succ[e.from].push(e.to);
        }
    }
    let back = back_edges(&succ, &g.nodes);
    let forward = |u: usize, v: usize| !back.contains(&(u, v));

    // Longest-path layering over the acyclic part.
    let mut indeg = vec![0usize; n];
    for (u, next) in succ.iter().enumerate() {
        for &v in next {
            if forward(u, v) {
                indeg[v] += 1;
            }
        }
    }
    let mut layer = vec![0usize; n];
    let mut queue: Vec<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    let mut order = Vec::with_capacity(n);
    while let Some(u) = queue.pop() {
        order.push(u);
        for &v in &succ[u] {
            if forward(u, v) {
                layer[v] = layer[v].max(layer[u] + 1);
                indeg[v] -= 1;
                if indeg[v] == 0 {
                    queue.push(v);
                }
            }
        }
    }
    // Sources sit just left of their first consumer.
    let has_pred: Vec<bool> = {
        let mut p = vec![false; n];
        for (u, next) in succ.iter().enumerate() {
            for &v in next {
                if forward(u, v) {
                    p[v] = true;
                }
            }
        }
        p
    };
    for u in 0..n {
        if !has_pred[u]
            && let Some(min) = succ[u]
                .iter()
                .filter(|&&v| forward(u, v))
                .map(|&v| layer[v])
                .min()
        {
            layer[u] = min.saturating_sub(1);
        }
    }
    let layers = layer.iter().max().copied().unwrap_or(0) + 1;

    // Neighbours in both directions, for ordering and placement.
    let mut neighbours: Vec<Vec<usize>> = vec![Vec::new(); n];
    for u in 0..n {
        for &v in &succ[u] {
            neighbours[u].push(v);
            neighbours[v].push(u);
        }
    }

    // Order within layers: start from discovery order, then barycentre sweeps.
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); layers];
    let mut placed = vec![false; n];
    for u in order.iter().copied().chain(0..n) {
        if !placed[u] {
            placed[u] = true;
            rows[layer[u]].push(u);
        }
    }
    let mut rank = vec![0.0f64; n];
    let set_ranks = |rows: &Vec<Vec<usize>>, rank: &mut Vec<f64>| {
        for row in rows {
            for (i, &v) in row.iter().enumerate() {
                rank[v] = (i as f64 + 0.5) / row.len() as f64;
            }
        }
    };
    set_ranks(&rows, &mut rank);
    for sweep in 0..12 {
        let left_to_right = sweep % 2 == 0;
        let range: Vec<usize> = if left_to_right {
            (1..layers).collect()
        } else {
            (0..layers.saturating_sub(1)).rev().collect()
        };
        for l in range {
            let mut keyed: Vec<(f64, usize)> = rows[l]
                .iter()
                .map(|&v| {
                    let side: Vec<f64> = neighbours[v]
                        .iter()
                        .filter(|&&u| if left_to_right { layer[u] < l } else { layer[u] > l })
                        .map(|&u| rank[u])
                        .collect();
                    let key = if side.is_empty() {
                        rank[v]
                    } else {
                        side.iter().sum::<f64>() / side.len() as f64
                    };
                    (key, v)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            rows[l] = keyed.into_iter().map(|(_, v)| v).collect();
            for (i, &v) in rows[l].iter().enumerate() {
                rank[v] = (i as f64 + 0.5) / rows[l].len() as f64;
            }
        }
    }

    // Vertical placement: pull each node toward its neighbours, keep order, no overlap.
    let mut y = vec![0.0f64; n];
    for row in &rows {
        let mut top = MARGIN;
        for &v in row {
            y[v] = top;
            top += g.nodes[v].height + ROW_GAP;
        }
    }
    let height = |v: usize| g.nodes[v].height;
    for pass in 0..16 {
        let range: Vec<usize> = if pass % 2 == 0 {
            (0..layers).collect()
        } else {
            (0..layers).rev().collect()
        };
        for l in range {
            let row = &rows[l];
            if row.is_empty() {
                continue;
            }
            let desired: Vec<f64> = row
                .iter()
                .map(|&v| {
                    let centres: Vec<f64> = neighbours[v].iter().map(|&u| y[u] + height(u) / 2.0).collect();
                    if centres.is_empty() {
                        y[v]
                    } else {
                        centres.iter().sum::<f64>() / centres.len() as f64 - height(v) / 2.0
                    }
                })
                .collect();
            place_row(row, &desired, &height, &mut y);
        }
    }

    // Shift everything so the top is at the margin.
    let min_y = (0..n).map(|v| y[v]).fold(f64::INFINITY, f64::min);
    for v in 0..n {
        let node = &mut g.nodes[v];
        node.layer = layer[v];
        node.x = MARGIN + layer[v] as f64 * (NODE_WIDTH + COLUMN_GAP);
        node.y = y[v] - min_y + MARGIN;
    }
    g.width = MARGIN * 2.0 + layers as f64 * NODE_WIDTH + (layers - 1) as f64 * COLUMN_GAP;
    g.height = g.nodes.iter().map(|n| n.y + n.height).fold(0.0, f64::max) + MARGIN;

    assign_ports(g);
}

/// Places a row's nodes as close to `desired` as their order and spacing allow.
fn place_row(row: &[usize], desired: &[f64], height: &impl Fn(usize) -> f64, y: &mut [f64]) {
    // Pack into blocks of touching nodes, each block centred on its members' wishes
    // (a simple form of isotonic regression).
    struct Block {
        start: usize,
        end: usize,
        top: f64,
        span: f64,
        offset_sum: f64,
    }
    let mut blocks: Vec<Block> = Vec::new();
    for (i, &v) in row.iter().enumerate() {
        let mut block = Block {
            start: i,
            end: i + 1,
            top: desired[i],
            span: height(v) + ROW_GAP,
            offset_sum: desired[i],
        };
        while let Some(prev) = blocks.last() {
            if prev.top + prev.span <= block.top {
                break;
            }
            let prev = blocks.pop().expect("checked");
            // Each member wants top = desired - its offset within the block.
            let offset_sum =
                prev.offset_sum + block.offset_sum - prev.span * (block.end - block.start) as f64;
            let count = (block.end - prev.start) as f64;
            block = Block {
                start: prev.start,
                end: block.end,
                top: offset_sum / count,
                span: prev.span + block.span,
                offset_sum,
            };
        }
        blocks.push(block);
    }
    for block in blocks {
        let mut top = block.top;
        for i in block.start..block.end {
            y[row[i]] = top;
            top += height(row[i]) + ROW_GAP;
        }
    }
}

/// Edges found going "backwards" by a depth-first search from the sources.
fn back_edges(succ: &[Vec<usize>], nodes: &[Node]) -> Vec<(usize, usize)> {
    let n = succ.len();
    let mut state = vec![0u8; n]; // 0 new, 1 on stack, 2 done
    let mut back = Vec::new();
    let mut roots: Vec<usize> = (0..n).collect();
    roots.sort_by_key(|&v| !matches!(nodes[v].kind, NodeKind::Resource | NodeKind::Input));
    for root in roots {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some(&mut (u, ref mut i)) = stack.last_mut() {
            if *i < succ[u].len() {
                let v = succ[u][*i];
                *i += 1;
                match state[v] {
                    0 => {
                        state[v] = 1;
                        stack.push((v, 0));
                    }
                    1 => back.push((u, v)),
                    _ => {}
                }
            } else {
                state[u] = 2;
                stack.pop();
            }
        }
    }
    back
}

/// Spreads each node's edges along its side, ordered by where they lead.
fn assign_ports(g: &mut Graph) {
    let centre = |g: &Graph, v: usize| g.nodes[v].y + g.nodes[v].height / 2.0;
    for v in 0..g.nodes.len() {
        let mut out: Vec<usize> = (0..g.edges.len()).filter(|&e| g.edges[e].from == v).collect();
        out.sort_by(|&a, &b| centre(g, g.edges[a].to).total_cmp(&centre(g, g.edges[b].to)));
        let mut inc: Vec<usize> = (0..g.edges.len()).filter(|&e| g.edges[e].to == v).collect();
        inc.sort_by(|&a, &b| centre(g, g.edges[a].from).total_cmp(&centre(g, g.edges[b].from)));
        let h = g.nodes[v].height;
        let spread = |count: usize, i: usize| {
            if count <= 1 {
                h / 2.0
            } else {
                h * (0.2 + 0.6 * i as f64 / (count - 1) as f64)
            }
        };
        let c = out.len();
        for (i, e) in out.into_iter().enumerate() {
            g.edges[e].from_port = spread(c, i);
        }
        let c = inc.len();
        for (i, e) in inc.into_iter().enumerate() {
            g.edges[e].to_port = spread(c, i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::machine_lines;

    #[test]
    fn machine_breakdown() {
        assert_eq!(
            machine_lines(8.571428, "Refinery"),
            ["9× Refinery", "8 @ 100%", "1 @ 57.143%"]
        );
        assert_eq!(
            machine_lines(16.0, "Constructor"),
            ["16× Constructor", "16 @ 100%"]
        );
        assert_eq!(machine_lines(0.5, "Refinery"), ["1× Refinery", "1 @ 50%"]);
    }
}
