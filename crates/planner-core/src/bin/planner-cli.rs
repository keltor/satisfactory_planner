//! Solves a saved settings file without the GUI.
//!
//! Usage: planner-cli <settings.json> [--data Data/data.json] [--json] [--all]
//!
//! Without --data, the installed game's data is used, else Data/data.json.
//!   --json  print the plan's metrics and machine counts as JSON
//!   --all   also print the Products and Ingredients maps

use std::path::PathBuf;
use std::process::ExitCode;

use planner_core::{GameData, Settings, report};

fn main() -> ExitCode {
    let mut settings_path = None;
    let mut data_path = None;
    let (mut json, mut all) = (false, false);
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data") => data_path = args.next().map(PathBuf::from),
            Some("--json") => json = true,
            Some("--all") => all = true,
            _ => settings_path = Some(PathBuf::from(arg)),
        }
    }
    let Some(settings_path) = settings_path else {
        eprintln!("usage: planner-cli <settings.json> [--data data.json] [--json] [--all]");
        return ExitCode::from(2);
    };

    let run = || -> Result<(), planner_core::Error> {
        let data = match &data_path {
            Some(path) => GameData::load(path)?,
            None => {
                let bundled = planner_core::find_project_path("Data/data.json");
                let loaded = planner_core::source::load(bundled.as_deref())?;
                eprintln!("{}", loaded.source.describe());
                loaded.data
            }
        };
        let settings = Settings::load(&settings_path)?;
        let plan = planner_core::optimize(&data, &settings)?;
        if json {
            let value = serde_json::json!({
                "objective_value": plan.objective_value,
                "sink_points": plan.sink_points,
                "power_produced": plan.power_produced,
                "power_use": plan.power_use,
                "item_use": plan.item_use,
                "buildings": plan.buildings,
                "resources": plan.resources,
                "buildings_scaled": plan.buildings_scaled,
                "resources_scaled": plan.resources_scaled,
                "items_output": to_map(&plan.items_output),
                "recipes_used": to_map(&plan.recipes_used),
            });
            println!("{}", serde_json::to_string_pretty(&value).unwrap_or_default());
        } else {
            print!("{}", report::results_text(&data, &settings, &plan));
            if all {
                print!(
                    "\n{}\n{}",
                    report::products_text(&data, &plan),
                    report::ingredients_text(&data, &plan)
                );
            }
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn to_map(rows: &[(String, f64)]) -> serde_json::Map<String, serde_json::Value> {
    rows.iter()
        .map(|(k, v)| (k.clone(), serde_json::json!(v)))
        .collect()
}
