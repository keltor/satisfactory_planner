//! Regression tests against the original Python/Pyomo/GLPK planner.
//!
//! Expected values were produced by running the original `main.py` with GLPK
//! 4.65 on `fixtures/data_1_0.json` (the game 1.0 data the Python tool shipped).

use std::path::Path;

use planner_core::{GameData, Objective, Plan, Settings};

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn data() -> GameData {
    GameData::load(&fixture("data_1_0.json")).unwrap()
}

fn default_settings() -> Settings {
    Settings::load(&fixture("default_settings.json")).unwrap()
}

/// Metrics in the order the original reported them.
struct Expected {
    power_use: f64,
    item_use: f64,
    buildings: f64,
    resources: f64,
    buildings_scaled: f64,
    resources_scaled: f64,
    sink_points: f64,
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-3 * a.abs().max(1.0)
}

/// In "minimise cost" mode several plans can tie; compare the weighted cost.
fn assert_same_cost(settings: &Settings, plan: &Plan, e: &Expected) {
    let w = settings.weights;
    let cost = |p: f64, i: f64, b: f64, r: f64, bs: f64, rs: f64| {
        p * w.power_use
            + i * w.item_use
            + b * w.building_use
            + r * w.resource_use
            + bs * w.buildings_scaled
            + rs * w.resources_scaled
    };
    let expected = cost(
        e.power_use,
        e.item_use,
        e.buildings,
        e.resources,
        e.buildings_scaled,
        e.resources_scaled,
    );
    let actual = cost(
        plan.power_use,
        plan.item_use,
        plan.buildings,
        plan.resources,
        plan.buildings_scaled,
        plan.resources_scaled,
    );
    assert!(
        close(expected, actual),
        "weighted cost: expected {expected}, got {actual}"
    );
    assert!(
        close(e.sink_points, plan.sink_points),
        "sink points {}",
        plan.sink_points
    );
}

fn solve(settings: &Settings) -> Plan {
    planner_core::optimize(&data(), settings).unwrap()
}

fn output(plan: &Plan, item: &str) -> f64 {
    plan.items_output
        .iter()
        .find(|(k, _)| k == item)
        .map_or(0.0, |(_, v)| *v)
}

#[test]
fn iron_plate_100() {
    let mut s = default_settings();
    s.outputs.insert("Desc_IronPlate_C".into(), 100.0);
    let plan = solve(&s);
    let e = Expected {
        power_use: 54.8933,
        item_use: 221.6667,
        buildings: 2.4556,
        resources: 45.0,
        buildings_scaled: 2.4556,
        resources_scaled: 25.6534,
        sink_points: 600.0,
    };
    assert_same_cost(&s, &plan, &e);
    assert!(close(output(&plan, "Desc_IronPlate_C"), 100.0));
}

#[test]
fn heavy_modular_frame_10() {
    let mut s = default_settings();
    s.outputs.insert("Desc_ModularFrameHeavy_C".into(), 10.0);
    let e = Expected {
        power_use: 1056.9133,
        item_use: 2833.7729,
        buildings: 56.1482,
        resources: 889.6586,
        buildings_scaled: 50.1844,
        resources_scaled: 730.5779,
        sink_points: 108000.0,
    };
    assert_same_cost(&s, &solve(&s), &e);
}

#[test]
fn computer_with_supplied_ingots() {
    let mut s = default_settings();
    s.outputs.insert("Desc_Computer_C".into(), 5.0);
    s.inputs.insert("Desc_IronIngot_C".into(), 200.0);
    let plan = solve(&s);
    let e = Expected {
        power_use: 226.1276,
        item_use: 549.9694,
        buildings: 7.7636,
        resources: 139.0806,
        buildings_scaled: 8.2278,
        resources_scaled: 167.8404,
        sink_points: 42160.0,
    };
    assert_same_cost(&s, &plan, &e);
    assert_eq!(plan.items_input, vec![("Desc_IronIngot_C".to_string(), 200.0)]);
}

#[test]
fn plutonium_rod_penalty() {
    let mut s = default_settings();
    s.outputs.insert("Desc_IronPlate_C".into(), 10.0);
    s.penalize_plutonium_rods = true;
    let e = Expected {
        power_use: 5.4893,
        item_use: 22.1667,
        buildings: 0.2456,
        resources: 4.5,
        buildings_scaled: 0.2456,
        resources_scaled: 2.5653,
        sink_points: 60.0,
    };
    assert_same_cost(&s, &solve(&s), &e);
}

#[test]
fn maximize_motors() {
    let mut s = default_settings();
    s.outputs.insert("Desc_Motor_C".into(), 0.0);
    s.max_item = Objective::MaximizeItem("Desc_Motor_C".into());
    let plan = solve(&s);
    assert!(
        close(output(&plan, "Desc_Motor_C"), 23179.076),
        "{}",
        output(&plan, "Desc_Motor_C")
    );
    assert!(close(plan.power_use, 692215.5104), "{}", plan.power_use);
}

#[test]
fn maximize_power() {
    let s = Settings::load(&fixture("max_power_settings.json")).unwrap();
    assert_eq!(s.max_item, Objective::MaximizeItem("Power_Produced".into()));
    let plan = solve(&s);
    assert!(
        close(plan.power_produced, 2970531.4627),
        "{}",
        plan.power_produced
    );
    assert!(close(plan.power_use, 615540.3201), "{}", plan.power_use);
}

#[test]
fn maximize_sink_points() {
    let mut s = default_settings();
    s.max_item = Objective::MaximizeSinkPoints;
    let plan = solve(&s);
    assert!(close(plan.sink_points, 291930401.7336), "{}", plan.sink_points);
    assert!(close(plan.power_use, 927222.728), "{}", plan.power_use);
}

#[test]
fn world_items_need_inputs() {
    // Biomass from Leaves is enabled, but Leaves must be supplied.
    let mut s = default_settings();
    s.recipes_off.clear();
    s.outputs.insert("Desc_GenericBiomass_C".into(), 10.0);
    s.recipes_off.extend(
        data()
            .recipes
            .keys()
            .filter(|k| k.starts_with("Recipe_Biomass") && *k != "Recipe_Biomass_Leaves_C")
            .cloned(),
    );
    assert!(matches!(
        planner_core::optimize(&data(), &s),
        Err(planner_core::Error::Infeasible)
    ));

    s.inputs.insert("Desc_Leaves_C".into(), 1000.0);
    let plan = solve(&s);
    let leaves = plan
        .items_needed
        .iter()
        .find(|(k, _)| k == "Desc_Leaves_C")
        .map(|(_, v)| *v);
    assert!(leaves.is_some_and(|v| v > 0.0 && v <= 1000.0 + 1e-6));
}

#[test]
fn unknown_output_is_an_error() {
    let mut s = default_settings();
    s.outputs.insert("Desc_NotAThing_C".into(), 1.0);
    assert!(matches!(
        planner_core::optimize(&data(), &s),
        Err(planner_core::Error::UnknownItem(_))
    ));
}

#[test]
fn graph_flows_balance() {
    use planner_core::graph::{self, NodeKind};
    let data = data();
    let mut s = default_settings();
    s.outputs.insert("Desc_ModularFrameHeavy_C".into(), 10.0);
    let plan = planner_core::optimize(&data, &s).unwrap();
    let g = graph::build(&data, &s, &plan);

    // One node per recipe, resource and output.
    let count = |k: NodeKind| g.nodes.iter().filter(|n| n.kind == k).count();
    assert_eq!(count(NodeKind::Recipe), plan.recipes_used.len());
    assert_eq!(count(NodeKind::Resource), plan.resources_needed.len());
    assert_eq!(count(NodeKind::Product), 1);

    // Flow into the product equals what was asked for.
    let product = g.nodes.iter().position(|n| n.kind == NodeKind::Product).unwrap();
    let into: f64 = g.edges.iter().filter(|e| e.to == product).map(|e| e.rate).sum();
    assert!((into - 10.0).abs() < 1e-6, "{into}");

    // Flow out of each resource equals its extraction.
    for (key, amount) in &plan.resources_needed {
        let node = g.nodes.iter().position(|n| &n.key == key).unwrap();
        let out: f64 = g.edges.iter().filter(|e| e.from == node).map(|e| e.rate).sum();
        assert!(
            (out - amount).abs() < 1e-6 * amount.max(1.0),
            "{key}: {out} vs {amount}"
        );
    }

    // Edges go left to right except around cycles; nodes in a column don't overlap.
    for a in &g.nodes {
        for b in &g.nodes {
            if !std::ptr::eq(a, b) && a.layer == b.layer {
                assert!(
                    a.y + a.height <= b.y + 0.01 || b.y + b.height <= a.y + 0.01,
                    "{} overlaps {}",
                    a.title,
                    b.title
                );
            }
        }
    }
}

#[test]
fn graph_handles_large_plans() {
    let data = data();
    let mut s = default_settings();
    s.max_item = Objective::MaximizeSinkPoints;
    let plan = planner_core::optimize(&data, &s).unwrap();
    let started = std::time::Instant::now();
    let g = planner_core::graph::build(&data, &s, &plan);
    assert!(g.nodes.len() > 100);
    assert!(started.elapsed().as_secs_f64() < 2.0, "{:?}", started.elapsed());
}
