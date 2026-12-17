//! Builds [`GameData`] from the game's `CommunityResources/Docs/<locale>.json`
//! (a port of the original `read_docs.py`).

use std::path::Path;

use indexmap::IndexMap;
use regex::Regex;
use serde_json::Value;

use crate::Error;
use crate::data::{Amount, GameData, Item, Machine, POWER_ITEM, Recipe};

const CLASS_PREFIX: &str = "/Script/CoreUObject.Class'/Script/FactoryGame.";

const ITEM_CLASSES: [&str; 8] = [
    "FGItemDescriptor",
    "FGItemDescriptorNuclearFuel",
    "FGItemDescriptorBiomass",
    "FGItemDescriptorPowerBoosterFuel",
    "FGPowerShardDescriptor",
    "FGAmmoTypeProjectile",
    "FGAmmoTypeInstantHit",
    "FGAmmoTypeSpreadshot",
];
const RESOURCE_CLASS: &str = "FGResourceDescriptor";
const MACHINE_CLASS: &str = "FGBuildableManufacturer";
const VARIABLE_MACHINE_CLASS: &str = "FGBuildableManufacturerVariablePower";
const GENERATOR_CLASSES: [&str; 2] = ["FGBuildableGeneratorFuel", "FGBuildableGeneratorNuclear"];
const RECIPE_CLASS: &str = "FGRecipe";

/// Result of an import: the data, plus anything that was skipped.
pub struct Import {
    pub data: GameData,
    pub warnings: Vec<String>,
}

/// Reads a Docs export (UTF-16 or UTF-8) and converts it.
pub fn import_file(path: &Path) -> Result<Import, Error> {
    let bytes = std::fs::read(path).map_err(|e| Error::io(path, e))?;
    let text = decode(&bytes);
    let docs: Value = serde_json::from_str(&text).map_err(|e| Error::json(path, e))?;
    import(&docs)
}

fn decode(bytes: &[u8]) -> String {
    let utf16 = |le: bool, b: &[u8]| {
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(true, rest),
        [0xFE, 0xFF, rest @ ..] => utf16(false, rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub fn import(docs: &Value) -> Result<Import, Error> {
    let entries = docs
        .as_array()
        .ok_or_else(|| Error::Docs("expected a JSON array of NativeClass entries".into()))?;
    let mut data = GameData::default();
    let mut warnings = Vec::new();

    let native = |entry: &Value| -> Option<String> {
        entry["NativeClass"]
            .as_str()?
            .strip_prefix(CLASS_PREFIX)?
            .strip_suffix('\'')
            .map(str::to_string)
    };
    let classes = |entry: &Value| entry["Classes"].as_array().cloned().unwrap_or_default();

    // Pass 1: items, resources and machines.
    for entry in entries {
        let Some(class) = native(entry) else { continue };
        let class = class.as_str();
        for c in classes(entry) {
            if ITEM_CLASSES.contains(&class) {
                insert_item(&c, &mut data.items);
            } else if class == RESOURCE_CLASS {
                insert_item(&c, &mut data.resources);
            } else if class == MACHINE_CLASS {
                data.machines.insert(
                    s(&c, "ClassName"),
                    Machine {
                        name: s(&c, "mDisplayName"),
                        power_use: f(&c, "mPowerConsumption"),
                        power_produced: 0.0,
                    },
                );
            } else if class == VARIABLE_MACHINE_CLASS {
                let min = f(&c, "mEstimatedMininumPowerConsumption");
                let max = f(&c, "mEstimatedMaximumPowerConsumption");
                data.machines.insert(
                    s(&c, "ClassName"),
                    Machine {
                        name: s(&c, "mDisplayName"),
                        power_use: (max - min) / 2.0 + min,
                        power_produced: 0.0,
                    },
                );
            }
        }
    }
    data.items.insert(
        POWER_ITEM.to_string(),
        Item {
            name: "Power".into(),
            energy: None,
            form: None,
            points: 0.0,
        },
    );

    // Pass 2: recipes and generator "recipes".
    let amount_re = Regex::new(r"Desc_(\w+)_C.*?Amount=(\d+)").expect("valid regex");
    let machine_re = Regex::new(r"Build_(\w+)_C").expect("valid regex");
    for entry in entries {
        let Some(class) = native(entry) else { continue };
        for c in classes(entry) {
            if class == RECIPE_CLASS {
                insert_recipe(&c, &mut data, &amount_re, &machine_re, &mut warnings);
            } else if GENERATOR_CLASSES.contains(&class.as_str()) {
                insert_generator(&c, &mut data);
            }
        }
    }

    // Report recipe items nothing defines.
    for (key, recipe) in &data.recipes {
        for a in recipe.ingredients.iter().chain(&recipe.products) {
            if data.item(&a.item).is_none() {
                warnings.push(format!("recipe {key} uses unknown item {}", a.item));
            }
        }
    }
    Ok(Import { data, warnings })
}

fn s(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

fn f(v: &Value, key: &str) -> f64 {
    match &v[key] {
        Value::String(x) => x.trim().parse().unwrap_or(0.0),
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn is_fluid(form: &str) -> bool {
    matches!(form, "RF_LIQUID" | "RF_GAS")
}

fn insert_item(c: &Value, items: &mut IndexMap<String, Item>) {
    let form = s(c, "mForm");
    let mut energy = f(c, "mEnergyValue");
    if is_fluid(&form) {
        // Fluids are measured in m³ (1000 game units).
        energy *= 1000.0;
    }
    items.insert(
        s(c, "ClassName"),
        Item {
            name: s(c, "mDisplayName"),
            energy: Some(energy),
            form: Some(form),
            points: f(c, "mResourceSinkPoints").trunc(),
        },
    );
}

fn parse_amounts(text: &str, data: &GameData, re: &Regex) -> Vec<Amount> {
    re.captures_iter(text)
        .map(|cap| {
            let item = format!("Desc_{}_C", &cap[1]);
            let mut amount: f64 = cap[2].parse().unwrap_or(0.0);
            if data
                .item(&item)
                .and_then(|i| i.form.as_deref())
                .is_some_and(is_fluid)
            {
                amount /= 1000.0;
            }
            Amount { item, amount }
        })
        .collect()
}

fn insert_recipe(
    c: &Value,
    data: &mut GameData,
    amount_re: &Regex,
    machine_re: &Regex,
    warnings: &mut Vec<String>,
) {
    let key = s(c, "ClassName");
    let produced_in = s(c, "mProducedIn");
    // Recipes made only by hand or in the Equipment Workshop have no Build_ machine.
    let Some(cap) = machine_re.captures(&produced_in) else {
        return;
    };
    let machine = format!("Build_{}_C", &cap[1]);
    let Some(power) = data.machines.get(&machine).map(|m| m.power_use) else {
        warnings.push(format!("recipe {key} skipped: unknown machine {machine}"));
        return;
    };
    let variable_constant = f(c, "mVariablePowerConsumptionConstant");
    let power_use = if variable_constant > 0.0 {
        variable_constant + f(c, "mVariablePowerConsumptionFactor") / 2.0
    } else {
        power
    };
    let recipe = Recipe {
        name: s(c, "mDisplayName"),
        time: f(c, "mManufactoringDuration"),
        ingredients: parse_amounts(&s(c, "mIngredients"), data, amount_re),
        products: parse_amounts(&s(c, "mProduct"), data, amount_re),
        machine,
        power_use,
    };
    data.recipes.insert(key, recipe);
}

fn insert_generator(c: &Value, data: &mut GameData) {
    let class = s(c, "ClassName");
    let name = s(c, "mDisplayName");
    let power = f(c, "mPowerProduction");
    data.machines.insert(
        class.clone(),
        Machine {
            name: name.clone(),
            power_use: 0.0,
            power_produced: power,
        },
    );
    if power <= 0.0 {
        return;
    }
    let supplemental_ratio = f(c, "mSupplementalToPowerRatio");
    for fuel in c["mFuel"].as_array().into_iter().flatten() {
        let fuel_class = s(fuel, "mFuelClass");
        let Some(fuel_item) = data.item(&fuel_class).cloned() else {
            continue;
        };
        let energy = fuel_item.energy.unwrap_or(0.0);
        if energy <= 0.0 {
            continue;
        }
        // Seconds one unit of fuel lasts.
        let time = energy / power;
        let mut ingredients = vec![Amount {
            item: fuel_class.clone(),
            amount: 1.0,
        }];
        let supplemental = s(fuel, "mSupplementalResourceClass");
        if !supplemental.is_empty() {
            ingredients.push(Amount {
                item: supplemental,
                amount: power / 1000.0 * supplemental_ratio * time,
            });
        }
        let mut products = vec![Amount {
            item: POWER_ITEM.into(),
            amount: power * time / 60.0,
        }];
        let byproduct = s(fuel, "mByproduct");
        if !byproduct.is_empty() {
            products.push(Amount {
                item: byproduct,
                amount: f(fuel, "mByproductAmount"),
            });
        }
        data.recipes.insert(
            format!("{class}_{fuel_class}"),
            Recipe {
                name: format!("{name} ({})", fuel_item.name),
                time,
                ingredients,
                products,
                machine: class.clone(),
                power_use: 0.0,
            },
        );
    }
}
