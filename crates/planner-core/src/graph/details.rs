//! The stats shown when a node or subfactory is selected.

use std::collections::{BTreeMap, HashMap};

use super::{Graph, NodeKind, machine_count, machine_lines, machine_name, percent, rate_text};
use crate::data::{GameData, POWER_ITEM};
use crate::model::EXTRACTION_POWER_PER_UNIT;
use crate::report::{num, num1};
use crate::settings::Settings;

#[derive(Debug, Clone, Default)]
pub struct Details {
    pub title: String,
    pub subtitle: String,
    pub sections: Vec<DetailSection>,
}

#[derive(Debug, Clone)]
pub struct DetailSection {
    pub title: String,
    pub rows: Vec<DetailRow>,
}

#[derive(Debug, Clone)]
pub struct DetailRow {
    pub label: String,
    pub value: String,
    /// Shown under the row before it, slightly indented.
    pub indent: bool,
    /// What selecting the row should show.
    pub link: Option<Link>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Node(usize),
    Group(usize),
}

impl DetailRow {
    fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            indent: false,
            link: None,
        }
    }

    fn sub(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            indent: true,
            ..Self::new(label, value)
        }
    }

    fn link(mut self, link: Link) -> Self {
        self.link = Some(link);
        self
    }
}

fn section(title: &str, rows: Vec<DetailRow>) -> Option<DetailSection> {
    (!rows.is_empty()).then(|| DetailSection {
        title: title.to_string(),
        rows,
    })
}

pub(super) fn fill(g: &mut Graph, data: &GameData, settings: &Settings, machines: &HashMap<usize, f64>) {
    let nodes: Vec<_> = (0..g.nodes.len())
        .map(|i| match g.nodes[i].kind {
            NodeKind::Recipe => recipe_details(g, i, data, machines.get(&i).copied().unwrap_or(0.0)),
            _ => item_details(g, i, data, settings),
        })
        .collect();
    let groups: Vec<_> = (0..g.groups.len())
        .map(|gi| group_details(g, gi, data, machines))
        .collect();
    for (node, details) in g.nodes.iter_mut().zip(nodes) {
        node.details = details;
    }
    for (group, (summary, details)) in g.groups.iter_mut().zip(groups) {
        group.summary = summary;
        group.details = details;
    }
}

fn subfactory(g: &Graph, i: usize) -> Option<DetailSection> {
    let gi = g.nodes[i].group?;
    let group = &g.groups[gi];
    let recipes = group
        .members
        .iter()
        .filter(|&&m| g.nodes[m].kind == NodeKind::Recipe)
        .count();
    section(
        "Subfactory",
        vec![DetailRow::new(&group.title, plural(recipes, "recipe")).link(Link::Group(gi))],
    )
}

fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

fn recipe_details(g: &Graph, i: usize, data: &GameData, machines: f64) -> Details {
    let node = &g.nodes[i];
    let Some(recipe) = data.recipes.get(&node.key) else {
        return Details::default();
    };
    let machine = machine_name(data, &node.key);
    let cpm = recipe.crafts_per_minute();
    let count = machine_count(machines);

    let lines = machine_lines(machines, machine);
    let mut rows = vec![
        DetailRow::new("Build", &lines[0]),
        DetailRow::new("Clock speeds", lines[1..].join(" + ")),
    ];
    if count > 1 && machines + 1e-6 < count as f64 {
        rows.push(DetailRow::new(
            "Or all at",
            format!("{}% × {count}", percent(machines / count as f64 * 100.0)),
        ));
    }
    rows.push(DetailRow::new("Machines at 100%", percent(machines)));
    if recipe.power_use > 0.0 {
        rows.push(DetailRow::new(
            "Power use",
            format!("{} MW", num(recipe.power_use * machines)),
        ));
        rows.push(DetailRow::sub(
            "per machine",
            format!("{} MW", num(recipe.power_use)),
        ));
    }
    let produced: f64 = g
        .edges
        .iter()
        .filter(|e| e.from == i && e.item == POWER_ITEM)
        .map(|e| e.rate)
        .sum();
    if produced > 0.0 {
        rows.push(DetailRow::new("Power produced", format!("{} MW", num(produced))));
    }
    rows.push(DetailRow::new("Craft time", format!("{} s", num(recipe.time))));
    rows.push(DetailRow::new("Crafts / min", num(cpm * machines)));
    rows.push(DetailRow::sub("per machine", num(cpm)));

    let flows = |amounts: &[crate::data::Amount], incoming: bool| {
        let mut rows = Vec::new();
        for a in amounts {
            if a.item.starts_with(POWER_ITEM) && a.item != POWER_ITEM {
                continue;
            }
            rows.push(DetailRow::new(
                data.name(&a.item),
                format!(
                    "{}  ({} each)",
                    rate_text(data, &a.item, a.amount * cpm * machines),
                    num(a.amount * cpm)
                ),
            ));
            for e in &g.edges {
                let (here, there) = if incoming { (e.to, e.from) } else { (e.from, e.to) };
                if here == i && e.item == a.item {
                    let word = if incoming { "from" } else { "to" };
                    rows.push(
                        DetailRow::sub(format!("{word} {}", g.nodes[there].title), &e.rate_text)
                            .link(Link::Node(there)),
                    );
                }
            }
        }
        rows
    };

    let alternate = if recipe.is_alternate() {
        "Alternate recipe"
    } else {
        "Recipe"
    };
    Details {
        title: recipe.name.clone(),
        subtitle: format!("{alternate} · {machine}"),
        sections: [
            section("Machines", rows),
            section("Ingredients", flows(&recipe.ingredients, true)),
            section("Products", flows(&recipe.products, false)),
            subfactory(g, i),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

fn item_details(g: &Graph, i: usize, data: &GameData, settings: &Settings) -> Details {
    let node = &g.nodes[i];
    let key = node.key.as_str();
    let incoming: f64 = g.edges.iter().filter(|e| e.to == i).map(|e| e.rate).sum();
    let outgoing: f64 = g.edges.iter().filter(|e| e.from == i).map(|e| e.rate).sum();
    let total = incoming.max(outgoing);

    let mut rows = vec![DetailRow::new("Rate", rate_text(data, key, total))];
    match node.kind {
        NodeKind::Resource => {
            if let Some(&limit) = settings.resource_limits.get(key)
                && limit > 0.0
            {
                rows.push(DetailRow::new("Limit", rate_text(data, key, limit)));
                rows.push(DetailRow::new(
                    "Share of limit",
                    format!("{}%", num1(total / limit * 100.0)),
                ));
            }
            rows.push(DetailRow::new(
                "Resource weight",
                num(settings.resource_weight(key)),
            ));
            rows.push(DetailRow::new(
                "Extraction power",
                format!("{} MW", num(total * EXTRACTION_POWER_PER_UNIT)),
            ));
        }
        NodeKind::Sink => {
            let points = data.item(key).map_or(0.0, |it| it.points);
            rows.push(DetailRow::new("Points each", num(points)));
            rows.push(DetailRow::new("Sink points / min", num1(points * total)));
        }
        _ => {}
    }

    let list = |incoming: bool| -> Vec<DetailRow> {
        g.edges
            .iter()
            .filter_map(|e| {
                let (here, there) = if incoming { (e.to, e.from) } else { (e.from, e.to) };
                (here == i)
                    .then(|| DetailRow::new(&g.nodes[there].title, &e.rate_text).link(Link::Node(there)))
            })
            .collect()
    };
    Details {
        title: node.title.clone(),
        subtitle: node.kind.label().to_string(),
        sections: [
            section("Flow", rows),
            section("Supplied by", list(true)),
            section("Used by", list(false)),
            subfactory(g, i),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

/// The header line and the details of a subfactory.
fn group_details(g: &Graph, gi: usize, data: &GameData, machines: &HashMap<usize, f64>) -> (String, Details) {
    let group = &g.groups[gi];
    let member = |v: usize| g.nodes[v].group == Some(gi);
    let recipes: Vec<usize> = group
        .members
        .iter()
        .copied()
        .filter(|&m| g.nodes[m].kind == NodeKind::Recipe)
        .collect();

    let mut exact = 0.0;
    let mut count = 0;
    let mut power = 0.0;
    let mut by_machine: BTreeMap<&str, u64> = BTreeMap::new();
    let mut recipe_rows = Vec::new();
    for &r in &recipes {
        let m = machines.get(&r).copied().unwrap_or(0.0);
        exact += m;
        count += machine_count(m);
        if let Some(recipe) = data.recipes.get(&g.nodes[r].key) {
            power += recipe.power_use * m;
        }
        *by_machine.entry(machine_name(data, &g.nodes[r].key)).or_default() += machine_count(m);
        let build = g.nodes[r].lines.first().cloned().unwrap_or_default();
        recipe_rows.push(DetailRow::new(&g.nodes[r].title, build).link(Link::Node(r)));
    }

    let mut raw = Vec::new();
    for &m in &group.members {
        let node = &g.nodes[m];
        if node.kind.is_source() {
            let out: f64 = g.edges.iter().filter(|e| e.from == m).map(|e| e.rate).sum();
            if node.kind == NodeKind::Resource {
                power += out * EXTRACTION_POWER_PER_UNIT;
            }
            raw.push(DetailRow::new(&node.title, rate_text(data, &node.key, out)).link(Link::Node(m)));
        }
    }

    // Flows across the subfactory's border, by item.
    let mut brought: BTreeMap<&str, (f64, &str)> = BTreeMap::new();
    let mut sent: BTreeMap<&str, (f64, &str)> = BTreeMap::new();
    let mut produced = 0.0;
    for e in &g.edges {
        if member(e.from) && e.item == POWER_ITEM {
            produced += e.rate;
        }
        let side = match (member(e.from), member(e.to)) {
            (false, true) => &mut brought,
            (true, false) => &mut sent,
            _ => continue,
        };
        let entry = side.entry(&e.item_name).or_insert((0.0, &e.item));
        entry.0 += e.rate;
    }
    let border = |map: BTreeMap<&str, (f64, &str)>| -> Vec<DetailRow> {
        map.into_iter()
            .map(|(name, (rate, item))| DetailRow::new(name, rate_text(data, item, rate)))
            .collect()
    };

    let mut summary = vec![
        DetailRow::new("Recipes", recipes.len().to_string()),
        DetailRow::new("Machines", count.to_string()),
        DetailRow::sub("at 100%", percent(exact)),
        DetailRow::new("Power use", format!("{} MW", num(power))),
    ];
    if produced > 0.0 {
        summary.push(DetailRow::new("Power produced", format!("{} MW", num(produced))));
    }
    let header = format!(
        "{} · {} · {} MW",
        plural(recipes.len(), "recipe"),
        plural(count as usize, "machine"),
        num1(power)
    );
    let details = Details {
        title: group.title.clone(),
        subtitle: "Subfactory".to_string(),
        sections: [
            section("Summary", summary),
            section(
                "Machines",
                by_machine
                    .into_iter()
                    .map(|(name, n)| DetailRow::new(name, n.to_string()))
                    .collect(),
            ),
            section("Recipes", recipe_rows),
            section("Raw resources", raw),
            section("Brought in", border(brought)),
            section("Sent out", border(sent)),
        ]
        .into_iter()
        .flatten()
        .collect(),
    };
    (header, details)
}
