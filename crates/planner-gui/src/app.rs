//! Application state and the actions behind the toolbar.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::SelectState;
use gpui_kit::component::{IndexPath, WindowExt as _};
use gpui_kit::*;
use indexmap::IndexMap;
use planner_core::{GameData, Settings, Weights};

use crate::Startup;
use crate::choices::{self, ItemChoice};
use crate::results::PlanView;

pub type ItemSelect = Entity<SelectState<SearchableVec<ItemChoice>>>;

/// The tabs, in display order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Resources,
    Weights,
    Machines,
    Recipes,
    Inputs,
    Outputs,
    Results,
    Graph,
}

impl Page {
    pub const ALL: [Page; 8] = [
        Page::Resources,
        Page::Weights,
        Page::Machines,
        Page::Recipes,
        Page::Inputs,
        Page::Outputs,
        Page::Results,
        Page::Graph,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Page::Resources => "Resources",
            Page::Weights => "Weights",
            Page::Machines => "Machines",
            Page::Recipes => "Recipes",
            Page::Inputs => "Inputs",
            Page::Outputs => "Outputs",
            Page::Results => "Results",
            Page::Graph => "Graph",
        }
    }
}

/// One cost weight, with the help text the original tool showed in its Info popups.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WeightField {
    PowerUse,
    ItemUse,
    BuildingUse,
    ResourceUse,
    BuildingsScaled,
    ResourcesScaled,
    NuclearWaste,
}

impl WeightField {
    pub const ALL: [WeightField; 7] = [
        WeightField::PowerUse,
        WeightField::ItemUse,
        WeightField::BuildingUse,
        WeightField::ResourceUse,
        WeightField::BuildingsScaled,
        WeightField::ResourcesScaled,
        WeightField::NuclearWaste,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WeightField::PowerUse => "Power Use",
            WeightField::ItemUse => "Item Use",
            WeightField::BuildingUse => "Building Use",
            WeightField::ResourceUse => "Resource Use",
            WeightField::BuildingsScaled => "Buildings Scaled",
            WeightField::ResourcesScaled => "Resources Scaled",
            WeightField::NuclearWaste => "Nuclear Waste",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            WeightField::PowerUse => {
                "Penalty per MW used to make the outputs. For nuclear plants 1 MW needs 0.143 resources*, \
                 for fuel plants 0.055, and when maximising sink points 0.084. \
                 Recommended 0.094 to optimise resources, 0.3 to minimise infrastructure."
            }
            WeightField::ItemUse => {
                "Penalty for items on belts: the sum of everything produced or recycled. \
                 Values of 0.4 or more start removing screw recipes. \
                 Recommended 0 to optimise resources, 0.4 to simplify production."
            }
            WeightField::BuildingUse => {
                "Penalty per machine (miners, smelters, assemblers, ...). Recommended 0; use Buildings Scaled instead."
            }
            WeightField::ResourceUse => {
                "Penalty for raw resources, all weighted equally. Recommended 0; use Resources Scaled instead."
            }
            WeightField::BuildingsScaled => {
                "Penalty for complex machines: (inputs + outputs − 1)^1.585 / 3 per machine, so one full \
                 Manufacturer = 3 Assemblers = 9 Constructors. Values of 10 or more start preferring Smelters \
                 over Refineries (Iron, Caterium). Recommended 0 to optimise resources, 20 to simplify production."
            }
            WeightField::ResourcesScaled => {
                "Penalty for rare resources: each unit extracted costs its resource weight, set on the \
                 Resources tab (Iron Ore 1, Uranium 44, Water 0.01 by default). Recommended 1."
            }
            WeightField::NuclearWaste => {
                "Penalty for leaving nuclear waste products unsunk. Recommended 9999999 (very high)."
            }
        }
    }

    fn get(self, w: &Weights) -> f64 {
        match self {
            WeightField::PowerUse => w.power_use,
            WeightField::ItemUse => w.item_use,
            WeightField::BuildingUse => w.building_use,
            WeightField::ResourceUse => w.resource_use,
            WeightField::BuildingsScaled => w.buildings_scaled,
            WeightField::ResourcesScaled => w.resources_scaled,
            WeightField::NuclearWaste => w.nuclear_waste,
        }
    }

    fn set(self, w: &mut Weights, v: f64) {
        match self {
            WeightField::PowerUse => w.power_use = v,
            WeightField::ItemUse => w.item_use = v,
            WeightField::BuildingUse => w.building_use = v,
            WeightField::ResourceUse => w.resource_use = v,
            WeightField::BuildingsScaled => w.buildings_scaled = v,
            WeightField::ResourcesScaled => w.resources_scaled = v,
            WeightField::NuclearWaste => w.nuclear_waste = v,
        }
    }
}

/// An item picker plus an amount per minute, or (outputs only) "maximize".
pub struct ItemRow {
    pub id: usize,
    pub item: ItemSelect,
    pub amount: Entity<InputState>,
    pub maximize: bool,
}

pub struct PlannerApp {
    pub data: Arc<GameData>,
    pub data_error: Option<String>,
    pub data_status: SharedString,
    pub defaults: Settings,
    pub saves_dir: PathBuf,
    pub page: Page,

    pub resources: Vec<ResourceRow>,
    pub weights: Vec<(WeightField, Entity<InputState>)>,
    pub penalize_plutonium: bool,

    pub recipe_enabled: IndexMap<String, bool>,
    /// Machine key -> its display name and the recipes it runs, sorted by name.
    pub machines: Vec<(String, String, Vec<String>)>,
    pub regular_recipes: Vec<String>,
    pub alternate_recipes: Vec<String>,
    pub recipe_filter: Entity<InputState>,

    pub input_choices: Vec<ItemChoice>,
    pub output_choices: Vec<ItemChoice>,
    pub inputs: Vec<ItemRow>,
    pub outputs: Vec<ItemRow>,
    next_row_id: usize,

    pub result: Option<Rc<PlanView>>,
    pub graph: crate::graph_view::GraphState,
    pub solving: bool,
    _subscriptions: Vec<Subscription>,
}

impl PlannerApp {
    pub fn new(startup: Startup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (data, data_error) = match startup.data {
            Ok(d) => (d, None),
            Err(e) => (Arc::new(GameData::default()), Some(e)),
        };

        // Resource rows: in the order of the default settings, then any others.
        let mut resource_keys: Vec<String> = startup
            .defaults
            .resource_limits
            .keys()
            .filter(|k| data.resources.contains_key(*k))
            .cloned()
            .collect();
        for k in data.resources.keys() {
            if !resource_keys.contains(k) {
                resource_keys.push(k.clone());
            }
        }
        let resources = resource_keys
            .into_iter()
            .map(|key| ResourceRow {
                key,
                limit: cx.new(|cx| InputState::new(window, cx)),
                weight: cx.new(|cx| InputState::new(window, cx)),
            })
            .collect();
        let weights = WeightField::ALL
            .into_iter()
            .map(|f| (f, cx.new(|cx| InputState::new(window, cx))))
            .collect();

        let mut names: Vec<(&String, &str)> =
            data.recipes.iter().map(|(k, r)| (k, r.name.as_str())).collect();
        names.sort_by(|a, b| a.1.cmp(b.1));
        let (alternate, regular): (Vec<_>, Vec<_>) = names
            .into_iter()
            .partition(|(k, _)| data.recipes[*k].is_alternate());
        let regular_recipes = regular.into_iter().map(|(k, _)| k.clone()).collect();
        let alternate_recipes = alternate.into_iter().map(|(k, _)| k.clone()).collect();

        let mut by_machine: IndexMap<&str, Vec<String>> = IndexMap::new();
        for (key, recipe) in &data.recipes {
            by_machine.entry(&recipe.machine).or_default().push(key.clone());
        }
        let mut machines: Vec<(String, String, Vec<String>)> = by_machine
            .into_iter()
            .map(|(key, recipes)| {
                let name = data.machines.get(key).map_or(key, |m| m.name.as_str());
                (key.to_string(), name.to_string(), recipes)
            })
            .collect();
        machines.sort_by(|a, b| a.1.cmp(&b.1));

        let recipe_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter recipes"));
        let filter_events = cx.subscribe(&recipe_filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });

        let output_choices = choices::outputs(&data);

        let mut app = Self {
            recipe_enabled: data.recipes.keys().map(|k| (k.clone(), true)).collect(),
            input_choices: choices::inputs(&data),
            output_choices,
            data,
            data_error,
            data_status: startup.data_status.into(),
            defaults: startup.defaults.clone(),
            saves_dir: startup.saves_dir,
            page: Page::Outputs,
            resources,
            weights,
            penalize_plutonium: false,
            machines,
            regular_recipes,
            alternate_recipes,
            recipe_filter,
            inputs: Vec::new(),
            outputs: Vec::new(),
            next_row_id: 0,
            result: None,
            graph: Default::default(),
            solving: false,
            _subscriptions: vec![filter_events],
        };
        app.apply_settings(&startup.defaults, window, cx);
        app
    }

    // MARK: settings <-> UI

    /// Fills every control from `s`.
    pub fn apply_settings(&mut self, s: &Settings, window: &mut Window, cx: &mut Context<Self>) {
        for row in &self.resources {
            let limit = s
                .resource_limits
                .get(&row.key)
                .or_else(|| self.defaults.resource_limits.get(&row.key))
                .copied()
                .unwrap_or(0.0);
            set_text(&row.limit, &number_text(limit), window, cx);
            let weight = s
                .resource_weights
                .get(&row.key)
                .copied()
                .unwrap_or_else(|| self.defaults.resource_weight(&row.key));
            set_text(&row.weight, &number_text(weight), window, cx);
        }
        for (field, input) in &self.weights {
            set_text(input, &number_text(field.get(&s.weights)), window, cx);
        }
        self.penalize_plutonium = s.penalize_plutonium_rods;

        for (key, enabled) in self.recipe_enabled.iter_mut() {
            *enabled = !s.recipes_off.contains(key);
        }

        self.inputs.clear();
        for (key, amount) in &s.inputs {
            self.push_row(true, Some(key), *amount, window, cx);
        }
        self.outputs.clear();
        for (key, amount) in &s.outputs {
            let maximize = s.maximize.contains(key);
            self.push_row(false, Some(key), if maximize { 0.0 } else { *amount }, window, cx);
            if let Some(row) = self.outputs.last_mut() {
                row.maximize = maximize;
            }
        }
        for key in s.maximize.iter().filter(|k| !s.outputs.contains_key(*k)) {
            self.push_row(false, Some(key), 0.0, window, cx);
            if let Some(row) = self.outputs.last_mut() {
                row.maximize = true;
            }
        }
        if self.outputs.is_empty() {
            self.push_row(false, None, 0.0, window, cx);
        }
        cx.notify();
    }

    /// Reads every control into settings, or explains what is wrong.
    pub fn collect_settings(&self, cx: &App) -> Result<Settings, String> {
        let mut s = Settings::default();
        s.resource_weights.clear();
        for row in &self.resources {
            let name = self.data.name(&row.key);
            s.resource_limits.insert(
                row.key.clone(),
                parse_number(&row.limit, cx, &format!("the {name} limit"))?,
            );
            s.resource_weights.insert(
                row.key.clone(),
                parse_number(&row.weight, cx, &format!("the {name} weight"))?,
            );
        }
        for (field, input) in &self.weights {
            field.set(
                &mut s.weights,
                parse_number(input, cx, &format!("the {} weight", field.label()))?,
            );
        }
        s.penalize_plutonium_rods = self.penalize_plutonium;
        s.recipes_off = self
            .recipe_enabled
            .iter()
            .filter(|(_, on)| !**on)
            .map(|(k, _)| k.clone())
            .collect();
        s.inputs = collect_rows(&self.inputs, &self.data, cx, "input")?;
        let (maximized, fixed): (Vec<&ItemRow>, Vec<&ItemRow>) =
            self.outputs.iter().partition(|r| r.maximize);
        s.outputs = collect_rows(fixed, &self.data, cx, "output")?;
        for row in maximized {
            if let Some(key) = row.item.read(cx).selected_value()
                && !s.maximize.iter().any(|k| k == key.as_ref())
            {
                s.outputs.shift_remove(key.as_ref());
                s.maximize.push(key.to_string());
            }
        }
        if s.maximize.is_empty() && s.outputs.values().all(|v| *v <= 0.0) {
            return Err("Add at least one output with an amount above 0, or one set to Maximize.".into());
        }
        Ok(s)
    }

    // MARK: rows

    pub fn push_row(
        &mut self,
        input: bool,
        key: Option<&str>,
        amount: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let list = if input {
            &self.input_choices
        } else {
            &self.output_choices
        };
        let item = new_select(list, key, window, cx);
        let text = if amount == 0.0 && key.is_none() {
            String::new()
        } else {
            number_text(amount)
        };
        let amount = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("per minute")
                .default_value(text)
        });
        let row = ItemRow {
            id: self.next_row_id,
            item,
            amount,
            maximize: false,
        };
        self.next_row_id += 1;
        if input {
            self.inputs.push(row)
        } else {
            self.outputs.push(row)
        }
        cx.notify();
    }

    pub fn set_maximize(&mut self, id: usize, maximize: bool, cx: &mut Context<Self>) {
        if let Some(row) = self.outputs.iter_mut().find(|r| r.id == id) {
            row.maximize = maximize;
        }
        cx.notify();
    }

    pub fn remove_row(&mut self, input: bool, id: usize, cx: &mut Context<Self>) {
        let rows = if input {
            &mut self.inputs
        } else {
            &mut self.outputs
        };
        rows.retain(|r| r.id != id);
        cx.notify();
    }

    /// Enables or disables every recipe that runs in `machine`.
    pub fn set_machine(&mut self, machine: &str, enabled: bool, cx: &mut Context<Self>) {
        if let Some((_, _, recipes)) = self.machines.iter().find(|(k, _, _)| k == machine) {
            for key in recipes {
                self.recipe_enabled.insert(key.clone(), enabled);
            }
        }
        cx.notify();
    }

    pub fn set_recipes(&mut self, alternates: bool, enabled: bool, cx: &mut Context<Self>) {
        let keys = if alternates {
            &self.alternate_recipes
        } else {
            &self.regular_recipes
        };
        let filter = self.recipe_filter.read(cx).value().to_lowercase();
        for key in keys {
            if filter.is_empty() || self.data.recipes[key].name.to_lowercase().contains(&filter) {
                self.recipe_enabled.insert(key.clone(), enabled);
            }
        }
        cx.notify();
    }

    // MARK: actions

    pub fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.solving {
            return;
        }
        let settings = match self.collect_settings(cx) {
            Ok(s) => s,
            Err(e) => return window.push_notification(Notification::error(e), cx),
        };
        self.solving = true;
        cx.notify();

        let data = self.data.clone();
        let solve = cx.background_spawn(async move {
            let started = Instant::now();
            let plan = planner_core::optimize(&data, &settings);
            (settings, plan, started.elapsed())
        });
        cx.spawn_in(window, async move |this, cx| {
            let (settings, plan, elapsed) = solve.await;
            this.update_in(cx, |this, window, cx| {
                this.solving = false;
                match plan {
                    Ok(plan) => {
                        this.result = Some(Rc::new(PlanView::new(&this.data, settings, plan, elapsed)));
                        this.graph.reset();
                        this.page = Page::Results;
                    }
                    Err(e) => window.push_notification(Notification::error(e.to_string()), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = match self.collect_settings(cx) {
            Ok(s) => s,
            Err(e) => return window.push_notification(Notification::error(e), cx),
        };
        let path = cx.prompt_for_new_path(&self.saves_dir, Some("settings.json"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut path))) = path.await else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("json");
            }
            let result = settings.save(&path);
            this.update_in(cx, |_, window, cx| match result {
                Ok(()) => {
                    window.push_notification(Notification::success(format!("Saved {}", path.display())), cx)
                }
                Err(e) => window.push_notification(Notification::error(e.to_string()), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Load settings".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let loaded = Settings::load(&path);
            this.update_in(cx, |this, window, cx| match loaded {
                Ok(s) => {
                    this.apply_settings(&s, window, cx);
                    this.result = None;
                    window.push_notification(Notification::success(format!("Loaded {}", path.display())), cx);
                }
                Err(e) => window.push_notification(Notification::error(e.to_string()), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = self.defaults.clone();
        self.apply_settings(&defaults, window, cx);
        self.result = None;
        window.push_notification(Notification::info("Settings reset to defaults."), cx);
    }
}

fn new_select(list: &[ItemChoice], key: Option<&str>, window: &mut Window, cx: &mut App) -> ItemSelect {
    let selected = key
        .and_then(|k| list.iter().position(|c| c.key.as_ref() == k))
        .map(|ix| IndexPath::default().row(ix));
    let items = SearchableVec::new(list.to_vec());
    cx.new(|cx| SelectState::new(items, selected, window, cx).searchable(true))
}

/// One raw resource on the Resources tab.
pub struct ResourceRow {
    pub key: String,
    pub limit: Entity<InputState>,
    pub weight: Entity<InputState>,
}

fn set_text(input: &Entity<InputState>, text: &str, window: &mut Window, cx: &mut App) {
    let text = text.to_string();
    input.update(cx, |state, cx| state.set_value(text, window, cx));
}

/// Shows whole numbers without a decimal point.
pub fn number_text(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn parse_number(input: &Entity<InputState>, cx: &App, what: &str) -> Result<f64, String> {
    let text = input.read(cx).value();
    let text = text.trim().replace(',', "");
    match text.parse::<f64>() {
        Ok(v) if v.is_finite() && v >= 0.0 => Ok(v),
        _ => Err(format!(
            "Enter a number of 0 or more for {what} (found \"{text}\")."
        )),
    }
}

fn collect_rows<'a>(
    rows: impl IntoIterator<Item = &'a ItemRow>,
    data: &GameData,
    cx: &App,
    what: &str,
) -> Result<IndexMap<String, f64>, String> {
    let mut out = IndexMap::new();
    for row in rows {
        let Some(key) = row.item.read(cx).selected_value().cloned() else {
            continue;
        };
        let text = row.amount.read(cx).value();
        let amount = if text.trim().is_empty() {
            0.0
        } else {
            parse_number(&row.amount, cx, &format!("the {} {what}", data.name(&key)))?
        };
        *out.entry(key.to_string()).or_insert(0.0) += amount;
    }
    Ok(out)
}
