//! Plain-text reports of a [`Plan`], matching the original tool's three result tabs.

use std::fmt::Write;

use crate::data::GameData;
use crate::model::{EPSILON, Plan};
use crate::settings::{POINTS, Settings};

/// Formats a number with at most two decimals, dropping trailing zeros.
pub fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_string() } else { s.to_string() }
}

/// Formats a number with at most one decimal.
pub fn num1(v: f64) -> String {
    let s = format!("{v:.1}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_string() } else { s.to_string() }
}

/// A list section as (label, value) rows, sorted by label.
pub fn named<'a>(data: &'a GameData, rows: &'a [(String, f64)]) -> Vec<(&'a str, f64)> {
    let mut out: Vec<_> = rows.iter().map(|(k, v)| (data.name(k), *v)).collect();
    out.sort_by(|a, b| a.0.cmp(b.0));
    out
}

/// Machines to build: (machine name, count), sorted by name. Each recipe gets
/// its own machines, rounded up: 2.5 machines of a recipe means building 3
/// (two at 100% and one at 50%).
pub fn machine_rows<'a>(data: &'a GameData, plan: &Plan) -> Vec<(&'a str, u64)> {
    let mut counts: std::collections::BTreeMap<&str, u64> = Default::default();
    for (recipe, machines) in &plan.recipes_used {
        let Some(r) = data.recipes.get(recipe) else {
            continue;
        };
        let name = data
            .machines
            .get(&r.machine)
            .map_or(r.machine.as_str(), |m| m.name.as_str());
        *counts.entry(name).or_default() += crate::graph::machine_count(*machines);
    }
    counts.into_iter().collect()
}

/// Resource rows: (name, amount, percent of the limit).
pub fn resource_rows<'a>(
    data: &'a GameData,
    settings: &Settings,
    plan: &'a Plan,
) -> Vec<(&'a str, f64, Option<f64>)> {
    let mut out: Vec<_> = plan
        .resources_needed
        .iter()
        .map(|(k, v)| {
            let pct = settings
                .resource_limits
                .get(k)
                .filter(|l| **l > 0.0)
                .map(|l| v / l * 100.0);
            (data.name(k), *v, pct)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(b.0));
    out
}

/// Summary metrics, in display order.
pub fn summary(plan: &Plan) -> Vec<(&'static str, f64)> {
    vec![
        ("Power Used", plan.power_use),
        ("Items", plan.item_use),
        ("Buildings", plan.buildings),
        ("Resources", plan.resources),
        ("Buildings*", plan.buildings_scaled),
        ("Resources*", plan.resources_scaled),
    ]
}

/// The "Results" tab.
pub fn results_text(data: &GameData, settings: &Settings, plan: &Plan) -> String {
    let mut out = String::new();
    if !plan.maximized.is_empty() {
        out.push_str("Maximized:\n");
        for (key, v) in &plan.maximized {
            let _ = writeln!(out, "{}: {}", data.name(key), num(*v));
        }
        out.push('\n');
    }
    if settings.outputs.contains_key(POINTS) && !plan.maximized.iter().any(|(k, _)| k == POINTS) {
        let _ = writeln!(out, "Sink Points: {}\n", num1(plan.sink_points));
    }
    if !plan.items_input.is_empty() {
        out.push_str("Items Given:\n");
        for (name, v) in named(data, &plan.items_input) {
            let _ = writeln!(out, "{name}: {}", num(v));
        }
        out.push('\n');
    }
    out.push_str("Items Returned:\n");
    for (name, v) in named(data, &plan.items_output) {
        let _ = writeln!(out, "{name}: {}", num(v));
    }
    if plan.power_produced > 0.01 {
        let _ = writeln!(out, "\nNet Power Produced: {}", num(plan.net_power()));
        if plan.net_power().abs() > EPSILON {
            let _ = writeln!(
                out,
                "Resource*/Power Ratio: {}",
                num(plan.resources_scaled / plan.net_power())
            );
        }
    }
    out.push_str("\nResources:\n");
    for (name, v, pct) in resource_rows(data, settings, plan) {
        match pct {
            Some(p) => {
                let _ = writeln!(out, "{name}: {} ({}%)", num(v), num1(p));
            }
            None => {
                let _ = writeln!(out, "{name}: {}", num(v));
            }
        }
    }
    out.push_str("\nRecipes:\n");
    for (name, v) in named(data, &plan.recipes_used) {
        let _ = writeln!(out, "{name} [{}]", num(v));
    }
    out.push_str("\nMachines To Build:\n");
    for (name, n) in machine_rows(data, plan) {
        let _ = writeln!(out, "{name}: {n}");
    }
    out.push_str("\nItems In Production Chain:\n");
    for (name, v) in named(data, &plan.items_needed) {
        let _ = writeln!(out, "{name}: {}", num(v));
    }
    out.push('\n');
    for (label, v) in summary(plan) {
        let _ = writeln!(out, "{label}: {}", num1(v));
    }
    out
}

/// The "Products" tab: for each item, the recipes that consume it.
pub fn products_text(data: &GameData, plan: &Plan) -> String {
    let mut out = String::from("Products Map:\n");
    let mut flows: Vec<_> = plan.consumers.iter().collect();
    flows.sort_by(|a, b| data.name(&a.item).cmp(data.name(&b.item)));
    for flow in flows {
        let _ = writeln!(out, "\n{} ({})", data.name(&flow.item), num(flow.total));
        let mut rows: Vec<_> = flow.consumers.iter().collect();
        rows.sort_by(|a, b| data.name(&a.0).cmp(data.name(&b.0)));
        for (recipe, rate) in rows {
            let _ = writeln!(
                out,
                "{} -> {} [{}]",
                num(*rate),
                data.name(recipe),
                num(plan.machines(recipe))
            );
        }
    }
    out
}

/// The "Ingredients" tab: for each recipe, what it consumes.
pub fn ingredients_text(data: &GameData, plan: &Plan) -> String {
    let mut out = String::from("Ingredients Map:\n");
    let mut flows: Vec<_> = plan.ingredients.iter().collect();
    flows.sort_by(|a, b| data.name(&a.recipe).cmp(data.name(&b.recipe)));
    for flow in flows {
        let _ = writeln!(out, "\n{} [{}]", data.name(&flow.recipe), num(flow.machines));
        let mut rows: Vec<_> = flow.ingredients.iter().collect();
        rows.sort_by(|a, b| data.name(&a.0).cmp(data.name(&b.0)));
        for (item, rate) in rows {
            let _ = writeln!(out, "<- {}  {}", num(*rate), data.name(item));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::num;

    #[test]
    fn number_format() {
        assert_eq!(num(100.0), "100");
        assert_eq!(num(33.3333), "33.33");
        assert_eq!(num(0.5), "0.5");
        assert_eq!(num(-0.0001), "0");
    }
}
