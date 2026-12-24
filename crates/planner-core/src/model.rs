//! The linear program: which recipes to run, and how many machines of each,
//! to meet the requested outputs within the resource limits.
//!
//! This is a port of the original Pyomo model (`model.py` / `main.py`) and
//! keeps its formulation, with one change: items found only in the world
//! (Wood, Leaves, Mycelia, creature remains, Power Slugs, FICSMAS Gifts) are
//! limited to what the settings supply as inputs. The original treated them
//! as free and unlimited except when maximising sink points.
//!
//! For each item (resources included) the model has:
//! * `n` — fixed amount supplied from outside (settings inputs),
//! * `x` — amount left over / delivered (fixed for requested outputs),
//! * `i` — total amount flowing through the factory,
//!
//! and for each recipe `r`, the number of machines at 100% clock. Every rate is
//! per minute. Balances: `i = x + consumed` for every item, and
//! `i = n + produced` for items some recipe produces. Raw resources are
//! capped by their limits, and world-only items by `n`.

use std::collections::HashMap;

use good_lp::{
    Constraint, Expression, ProblemVariables, ResolutionError, Solution, SolutionStatus, SolverModel,
    Variable, variable,
};
use indexmap::{IndexMap, IndexSet};

use crate::Error;
use crate::data::{GameData, POWER_ITEM};
use crate::settings::{POINTS, Settings};

/// Values below this are treated as zero when reporting.
pub const EPSILON: f64 = 0.001;

/// MW drawn per resource unit/min to account for miners, extractors and pumps.
pub(crate) const EXTRACTION_POWER_PER_UNIT: f64 = 0.168;

/// Objective weight on the maximised outputs; large enough to dominate the other
/// terms of a maximising pass (only the nuclear waste penalty is larger).
const MAXIMIZE_WEIGHT: f64 = 99_999.0;

/// A maximised output may end this much (relatively) below the best found, so
/// solver round-off never makes the final, lowest-cost pass infeasible.
const MAXIMIZE_SLACK: f64 = 1e-7;

/// Exponent for the "buildings scaled" cost: (inputs + outputs - 1)^log2(3) / 3,
/// so one full Manufacturer = 3 Assemblers = 9 Constructors.
const BUILDING_COMPLEXITY_EXP: f64 = 1.584963;

/// Nuclear by-products that should be sunk or processed, never left over.
const WASTE_ITEMS: [&str; 6] = [
    "Desc_NuclearWaste_C",
    "Desc_NonFissibleUranium_C",
    "Desc_PlutoniumPellet_C",
    "Desc_PlutoniumCell_C",
    "Desc_PlutoniumWaste_C",
    "Desc_Ficsonium_C",
];
const PLUTONIUM_ROD: &str = "Desc_PlutoniumFuelRod_C";

/// Which LP solver to use.
/// The default is HiGHS when built with the `highs` feature, else microlp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backend {
    /// Pure-Rust simplex (always available).
    #[cfg_attr(not(feature = "highs"), default)]
    MicroLp,
    /// HiGHS (needs the `highs` cargo feature).
    #[cfg(feature = "highs")]
    #[default]
    Highs,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::MicroLp => "microlp",
            #[cfg(feature = "highs")]
            Backend::Highs => "HiGHS",
        }
    }
}

/// A solved production plan. Keys are item/recipe keys; use
/// [`GameData::name`] for display names.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// Maximised outputs (item keys, or [`POINTS`]) and the amount per minute reached.
    pub maximized: Vec<(String, f64)>,
    /// The weighted cost of the plan.
    pub objective_value: f64,
    pub sink_points: f64,
    /// Total MW produced by generators.
    pub power_produced: f64,
    /// MW used by machines plus resource extraction.
    pub power_use: f64,
    pub item_use: f64,
    pub buildings: f64,
    pub resources: f64,
    pub buildings_scaled: f64,
    pub resources_scaled: f64,
    /// Supplied inputs (`n`).
    pub items_input: Vec<(String, f64)>,
    /// Outputs and leftovers (`x`).
    pub items_output: Vec<(String, f64)>,
    /// Raw resources extracted (`i` for limited resources).
    pub resources_needed: Vec<(String, f64)>,
    /// Everything else flowing through the factory (`i`).
    pub items_needed: Vec<(String, f64)>,
    /// Recipe -> machine count at 100% clock.
    pub recipes_used: Vec<(String, f64)>,
    /// For each item in the chain, which recipes consume it and how fast.
    pub consumers: Vec<ItemFlow>,
    /// For each recipe used, what it consumes and how fast.
    pub ingredients: Vec<RecipeFlow>,
}

#[derive(Debug, Clone)]
pub struct ItemFlow {
    pub item: String,
    pub total: f64,
    /// (recipe, amount/min consumed)
    pub consumers: Vec<(String, f64)>,
}

#[derive(Debug, Clone)]
pub struct RecipeFlow {
    pub recipe: String,
    pub machines: f64,
    /// (item, amount/min consumed)
    pub ingredients: Vec<(String, f64)>,
}

impl Plan {
    /// Net power: produced minus used. Only meaningful when generators run.
    pub fn net_power(&self) -> f64 {
        self.power_produced - self.power_use
    }

    pub fn machines(&self, recipe: &str) -> f64 {
        self.recipes_used
            .iter()
            .find(|(r, _)| r == recipe)
            .map_or(0.0, |(_, v)| *v)
    }
}

/// Builds and solves the model with the default backend.
pub fn optimize(data: &GameData, settings: &Settings) -> Result<Plan, Error> {
    optimize_with(data, settings, Backend::default())
}

pub fn optimize_with(data: &GameData, settings: &Settings, backend: Backend) -> Result<Plan, Error> {
    let model = Model::build(data, settings)?;
    let floors = model.maximize(backend)?;
    let values = model.solve(&model.objective, &floors, backend)?;
    Ok(model.extract(data, settings, &values))
}

/// Which item sets the model ranges over.
struct ItemSets {
    resources: IndexSet<String>,
    /// Non-resource items some recipe produces.
    products: IndexSet<String>,
    /// Resources, products and ingredients.
    all: IndexSet<String>,
}

impl ItemSets {
    fn new(data: &GameData) -> Self {
        let resources: IndexSet<String> = data.resources.keys().cloned().collect();
        let mut products = IndexSet::new();
        let mut ingredients = IndexSet::new();
        for recipe in data.recipes.values() {
            products.extend(
                recipe
                    .products
                    .iter()
                    .filter(|p| !resources.contains(&p.item))
                    .map(|p| p.item.clone()),
            );
            ingredients.extend(
                recipe
                    .ingredients
                    .iter()
                    .filter(|p| !resources.contains(&p.item))
                    .map(|p| p.item.clone()),
            );
        }
        let mut all = resources.clone();
        all.extend(products.iter().cloned());
        all.extend(ingredients);
        Self {
            resources,
            products,
            all,
        }
    }

    /// Ingredients that no recipe produces and that are not raw resources.
    fn world_only(&self) -> impl Iterator<Item = &String> {
        self.all
            .iter()
            .filter(|k| !self.products.contains(*k) && !self.resources.contains(*k))
    }
}

struct Model {
    vars: ProblemVariables,
    objective: Expression,
    constraints: Vec<Constraint>,
    /// Recipe key -> machine-count variable (enabled recipes only).
    r: IndexMap<String, Variable>,
    /// Item key -> leftover/output amount (a variable, or a constant if fixed).
    x: IndexMap<String, Expression>,
    /// Item key -> total flow.
    i: IndexMap<String, Expression>,
    metrics: Metrics,
    sets: ItemSets,
    /// Outputs to maximise: key and amount per minute.
    targets: Vec<(String, Expression)>,
    /// Weighted penalty for leftover nuclear waste.
    waste: Expression,
}

struct Metrics {
    power_use: Expression,
    item_use: Expression,
    building_use: Expression,
    resource_use: Expression,
    buildings_scaled: Expression,
    resources_scaled: Expression,
    sink_points: Expression,
}

impl Model {
    fn build(data: &GameData, settings: &Settings) -> Result<Self, Error> {
        let sets = ItemSets::new(data);
        let mut vars = ProblemVariables::new();
        let mut constraints = Vec::new();

        // Machines per enabled recipe.
        let off: IndexSet<&str> = settings.recipes_off.iter().map(String::as_str).collect();
        let r: IndexMap<String, Variable> = data
            .recipes
            .keys()
            .filter(|k| !off.contains(k.as_str()))
            .map(|k| (k.clone(), vars.add(variable().min(0))))
            .collect();

        // Outputs: fixed amounts, except the ones being maximised.
        let maximized = |item: &str| settings.maximize.iter().any(|m| m == item);
        for item in settings.outputs.keys().chain(&settings.maximize) {
            if item != POINTS && !sets.all.contains(item) {
                return Err(Error::UnknownItem(item.clone()));
            }
        }
        let x: IndexMap<String, Expression> = sets
            .all
            .iter()
            .map(|item| {
                let fixed = settings.outputs.get(item).filter(|_| !maximized(item));
                let expr = match fixed {
                    Some(&amount) => Expression::from(amount),
                    None => Expression::from(vars.add(variable().min(0))),
                };
                (item.clone(), expr)
            })
            .collect();

        // Produced and consumed rates per item.
        let mut produced: HashMap<&str, Expression> = HashMap::new();
        let mut consumed: HashMap<&str, Expression> = HashMap::new();
        for (key, &var) in &r {
            let recipe = &data.recipes[key];
            let rate = recipe.crafts_per_minute();
            for p in &recipe.products {
                produced.entry(&p.item).or_default().add_mul(p.amount * rate, var);
            }
            for p in &recipe.ingredients {
                consumed.entry(&p.item).or_default().add_mul(p.amount * rate, var);
            }
        }

        // i = x + consumed, for every item.
        let i: IndexMap<String, Expression> = sets
            .all
            .iter()
            .map(|item| {
                let mut flow = x[item].clone();
                if let Some(c) = consumed.get(item.as_str()) {
                    flow += c.clone();
                }
                (item.clone(), flow)
            })
            .collect();

        // i = n + produced, for producible items.
        for item in &sets.products {
            let mut supply = Expression::from(settings.inputs.get(item).copied().unwrap_or(0.0));
            if let Some(p) = produced.get(item.as_str()) {
                supply += p.clone();
            }
            constraints.push(supply.eq(i[item].clone()));
        }

        // World-only items (ingredients no recipe makes): only what is supplied.
        for item in sets.world_only() {
            let supplied = settings.inputs.get(item).copied().unwrap_or(0.0);
            constraints.push(i[item].clone().leq(supplied));
        }

        for (resource, &limit) in &settings.resource_limits {
            if let Some(flow) = i.get(resource) {
                constraints.push(flow.clone().leq(limit));
            }
        }

        let metrics = Metrics::build(data, settings, &sets, &r, &x, &i);
        if let Some(&points) = settings.outputs.get(POINTS)
            && !maximized(POINTS)
        {
            constraints.push(metrics.sink_points.clone().geq(points));
        }
        let mut targets = Vec::new();
        for key in &settings.maximize {
            if targets.iter().any(|(k, _)| k == key) {
                continue;
            }
            let amount = if key == POINTS {
                metrics.sink_points.clone()
            } else {
                x[key].clone()
            };
            targets.push((key.clone(), amount));
        }

        // Objective.
        let mut waste = Expression::default();
        for item in WASTE_ITEMS {
            if let Some(e) = x.get(item) {
                waste += e.clone();
            }
        }
        if settings.penalize_plutonium_rods
            && let Some(e) = x.get(PLUTONIUM_ROD)
        {
            waste += e.clone() / 10.0;
        }
        let w = &settings.weights;
        let waste = waste * w.nuclear_waste;
        let objective = waste.clone()
            + metrics.power_use.clone() * w.power_use
            + metrics.item_use.clone() * w.item_use
            + metrics.building_use.clone() * w.building_use
            + metrics.resource_use.clone() * w.resource_use
            + metrics.buildings_scaled.clone() * w.buildings_scaled
            + metrics.resources_scaled.clone() * w.resources_scaled;

        Ok(Self {
            vars,
            objective,
            constraints,
            r,
            x,
            i,
            metrics,
            sets,
            targets,
            waste,
        })
    }

    /// Finds how much of each maximised output the limits allow, and returns
    /// constraints that hold them there for the final, lowest-cost pass.
    ///
    /// Several outputs are raised together at the same rate per minute. When
    /// some can go no higher, they stay where they are and the rest keep rising,
    /// so no output is held back by another that has hit its limit.
    fn maximize(&self, backend: Backend) -> Result<Vec<Constraint>, Error> {
        let floor = |amount: &Expression, level: f64| {
            amount
                .clone()
                .geq(level * (1.0 - MAXIMIZE_SLACK) - MAXIMIZE_SLACK)
        };
        let mut floors: Vec<Constraint> = Vec::new();
        let mut open: Vec<&Expression> = self.targets.iter().map(|(_, e)| e).collect();
        while !open.is_empty() {
            // Raise every open output to at least t, with t as high as possible.
            let mut vars = self.vars.clone();
            let t = vars.add(variable().min(0));
            let mut extra = floors.clone();
            extra.extend(open.iter().map(|e| (*e).clone().geq(t)));
            let goal = self.waste.clone() - Expression::from(t) * MAXIMIZE_WEIGHT;
            let level = self.solve_with(vars, &goal, &extra, backend)?.value(t);

            if open.len() == 1 {
                floors.push(floor(open[0], level));
                break;
            }
            // Which outputs can still rise while the others stay at `level`?
            let at_level: Vec<Constraint> = open.iter().map(|e| floor(e, level)).collect();
            let mut rising = Vec::new();
            let mut stuck = Vec::new();
            for (j, amount) in open.iter().enumerate() {
                let mut extra = floors.clone();
                extra.extend(
                    at_level
                        .iter()
                        .enumerate()
                        .filter(|(k, _)| *k != j)
                        .map(|(_, c)| c.clone()),
                );
                let goal = self.waste.clone() - (*amount).clone() * MAXIMIZE_WEIGHT;
                let values = self.solve_with(self.vars.clone(), &goal, &extra, backend)?;
                let best = amount.eval_with(&values);
                if best > level * (1.0 + 1e-6) + 1e-6 {
                    rising.push(*amount);
                } else {
                    stuck.push(*amount);
                }
            }
            if stuck.is_empty() {
                // Only round-off can get here; settle for the common level.
                stuck = std::mem::take(&mut rising);
            }
            floors.extend(stuck.iter().map(|e| floor(e, level)));
            open = rising;
        }
        Ok(floors)
    }

    fn solve(&self, objective: &Expression, extra: &[Constraint], backend: Backend) -> Result<Values, Error> {
        self.solve_with(self.vars.clone(), objective, extra, backend)
    }

    fn solve_with(
        &self,
        vars: ProblemVariables,
        objective: &Expression,
        extra: &[Constraint],
        backend: Backend,
    ) -> Result<Values, Error> {
        // good_lp consumes the problem; the model is cheap to clone.
        let all: Vec<Variable> = vars.iter_variables_with_def().map(|(v, _)| v).collect();
        let problem = vars.minimise(objective.clone());
        let constraints = self.constraints.iter().chain(extra).cloned();
        let result = match backend {
            Backend::MicroLp => {
                let solution = problem.using(good_lp::microlp).with_all(constraints).solve();
                solution.map(|s| Values::capture(&s, &all))
            }
            #[cfg(feature = "highs")]
            Backend::Highs => {
                let solution = problem.using(good_lp::highs).with_all(constraints).solve();
                solution.map(|s| Values::capture(&s, &all))
            }
        };
        result.map_err(|e| match e {
            ResolutionError::Infeasible => Error::Infeasible,
            ResolutionError::Unbounded => Error::Unbounded,
            other => Error::Solver(other.to_string()),
        })
    }

    fn extract(&self, data: &GameData, settings: &Settings, values: &Values) -> Plan {
        let eval = |e: &Expression| e.eval_with(values);
        let positive = |key: &str, v: f64| (v > EPSILON).then(|| (key.to_string(), v));

        let r_val: IndexMap<&str, f64> = self
            .r
            .iter()
            .map(|(k, &v)| (k.as_str(), values.value(v)))
            .collect();
        let i_val: IndexMap<&str, f64> = self.i.iter().map(|(k, e)| (k.as_str(), eval(e))).collect();

        let used: Vec<(&str, f64)> = r_val
            .iter()
            .filter(|(_, v)| **v > EPSILON)
            .map(|(k, v)| (*k, *v))
            .collect();

        let consumers = i_val
            .iter()
            .filter(|(_, v)| **v > EPSILON)
            .map(|(item, &total)| ItemFlow {
                item: item.to_string(),
                total,
                consumers: used
                    .iter()
                    .flat_map(|&(rk, machines)| {
                        let recipe = &data.recipes[rk];
                        recipe
                            .ingredients
                            .iter()
                            .filter(|ing| ing.item == *item)
                            .map(move |ing| {
                                (rk.to_string(), recipe.crafts_per_minute() * ing.amount * machines)
                            })
                    })
                    .collect(),
            })
            .collect();

        let ingredients = used
            .iter()
            .map(|&(rk, machines)| {
                let recipe = &data.recipes[rk];
                RecipeFlow {
                    recipe: rk.to_string(),
                    machines,
                    ingredients: recipe
                        .ingredients
                        .iter()
                        .map(|ing| {
                            (
                                ing.item.clone(),
                                recipe.crafts_per_minute() * ing.amount * machines,
                            )
                        })
                        .collect(),
                }
            })
            .collect();

        let limited = |k: &str| settings.resource_limits.contains_key(k);
        let m = &self.metrics;
        let sink_points = eval(&m.sink_points);
        let power_use = eval(&m.power_use);
        Plan {
            maximized: self.targets.iter().map(|(k, e)| (k.clone(), eval(e))).collect(),
            objective_value: eval(&self.objective),
            sink_points,
            power_produced: self.x.get(POWER_ITEM).map_or(0.0, eval),
            power_use,
            item_use: eval(&m.item_use),
            buildings: eval(&m.building_use),
            resources: eval(&m.resource_use),
            buildings_scaled: eval(&m.buildings_scaled),
            resources_scaled: eval(&m.resources_scaled),
            items_input: settings
                .inputs
                .iter()
                .filter(|(k, _)| self.sets.all.contains(*k))
                .filter_map(|(k, &v)| positive(k, v))
                .collect(),
            items_output: self.x.iter().filter_map(|(k, e)| positive(k, eval(e))).collect(),
            resources_needed: i_val
                .iter()
                .filter(|(k, _)| limited(k))
                .filter_map(|(k, &v)| positive(k, v))
                .collect(),
            items_needed: i_val
                .iter()
                .filter(|(k, _)| !limited(k))
                .filter_map(|(k, &v)| positive(k, v))
                .collect(),
            recipes_used: used.iter().map(|&(k, v)| (k.to_string(), v)).collect(),
            consumers,
            ingredients,
        }
    }
}

impl Metrics {
    fn build(
        data: &GameData,
        settings: &Settings,
        sets: &ItemSets,
        r: &IndexMap<String, Variable>,
        x: &IndexMap<String, Expression>,
        i: &IndexMap<String, Expression>,
    ) -> Self {
        let mut power_use = Expression::default();
        let mut building_use = Expression::default();
        let mut buildings_scaled = Expression::default();
        for (key, &var) in r {
            let recipe = &data.recipes[key];
            power_use.add_mul(recipe.power_use, var);
            building_use.add_mul(1.0, var);
            let ports = (recipe.ingredients.len() + recipe.products.len()) as f64 - 1.0;
            buildings_scaled.add_mul(ports.powf(BUILDING_COMPLEXITY_EXP) / 3.0, var);
        }

        let mut item_use = Expression::default();
        for (item, flow) in i {
            if sets.resources.contains(item) {
                power_use += flow.clone() * EXTRACTION_POWER_PER_UNIT;
            }
            if !item.starts_with(POWER_ITEM) {
                item_use += flow.clone();
            }
        }

        let mut resource_use = Expression::default();
        for resource in settings.resource_limits.keys() {
            if let Some(flow) = i.get(resource) {
                resource_use += flow.clone();
            }
        }

        // Rare resources cost more: each unit costs its resource weight.
        let mut resources_scaled = Expression::default();
        for resource in &sets.resources {
            if let Some(flow) = i.get(resource) {
                resources_scaled += flow.clone() * settings.resource_weight(resource);
            }
        }

        let mut sink_points = Expression::default();
        for item in &sets.products {
            if let Some(info) = data.items.get(item)
                && info.points > 0.0
                && info.is_solid()
            {
                sink_points += x[item].clone() * info.points;
            }
        }

        Self {
            power_use,
            item_use,
            building_use,
            resource_use,
            buildings_scaled,
            resources_scaled,
            sink_points,
        }
    }
}

/// Variable values captured from a solver's solution.
struct Values(HashMap<Variable, f64>);

impl Values {
    fn capture(solution: &impl Solution, vars: &[Variable]) -> Self {
        Self(vars.iter().map(|&v| (v, solution.value(v))).collect())
    }
}

impl Solution for Values {
    fn status(&self) -> SolutionStatus {
        SolutionStatus::Optimal
    }

    fn value(&self, variable: Variable) -> f64 {
        self.0.get(&variable).copied().unwrap_or(0.0)
    }
}
