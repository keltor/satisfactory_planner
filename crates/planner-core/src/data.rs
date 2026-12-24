//! Game data (`Data/data.json`): items, raw resources, recipes and machines.

use std::path::Path;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::Error;

/// Key of the pseudo-item that generator recipes produce, in MW.
pub const POWER_ITEM: &str = "Power_Produced";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameData {
    pub items: IndexMap<String, Item>,
    pub resources: IndexMap<String, Item>,
    pub recipes: IndexMap<String, Recipe>,
    pub machines: IndexMap<String, Machine>,
    #[serde(default)]
    pub generators: IndexMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
    #[serde(default)]
    pub points: f64,
}

impl Item {
    pub fn is_solid(&self) -> bool {
        self.form.as_deref() == Some("RF_SOLID")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recipe {
    pub name: String,
    /// Seconds per craft at 100% clock speed.
    pub time: f64,
    pub ingredients: Vec<Amount>,
    pub products: Vec<Amount>,
    pub machine: String,
    /// Average MW drawn by one machine running this recipe.
    pub power_use: f64,
}

impl Recipe {
    /// Crafts per minute for one machine.
    pub fn crafts_per_minute(&self) -> f64 {
        60.0 / self.time
    }

    pub fn is_alternate(&self) -> bool {
        self.name.starts_with("Alternate")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Amount {
    pub item: String,
    pub amount: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Machine {
    pub name: String,
    pub power_use: f64,
    pub power_produced: f64,
}

impl GameData {
    pub fn load(path: &Path) -> Result<Self, Error> {
        let text = std::fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
        serde_json::from_str(&text).map_err(|e| Error::json(path, e))
    }

    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let mut buf = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
        self.serialize(&mut ser).map_err(|e| Error::json(path, e))?;
        std::fs::write(path, buf).map_err(|e| Error::io(path, e))
    }

    /// Looks up an item or resource.
    pub fn item(&self, key: &str) -> Option<&Item> {
        self.items.get(key).or_else(|| self.resources.get(key))
    }

    /// Display name of an item, resource or recipe; falls back to the key.
    pub fn name<'a>(&'a self, key: &'a str) -> &'a str {
        if key == crate::settings::POINTS {
            return "AWESOME Sink Points";
        }
        self.item(key)
            .map(|i| i.name.as_str())
            .or_else(|| self.recipes.get(key).map(|r| r.name.as_str()))
            .unwrap_or(key)
    }

    pub fn is_resource(&self, key: &str) -> bool {
        self.resources.contains_key(key)
    }

    /// Items (not raw resources) that some recipe produces, sorted by display name.
    /// These are what can be requested as inputs, outputs or maximised.
    pub fn producible_items(&self) -> Vec<(&str, &str)> {
        let mut seen = indexmap::IndexSet::new();
        for recipe in self.recipes.values() {
            for p in &recipe.products {
                if self.items.contains_key(&p.item) {
                    seen.insert(p.item.as_str());
                }
            }
        }
        let mut out: Vec<_> = seen.into_iter().map(|k| (k, self.name(k))).collect();
        out.sort_by(|a, b| a.1.cmp(b.1));
        out
    }
}
