//! Items offered in the item pickers.

use gpui_kit::SharedString;
use gpui_kit::component::searchable_list::SearchableListItem;
use planner_core::GameData;

/// An entry in an item picker: shows the item's name, selects its key.
#[derive(Clone, Debug)]
pub struct ItemChoice {
    pub key: SharedString,
    pub name: SharedString,
}

impl SearchableListItem for ItemChoice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &SharedString {
        &self.key
    }
}

fn sorted(data: &GameData, keys: impl Iterator<Item = String>) -> Vec<ItemChoice> {
    let mut keys: Vec<String> = keys.collect();
    keys.sort();
    keys.dedup();
    let mut out: Vec<ItemChoice> = keys
        .into_iter()
        .map(|k| ItemChoice {
            name: data.name(&k).to_string().into(),
            key: k.into(),
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Items a recipe produces, plus AWESOME Sink points: what can be requested or maximised.
pub fn outputs(data: &GameData) -> Vec<ItemChoice> {
    let mut out = sorted(
        data,
        data.producible_items().into_iter().map(|(k, _)| k.to_string()),
    );
    let points = planner_core::settings::POINTS;
    out.insert(
        0,
        ItemChoice {
            key: points.into(),
            name: data.name(points).to_string().into(),
        },
    );
    out
}

/// Every non-resource item used by a recipe: what can be supplied, including
/// world items (Wood, Mycelia, Power Slugs, ...) that no recipe makes.
pub fn inputs(data: &GameData) -> Vec<ItemChoice> {
    let keys = data
        .recipes
        .values()
        .flat_map(|r| r.ingredients.iter().chain(&r.products))
        .map(|a| a.item.clone())
        .filter(|k| !data.is_resource(k) && !k.starts_with(planner_core::data::POWER_ITEM));
    sorted(data, keys)
}
