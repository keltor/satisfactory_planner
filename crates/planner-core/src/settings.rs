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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    /// Raw resource key -> maximum extraction per minute.
    #[serde(default)]
    pub resource_limits: IndexMap<String, f64>,
    #[serde(default)]
    pub weights: Weights,
    /// Recipe keys the solver may not use.
    #[serde(default)]
    pub recipes_off: Vec<String>,
    /// Item key -> amount per minute supplied from outside the factory.
    #[serde(default, deserialize_with = "map_or_empty_list")]
    pub inputs: IndexMap<String, f64>,
    /// Item key -> amount per minute the factory must deliver.
    #[serde(default, deserialize_with = "map_or_empty_list")]
    pub outputs: IndexMap<String, f64>,
    #[serde(default)]
    pub max_item: Objective,
    /// Also penalise leftover Plutonium Fuel Rods (helps force the Ficsonium route).
    #[serde(rename = "checkbox_Nuclear Waste", default)]
    pub penalize_plutonium_rods: bool,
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

/// What the solver optimises. Serialised as the old `max_item` field:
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

impl Settings {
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
        assert_eq!(s.max_item, Objective::MinimizeCost);
        assert!(s.penalize_plutonium_rods);
        assert!(s.outputs.is_empty());
        assert_eq!(s.weights, Weights::default());

        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""max_item":false"#));
        assert!(json.contains(r#""checkbox_Nuclear Waste":true"#));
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
