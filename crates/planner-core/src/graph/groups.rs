//! Automatic subfactories.
//!
//! Working back from the outputs, a recipe that feeds only one other recipe is
//! built with it: a supply chain that exists to make one thing stays together.
//! A chain of [`MIN_CHAIN`] or more recipes becomes a subfactory of its own,
//! unless it is nearly all of what it feeds, so a large tree splits into its
//! main ingredients (frames, beams, circuit boards) while a lone smelter stays
//! with its consumer.
//!
//! A recipe whose output is shared between several recipes, or leaves the
//! factory, starts a subfactory named after its main product; recipes for the
//! same product (alternates side by side) share one. Raw resources and inputs
//! used by a single subfactory join it.

use std::collections::HashMap;

use super::layout::{rank, successors};
use super::{Graph, Group, NodeKind, item_title};
use crate::data::GameData;

/// Recipes in a supply chain long enough to be its own subfactory.
const MIN_CHAIN: usize = 3;

pub(super) fn assign(g: &mut Graph, data: &GameData) {
    let n = g.nodes.len();
    let pairs: Vec<(usize, usize)> = g.edges.iter().map(|e| (e.from, e.to)).collect();
    let succ = successors(n, &pairs);
    let first: Vec<bool> = g.nodes.iter().map(|n| n.kind.is_source()).collect();
    let (layer, back) = rank(&succ, &first);

    let mut recipes: Vec<usize> = (0..n).filter(|&v| g.nodes[v].kind == NodeKind::Recipe).collect();
    recipes.sort_by_key(|&v| layer[v]);

    // The one recipe each recipe feeds, if it feeds only one (ignoring
    // byproducts and the flows that close cycles). These links form trees.
    let consumer: Vec<Option<usize>> = (0..n)
        .map(|r| {
            let mut targets = succ[r]
                .iter()
                .copied()
                .filter(|&v| !back.contains(&(r, v)) && g.nodes[v].kind != NodeKind::Byproduct);
            match (targets.next(), targets.next()) {
                (Some(v), None) if g.nodes[v].kind == NodeKind::Recipe => Some(v),
                _ => None,
            }
        })
        .collect();
    // Recipes in each tree below a recipe, itself included. Suppliers sit in
    // lower columns than what they feed, so they are counted first.
    let mut size = vec![1usize; n];
    for &r in &recipes {
        if let Some(c) = consumer[r] {
            size[c] += size[r];
        }
    }

    let mut group_of: Vec<Option<usize>> = vec![None; n];
    let mut by_item: HashMap<String, usize> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    // Consumers before their suppliers.
    for &r in recipes.iter().rev() {
        // A long supply chain gets its own subfactory, unless it is nearly all
        // of what it feeds.
        let joined = consumer[r]
            .filter(|&c| size[r] < MIN_CHAIN || size[c] - size[r] < MIN_CHAIN)
            .and_then(|c| group_of[c]);
        let gi = match joined {
            Some(gi) => gi,
            None => {
                let item = main_item(g, r, data);
                *by_item.entry(item.clone()).or_insert_with(|| {
                    groups.push(Group {
                        title: item_title(data, &item).to_string(),
                        key: item,
                        summary: String::new(),
                        members: Vec::new(),
                        details: Default::default(),
                    });
                    groups.len() - 1
                })
            }
        };
        group_of[r] = Some(gi);
    }

    // Sources used by one subfactory only.
    for v in 0..n {
        if !g.nodes[v].kind.is_source() || succ[v].is_empty() {
            continue;
        }
        let first = group_of[succ[v][0]];
        if first.is_some() && succ[v].iter().all(|&t| group_of[t] == first) {
            group_of[v] = first;
        }
    }

    for (v, gi) in group_of.iter().enumerate() {
        if let Some(gi) = *gi {
            groups[gi].members.push(v);
        }
        g.nodes[v].group = *gi;
    }
    g.groups = groups;
}

/// The product a recipe is mostly there for: its first product (in recipe
/// order) that goes somewhere other than a byproduct.
fn main_item(g: &Graph, r: usize, data: &GameData) -> String {
    let useful = |item: &str| {
        g.edges
            .iter()
            .any(|e| e.from == r && e.item == item && g.nodes[e.to].kind != NodeKind::Byproduct)
    };
    let recipe = data.recipes.get(&g.nodes[r].key);
    if let Some(p) = recipe.and_then(|rc| rc.products.iter().find(|p| useful(&p.item))) {
        return p.item.clone();
    }
    if let Some(e) = g.edges.iter().find(|e| e.from == r) {
        return e.item.clone();
    }
    recipe
        .and_then(|rc| rc.products.first())
        .map_or_else(|| g.nodes[r].key.clone(), |p| p.item.clone())
}
