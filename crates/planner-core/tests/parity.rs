//! Regression tests against the original Python/Pyomo/GLPK planner.
//!
//! Expected values were produced by running the original `main.py` with GLPK
//! 4.65 on `fixtures/data_1_0.json` (the game 1.0 data the Python tool shipped).

use std::path::Path;

use planner_core::settings::POINTS;
use planner_core::{GameData, Plan, Settings};

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn data() -> GameData {
    GameData::load(&fixture("data_1_0.json")).unwrap()
}

/// Loads a fixture with the resource weights the original derived from the limits.
fn load_settings(name: &str) -> Settings {
    let mut s = Settings::load(&fixture(name)).unwrap();
    s.resource_weights = s.weights_from_limits();
    s
}

fn default_settings() -> Settings {
    load_settings("default_settings.json")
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
fn resource_weights_price_resources() {
    let mut s = Settings::load(&fixture("default_settings.json")).unwrap();
    s.outputs.insert("Desc_Computer_C".into(), 5.0);
    s.resource_weights.insert("Desc_OreCopper_C".into(), 12.0);
    let plan = solve(&s);
    let expected: f64 = plan
        .resources_needed
        .iter()
        .map(|(k, v)| v * s.resource_weight(k))
        .sum();
    assert!(
        close(plan.resources_scaled, expected),
        "{} vs {expected}",
        plan.resources_scaled
    );

    // Pricier copper never makes the plan use more of it.
    let copper = |p: &Plan| {
        p.resources_needed
            .iter()
            .find(|(k, _)| k == "Desc_OreCopper_C")
            .map_or(0.0, |(_, v)| *v)
    };
    s.resource_weights.insert("Desc_OreCopper_C".into(), 1000.0);
    assert!(copper(&solve(&s)) <= copper(&plan) + 1e-6);
}

#[test]
fn machines_to_build() {
    let data = data();
    let mut s = default_settings();
    s.outputs.insert("Desc_ModularFrameHeavy_C".into(), 10.0);
    let plan = solve(&s);
    let rows = planner_core::report::machine_rows(&data, &plan);
    assert!(rows.windows(2).all(|w| w[0].0 < w[1].0), "{rows:?}");
    // Every recipe's machines, rounded up, are counted under its machine.
    let expected: u64 = plan.recipes_used.iter().map(|(_, m)| m.ceil() as u64).sum();
    assert_eq!(rows.iter().map(|(_, n)| n).sum::<u64>(), expected);
    assert!(
        rows.iter().any(|(name, n)| *name == "Manufacturer" && *n > 0),
        "{rows:?}"
    );
    let text = planner_core::report::results_text(&data, &s, &plan);
    assert!(text.contains("Machines To Build:"));
}

#[test]
fn maximize_motors() {
    let mut s = default_settings();
    s.outputs.insert("Desc_Motor_C".into(), 0.0);
    s.maximize = vec!["Desc_Motor_C".into()];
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
    let s = load_settings("max_power_settings.json");
    assert_eq!(s.maximize, vec!["Power_Produced".to_string()]);
    let plan = solve(&s);
    assert!(
        close(plan.power_produced, 2970531.4627),
        "{}",
        plan.power_produced
    );
    // The original then minimised power alone; now the lowest weighted cost
    // decides between equally powerful plans, so only the maximum is compared.
    assert_eq!(plan.maximized.len(), 1);
    assert!(close(plan.maximized[0].1, plan.power_produced));
}

#[test]
fn maximize_several_outputs() {
    let mut s = default_settings();
    s.outputs.insert("Desc_Computer_C".into(), 2.0);
    let motor = "Desc_Motor_C";
    let uranium = "Desc_NuclearFuelRod_C";
    s.maximize = vec![motor.into(), uranium.into()];
    let both = solve(&s);
    assert!(close(output(&both, "Desc_Computer_C"), 2.0));

    // Each alone can do at least as well as when sharing.
    s.maximize = vec![uranium.into()];
    let rods = output(&solve(&s), uranium);
    s.maximize = vec![motor.into()];
    let motors = output(&solve(&s), motor);
    let (m, r) = (output(&both, motor), output(&both, uranium));
    println!("both: {m} motors, {r} rods; alone: {motors} motors, {rods} rods");
    assert!(m > 0.0 && r > 0.0);
    assert!(m <= motors * (1.0 + 1e-6) && r <= rods * (1.0 + 1e-6));
    // Fuel rods run out of uranium long before motors run out of iron and copper,
    // so the rods stop where they must and the motors keep rising past them.
    assert!(m > r * 1.5, "{m} motors vs {r} rods");
    assert_eq!(both.maximized.len(), 2);
}

#[test]
fn maximize_sink_points() {
    let mut s = default_settings();
    s.maximize = vec![POINTS.into()];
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

    check_layouts(&g);
}

/// Both layouts: no two nodes overlap; subfactory boxes hold their members,
/// do not overlap each other and do not cover other nodes.
fn check_layouts(g: &planner_core::graph::Graph) {
    use planner_core::graph;
    for grouped in [false, true] {
        let lay = g.layout(grouped);
        let rects: Vec<_> = (0..g.nodes.len()).map(|i| lay.node_rect(g, i)).collect();
        for (i, a) in rects.iter().enumerate() {
            assert!(a.x >= 0.0 && a.y >= 0.0);
            for (j, b) in rects.iter().enumerate().skip(i + 1) {
                assert!(
                    !a.overlaps(b),
                    "grouped={grouped}: {} overlaps {}",
                    g.nodes[i].title,
                    g.nodes[j].title
                );
            }
        }
        let boxes: Vec<_> = (0..g.groups.len()).map(|gi| lay.group_rect(g, gi)).collect();
        assert_eq!(boxes.iter().all(Option::is_some), grouped || g.groups.is_empty());
        for (gi, b) in boxes.iter().enumerate() {
            let Some(b) = b else { continue };
            for (i, r) in rects.iter().enumerate() {
                if g.nodes[i].group == Some(gi) {
                    assert!(b.contains(r));
                } else {
                    assert!(
                        !b.overlaps(r),
                        "{} covers {}",
                        g.groups[gi].title,
                        g.nodes[i].title
                    );
                }
            }
            for (gj, c) in boxes.iter().enumerate().skip(gi + 1) {
                let c = c.unwrap();
                assert!(
                    !b.overlaps(&c),
                    "{} overlaps {}",
                    g.groups[gi].title,
                    g.groups[gj].title
                );
            }
        }
        for e in 0..g.edges.len() {
            let (x, y) = lay.label_position(g, e);
            assert!(x.is_finite() && y.is_finite());
            // Paths are joined up, from the source to just short of the target.
            let path = lay.path(g, e);
            let (sx, sy) = lay.start(g, e);
            let (ex, ey) = lay.end(g, e);
            let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6;
            assert!(near(path[0][0], (sx, sy)));
            assert!(near(path[path.len() - 1][3], (ex - graph::ARROW_LENGTH, ey)));
            for pair in path.windows(2) {
                assert!(near(pair[0][3], pair[1][0]));
            }
        }
    }
}

#[test]
fn subfactories_partition_the_recipes() {
    use planner_core::graph::{self, Link, NodeKind};
    let data = data();
    let mut s = default_settings();
    s.outputs.insert("Desc_ModularFrameHeavy_C".into(), 10.0);
    s.outputs.insert("Desc_Computer_C".into(), 5.0);
    let plan = planner_core::optimize(&data, &s).unwrap();
    let g = graph::build(&data, &s, &plan);

    assert!(g.groups.len() > 1, "{}", g.groups.len());
    for (i, n) in g.nodes.iter().enumerate() {
        match n.kind {
            NodeKind::Recipe => assert!(n.group.is_some(), "{} has no subfactory", n.title),
            NodeKind::Product | NodeKind::Byproduct | NodeKind::Sink | NodeKind::Power => {
                assert!(n.group.is_none())
            }
            _ => {}
        }
        if let Some(gi) = n.group {
            assert!(g.groups[gi].members.contains(&i));
        }
    }
    let members: usize = g.groups.iter().map(|gr| gr.members.len()).sum();
    assert_eq!(members, g.nodes.iter().filter(|n| n.group.is_some()).count());

    // Each requested product has a subfactory named after it.
    for title in ["Heavy Modular Frame", "Computer"] {
        assert!(
            g.groups.iter().any(|gr| gr.title == title),
            "no {title} subfactory"
        );
    }

    // Details link to real nodes and groups; machine totals add up.
    for d in g
        .nodes
        .iter()
        .map(|n| &n.details)
        .chain(g.groups.iter().map(|gr| &gr.details))
    {
        assert!(!d.title.is_empty());
        for row in d.sections.iter().flat_map(|s| &s.rows) {
            match row.link {
                Some(Link::Node(i)) => assert!(i < g.nodes.len()),
                Some(Link::Group(gi)) => assert!(gi < g.groups.len()),
                None => {}
            }
        }
    }
    let machines = |d: &graph::Details| -> u64 {
        d.sections[0]
            .rows
            .iter()
            .find(|r| r.label == "Machines")
            .map(|r| r.value.parse().unwrap())
            .unwrap()
    };
    let in_groups: u64 = g.groups.iter().map(|gr| machines(&gr.details)).sum();
    let in_plan: u64 = plan
        .recipes_used
        .iter()
        .map(|(_, m)| graph::machine_count(*m))
        .sum();
    assert_eq!(in_groups, in_plan);

    check_layouts(&g);
}

#[test]
fn moving_nodes_updates_the_layout() {
    let data = data();
    let mut s = default_settings();
    s.outputs.insert("Desc_ModularFrameHeavy_C".into(), 10.0);
    let plan = planner_core::optimize(&data, &s).unwrap();
    let g = planner_core::graph::build(&data, &s, &plan);
    let mut lay = g.layout(true);
    let gi = 0;
    let before = lay.group_rect(&g, gi).unwrap();
    let members = g.groups[gi].members.clone();
    let (dx, dy) = lay.translate(&g, &members, 500.0, 250.0);
    assert_eq!((dx, dy), (500.0, 250.0));
    let after = lay.group_rect(&g, gi).unwrap();
    assert!((after.x - before.x - 500.0).abs() < 1e-9 && (after.y - before.y - 250.0).abs() < 1e-9);
    // Nothing moves off the top-left of the canvas.
    lay.translate(&g, &members, -1e6, -1e6);
    let r = lay.group_rect(&g, gi).unwrap();
    assert!(r.x.abs() < 1e-9 && r.y.abs() < 1e-9, "{r:?}");
    let (w, h) = lay.size(&g);
    assert!(w > 0.0 && h > 0.0);
}

#[test]
fn graph_handles_large_plans() {
    let data = data();
    let mut s = default_settings();
    s.maximize = vec![POINTS.into()];
    let plan = planner_core::optimize(&data, &s).unwrap();
    let started = std::time::Instant::now();
    let g = planner_core::graph::build(&data, &s, &plan);
    assert!(g.nodes.len() > 100);
    g.layout(false);
    g.layout(true);
    assert!(started.elapsed().as_secs_f64() < 2.0, "{:?}", started.elapsed());
}

#[test]
fn layouts_aim_for_the_golden_ratio() {
    let data = data();
    let mut hmf = default_settings();
    hmf.outputs.insert("Desc_ModularFrameHeavy_C".into(), 10.0);
    hmf.outputs.insert("Desc_Computer_C".into(), 5.0);
    let mut sink = default_settings();
    sink.maximize = vec![POINTS.into()];
    for s in [hmf, sink] {
        let plan = planner_core::optimize(&data, &s).unwrap();
        let g = planner_core::graph::build(&data, &s, &plan);
        for grouped in [false, true] {
            let (w, h) = g.layout(grouped).size(&g);
            println!("ASPECT grouped={grouped} {w:.0} x {h:.0} = {:.2}", w / h);
            assert!((1.0..2.6).contains(&(w / h)), "grouped={grouped}: {w} x {h}");
        }
        check_layouts(&g);
    }
}
