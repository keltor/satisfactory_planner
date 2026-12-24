//! A flow diagram of a [`Plan`]: raw resources and inputs on the left,
//! recipes in the middle, products on the right, with item flows between them.
//!
//! [`build`] makes the nodes and edges, groups recipes into subfactories and
//! prepares the stats shown when a node is clicked. [`Graph::layout`] places
//! everything in abstract pixels (at 100% zoom); the UI scales, draws and lets
//! the user move things around.

mod details;
mod groups;
mod layout;

use std::collections::HashMap;

pub use details::{DetailRow, DetailSection, Details, Link};
pub use layout::{ARROW_LENGTH, GROUP_HEADER, GROUP_PAD, Layout, Rect};

use crate::data::{GameData, POWER_ITEM};
use crate::model::{EPSILON, Plan};
use crate::report::num;
use crate::settings::{POINTS, Settings};

pub const NODE_WIDTH: f64 = 270.0;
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

impl NodeKind {
    pub fn label(self) -> &'static str {
        match self {
            NodeKind::Resource => "Resource",
            NodeKind::Input => "Input",
            NodeKind::Recipe => "Recipe",
            NodeKind::Product => "Product",
            NodeKind::Byproduct => "Byproduct",
            NodeKind::Sink => "Sink",
            NodeKind::Power => "Power",
        }
    }

    /// Resources and inputs: where items enter the factory.
    pub fn is_source(self) -> bool {
        matches!(self, NodeKind::Resource | NodeKind::Input)
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    /// Item or recipe key.
    pub key: String,
    pub title: String,
    pub lines: Vec<String>,
    pub width: f64,
    pub height: f64,
    /// The subfactory this node belongs to, if any.
    pub group: Option<usize>,
    /// Stats shown when the node is selected.
    pub details: Details,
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
}

/// A subfactory: recipes that work together on one item, plus the raw
/// resources only they use.
#[derive(Debug, Clone)]
pub struct Group {
    /// The item the subfactory is named after.
    pub key: String,
    pub title: String,
    /// One summary line for the group's header.
    pub summary: String,
    /// Node indices, in node order.
    pub members: Vec<usize>,
    pub details: Details,
}

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
}

impl Graph {
    /// Places the diagram: grouped into subfactories, or as one flat flow.
    pub fn layout(&self, grouped: bool) -> Layout {
        layout::compute(self, grouped)
    }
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

/// Machines to build for a fractional machine count: full ones plus one partial.
pub fn machine_count(machines: f64) -> u64 {
    let full = (machines + 1e-6).floor();
    full as u64 + u64::from(machines - full > 1e-4)
}

/// "9× Refinery", "8 @ 100%", "1 @ 57.143%".
pub fn machine_lines(machines: f64, machine_name: &str) -> Vec<String> {
    let full = (machines + 1e-6).floor();
    let partial = machines - full;
    let mut lines = vec![format!("{}× {machine_name}", machine_count(machines))];
    if full >= 1.0 {
        lines.push(format!("{} @ 100%", full as u64));
    }
    if partial > 1e-4 {
        lines.push(format!("1 @ {}%", percent(partial * 100.0)));
    }
    lines
}

/// A clock speed with up to three decimals: "57.143".
pub(crate) fn percent(value: f64) -> String {
    let s = format!("{value:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn build(data: &GameData, settings: &Settings, plan: &Plan) -> Graph {
    let mut g = Builder::default();

    // Sources.
    for (key, amount) in &plan.resources_needed {
        g.supply(key, NodeKind::Resource, *amount, data);
    }
    for (key, amount) in &plan.items_needed {
        if data.is_resource(key) {
            g.supply(key, NodeKind::Resource, *amount, data);
        }
    }
    for (key, amount) in &plan.items_input {
        g.supply(key, NodeKind::Input, *amount, data);
    }

    // Recipes, and what each produces and consumes.
    let mut produced: HashMap<&str, Vec<(usize, f64)>> = HashMap::new();
    let mut consumed: HashMap<&str, Vec<(usize, f64)>> = HashMap::new();
    let mut machines: HashMap<usize, f64> = HashMap::new();
    for (key, count) in &plan.recipes_used {
        let Some(recipe) = data.recipes.get(key) else {
            continue;
        };
        let node = g.add(
            NodeKind::Recipe,
            key,
            &recipe.name,
            machine_lines(*count, machine_name(data, key)),
        );
        machines.insert(node, *count);
        let rate = recipe.crafts_per_minute() * count;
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
        settings.outputs.get(k).is_some_and(|v| *v > 0.0) || settings.maximize.iter().any(|m| m == k)
    };
    let mut outputs: HashMap<&str, (usize, f64)> = HashMap::new();
    for (key, amount) in &plan.items_output {
        if data.is_resource(key) || is_power_category(key) {
            continue;
        }
        let kind = if key == POWER_ITEM {
            NodeKind::Power
        } else if wanted(key) {
            NodeKind::Product
        } else if (settings.maximize.iter().any(|m| m == POINTS)
            || settings.outputs.get(POINTS).is_some_and(|v| *v > 0.0))
            && data
                .items
                .get(key)
                .is_some_and(|i| i.points > 0.0 && i.is_solid())
        {
            NodeKind::Sink
        } else {
            NodeKind::Byproduct
        };
        let line = format!("{} · {}", kind.label(), rate_text(data, key, *amount));
        let node = g.add(kind, key, item_title(data, key), vec![line]);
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
                let line = format!("Byproduct · {}", rate_text(data, item, total));
                let node = g.add(NodeKind::Byproduct, item, data.name(item), vec![line]);
                for (from, rate) in made {
                    g.edge(from, node, item, rate, data);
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
                    g.edge(from, to, item, rate, data);
                }
            }
        }
    }

    let mut graph = Graph {
        nodes: g.nodes,
        edges: g.edges,
        groups: Vec::new(),
    };
    for node in &mut graph.nodes {
        node.height = TITLE_HEIGHT + LINE_HEIGHT * node.lines.len() as f64 + PADDING;
    }
    groups::assign(&mut graph, data);
    details::fill(&mut graph, data, settings, &machines);
    graph
}

/// The old data's `Power_Produced_Other/Fuel/Nuclear` duplicates of `Power_Produced`.
fn is_power_category(key: &str) -> bool {
    key.starts_with(POWER_ITEM) && key != POWER_ITEM
}

fn item_title<'a>(data: &'a GameData, key: &'a str) -> &'a str {
    if key == POWER_ITEM {
        "Power"
    } else {
        data.name(key)
    }
}

fn machine_name<'a>(data: &'a GameData, recipe: &str) -> &'a str {
    data.recipes.get(recipe).map_or("", |r| {
        data.machines
            .get(&r.machine)
            .map_or(r.machine.as_str(), |m| m.name.as_str())
    })
}

#[derive(Default)]
struct Builder {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    /// Item -> (source node, amount); one per item.
    sources: HashMap<String, (usize, f64)>,
}

impl Builder {
    fn add(&mut self, kind: NodeKind, key: &str, title: &str, lines: Vec<String>) -> usize {
        self.nodes.push(Node {
            kind,
            key: key.to_string(),
            title: title.to_string(),
            lines,
            width: NODE_WIDTH,
            height: 0.0,
            group: None,
            details: Details::default(),
        });
        self.nodes.len() - 1
    }

    fn edge(&mut self, from: usize, to: usize, item: &str, rate: f64, data: &GameData) {
        self.edges.push(Edge {
            from,
            to,
            item: item.to_string(),
            item_name: item_title(data, item).to_string(),
            rate,
            rate_text: rate_text(data, item, rate),
        });
    }

    fn supply(&mut self, key: &str, kind: NodeKind, amount: f64, data: &GameData) {
        if self.sources.contains_key(key) || amount <= EPSILON {
            return;
        }
        let line = format!("{} · {}", kind.label(), rate_text(data, key, amount));
        let node = self.add(kind, key, data.name(key), vec![line]);
        self.sources.insert(key.to_string(), (node, amount));
    }
}

#[cfg(test)]
mod tests {
    use super::{machine_count, machine_lines};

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
        assert_eq!(machine_count(15.9999999), 16);
        assert_eq!(machine_count(2.3), 3);
    }
}
