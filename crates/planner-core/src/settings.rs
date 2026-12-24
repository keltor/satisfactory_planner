//! User settings, stored in `Saves/*.json`.
//!
//! The on-disk format is the one the original Python planner wrote, so existing
//! save files load unchanged and files saved here still open in the old tool.

use std::path::Path;

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Error;

/// Value of `max_item` that selects "maximise AWESOME Sink points".
pub const POINTS: &str = "Points";

/// Weight of a resource that has no entry in [`Settings::resource_weights`].
pub const DEFAULT_RESOURCE_WEIGHT: f64 = 1.0;

/// Default resource weights: roughly how scarce each resource is compared with Iron Ore.
pub const DEFAULT_RESOURCE_WEIGHTS: [(&str, f64); 13] = [
    ("Desc_OreBauxite_C", 7.5),
    ("Desc_OreGold_C", 6.1),
    ("Desc_Coal_C", 2.2),
    ("Desc_OreCopper_C", 2.5),
    ("Desc_LiquidOil_C", 7.3),
    ("Desc_OreIron_C", 1.0),
    ("Desc_Stone_C", 1.3),
    ("Desc_NitrogenGas_C", 7.7),
    ("Desc_RawQuartz_C", 6.8),
    ("Desc_SAM_C", 9.0),
    ("Desc_Sulfur_C", 8.5),
    ("Desc_OreUranium_C", 44.0),
    ("Desc_Water_C", 0.01),
];

pub fn default_resource_weights() -> IndexMap<String, f64> {
    DEFAULT_RESOURCE_WEIGHTS
        .iter()
        .map(|(k, w)| (k.to_string(), *w))
        .collect()
}

/// What to make and with what. The solver always meets the outputs at the lowest
/// weighted cost; outputs listed in `maximize` are first made as large as the
/// limits allow.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "SettingsFile", into = "SettingsFile")]
pub struct Settings {
    /// Raw resource key -> maximum extraction per minute.
    pub resource_limits: IndexMap<String, f64>,
    /// Raw resource key -> cost of extracting one unit, used by "Resources Scaled".
    /// A resource missing from the map costs [`DEFAULT_RESOURCE_WEIGHT`].
    pub resource_weights: IndexMap<String, f64>,
    pub weights: Weights,
    /// Recipe keys the solver may not use.
    pub recipes_off: Vec<String>,
    /// Item key -> amount per minute supplied from outside the factory.
    pub inputs: IndexMap<String, f64>,
    /// Item key -> amount per minute the factory must deliver. [`POINTS`] asks for
    /// at least that many AWESOME Sink points per minute.
    pub outputs: IndexMap<String, f64>,
    /// Outputs (item keys, or [`POINTS`]) to make as much of as possible. Their
    /// amounts in `outputs`, if any, are ignored.
    pub maximize: Vec<String>,
    /// Also penalise leftover Plutonium Fuel Rods (helps force the Ficsonium route).
    pub penalize_plutonium_rods: bool,
}

/// The on-disk form of [`Settings`]. Older files name one item to maximise in
/// `max_item`; `maximize` holds any number. Both are written, so a file with a
/// single maximised output still opens in the Python tool.
#[derive(Serialize, Deserialize)]
struct SettingsFile {
    #[serde(default)]
    resource_limits: IndexMap<String, f64>,
    #[serde(default = "default_resource_weights")]
    resource_weights: IndexMap<String, f64>,
    #[serde(default)]
    weights: Weights,
    #[serde(default)]
    recipes_off: Vec<String>,
    #[serde(default, deserialize_with = "map_or_empty_list")]
    inputs: IndexMap<String, f64>,
    #[serde(default, deserialize_with = "map_or_empty_list")]
    outputs: IndexMap<String, f64>,
    #[serde(default)]
    max_item: Objective,
    #[serde(default)]
    maximize: Vec<String>,
    #[serde(rename = "checkbox_Nuclear Waste", default)]
    penalize_plutonium_rods: bool,
}

impl From<SettingsFile> for Settings {
    fn from(f: SettingsFile) -> Self {
        let mut maximize = f.maximize;
        let old = match f.max_item {
            Objective::MinimizeCost => None,
            Objective::MaximizeItem(item) => Some(item),
            Objective::MaximizeSinkPoints => Some(POINTS.to_string()),
        };
        if let Some(key) = old
            && !maximize.contains(&key)
        {
            maximize.push(key);
        }
        Self {
            resource_limits: f.resource_limits,
            resource_weights: f.resource_weights,
            weights: f.weights,
            recipes_off: f.recipes_off,
            inputs: f.inputs,
            outputs: f.outputs,
            maximize,
            penalize_plutonium_rods: f.penalize_plutonium_rods,
        }
    }
}

impl From<Settings> for SettingsFile {
    fn from(s: Settings) -> Self {
        let max_item = match s.maximize.as_slice() {
            [key] if key == POINTS => Objective::MaximizeSinkPoints,
            [key] => Objective::MaximizeItem(key.clone()),
            _ => Objective::MinimizeCost,
        };
        Self {
            resource_limits: s.resource_limits,
            resource_weights: s.resource_weights,
            weights: s.weights,
            recipes_off: s.recipes_off,
            inputs: s.inputs,
            outputs: s.outputs,
            max_item,
            maximize: s.maximize,
            penalize_plutonium_rods: s.penalize_plutonium_rods,
        }
    }
}

/// Penalty weights for the "minimise cost" objective.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Weights {
    #[serde(rename = "Power Use", default)]
    pub power_use: f64,
    #[serde(rename = "Item Use", default)]
    pub item_use: f64,
    #[serde(rename = "Building Use", default)]
    pub building_use: f64,
    #[serde(rename = "Resource Use", default)]
    pub resource_use: f64,
    #[serde(rename = "Buildings Scaled", default)]
    pub buildings_scaled: f64,
    #[serde(rename = "Resources Scaled", default)]
    pub resources_scaled: f64,
    #[serde(rename = "Nuclear Waste", default)]
    pub nuclear_waste: f64,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            power_use: 0.3,
            item_use: 0.4,
            building_use: 0.0,
            resource_use: 0.0,
            buildings_scaled: 30.0,
            resources_scaled: 1.0,
            nuclear_waste: 9_999_999.0,
        }
    }
}

/// The old single-goal setting, kept for the `max_item` field of save files:
/// `false`, `"Points"`, or an item key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Objective {
    /// Meet the outputs at the lowest weighted cost.
    #[default]
    MinimizeCost,
    /// Produce as much of this item as possible.
    MaximizeItem(String),
    /// Produce as many AWESOME Sink points as possible.
    MaximizeSinkPoints,
}

impl Serialize for Objective {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Objective::MinimizeCost => s.serialize_bool(false),
            Objective::MaximizeItem(item) => s.serialize_str(item),
            Objective::MaximizeSinkPoints => s.serialize_str(POINTS),
        }
    }
}

impl<'de> Deserialize<'de> for Objective {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match serde_json::Value::deserialize(d)? {
            serde_json::Value::String(s) if s == POINTS => Objective::MaximizeSinkPoints,
            serde_json::Value::String(s) if !s.is_empty() => Objective::MaximizeItem(s),
            _ => Objective::MinimizeCost,
        })
    }
}

/// Old saves sometimes hold `[]` where a map is expected.
fn map_or_empty_list<'de, D: Deserializer<'de>>(d: D) -> Result<IndexMap<String, f64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum MapOrList {
        Map(IndexMap<String, f64>),
        List(#[allow(dead_code)] Vec<serde_json::Value>),
    }
    Ok(match MapOrList::deserialize(d)? {
        MapOrList::Map(m) => m,
        MapOrList::List(_) => IndexMap::new(),
    })
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            resource_limits: IndexMap::new(),
            resource_weights: default_resource_weights(),
            weights: Weights::default(),
            recipes_off: Vec::new(),
            inputs: IndexMap::new(),
            outputs: IndexMap::new(),
            maximize: Vec::new(),
            penalize_plutonium_rods: false,
        }
    }
}

impl Settings {
    /// How much one unit of `resource` costs under "Resources Scaled".
    pub fn resource_weight(&self, resource: &str) -> f64 {
        self.resource_weights
            .get(resource)
            .copied()
            .unwrap_or(DEFAULT_RESOURCE_WEIGHT)
    }

    /// The weights the planner used before they were configurable: the average limit
    /// (Water left out) divided by each resource's own limit.
    pub fn weights_from_limits(&self) -> IndexMap<String, f64> {
        let limit = |l: f64| l.max(1e-5);
        let others: Vec<f64> = self
            .resource_limits
            .iter()
            .filter(|(k, _)| *k != "Desc_Water_C")
            .map(|(_, l)| limit(*l))
            .collect();
        let avg = if others.is_empty() {
            1.0
        } else {
            others.iter().sum::<f64>() / others.len() as f64
        };
        self.resource_limits
            .iter()
            .map(|(k, l)| (k.clone(), avg / limit(*l)))
            .collect()
    }

    pub fn load(path: &Path) -> Result<Self, Error> {
        let text = std::fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
        serde_json::from_str(&text).map_err(|e| Error::json(path, e))
    }

    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let text = serde_json::to_string(self).map_err(|e| Error::json(path, e))?;
        std::fs::write(path, text).map_err(|e| Error::io(path, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_python_save_format() {
        let s: Settings = serde_json::from_str(
            r#"{"resource_limits": {"Desc_Water_C": 100000.0}, "weights": {"Power Use": 0.3,
            "Item Use": 0.4, "Building Use": 0.0, "Resource Use": 0.0, "Buildings Scaled": 30.0,
            "Resources Scaled": 1.0, "Nuclear Waste": 9999999.0}, "recipes_off": ["R"],
            "inputs": {}, "outputs": [], "max_item": false, "checkbox_Nuclear Waste": true}"#,
        )
        .unwrap();
        assert!(s.maximize.is_empty());
        assert!(s.penalize_plutonium_rods);
        assert!(s.outputs.is_empty());
        assert_eq!(s.weights, Weights::default());
        // Saves from before resource weights get the defaults.
        assert_eq!(s.resource_weights, default_resource_weights());
        assert_eq!(s.resource_weight("Desc_OreUranium_C"), 44.0);
        assert_eq!(s.resource_weight("Desc_Unknown_C"), DEFAULT_RESOURCE_WEIGHT);

        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""max_item":false"#));
        assert!(json.contains(r#""checkbox_Nuclear Waste":true"#));
    }

    #[test]
    fn old_max_item_becomes_a_maximized_output() {
        let s: Settings = serde_json::from_str(r#"{"max_item": "Desc_Motor_C"}"#).unwrap();
        assert_eq!(s.maximize, vec!["Desc_Motor_C".to_string()]);
        let s: Settings = serde_json::from_str(r#"{"max_item": "Points"}"#).unwrap();
        assert_eq!(s.maximize, vec![POINTS.to_string()]);

        // One maximised output is also written as max_item; several are not.
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""max_item":"Points""#), "{json}");
        let mut s = s;
        s.maximize.push("Desc_Motor_C".into());
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""max_item":false"#), "{json}");
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.maximize, s.maximize);
    }

    #[test]
    fn resource_weights_round_trip() {
        let mut s = Settings::default();
        s.resource_weights.insert("Desc_Coal_C".into(), 3.5);
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.resource_weight("Desc_Coal_C"), 3.5);
        assert_eq!(back.resource_weight("Desc_Water_C"), 0.01);
    }

    #[test]
    fn objective_round_trips() {
        for (json, obj) in [
            ("false", Objective::MinimizeCost),
            (r#""Points""#, Objective::MaximizeSinkPoints),
            (
                r#""Desc_Motor_C""#,
                Objective::MaximizeItem("Desc_Motor_C".into()),
            ),
        ] {
            let parsed: Objective = serde_json::from_str(json).unwrap();
            assert_eq!(parsed, obj);
            assert_eq!(serde_json::to_string(&obj).unwrap(), json);
        }
    }
}
