//! Converts the game's Docs export into the planner's data file.
//!
//! Usage: import-docs [path/to/CommunityResources/Docs/en-US.json] [out=Data/data.json]
//!
//! Without a Docs path, the installed game is located (Steam or Epic).

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(input) = args
        .next()
        .map(PathBuf::from)
        .or_else(planner_core::source::find_game_docs)
    else {
        eprintln!("Satisfactory was not found. Usage: import-docs <Docs.json> [output data.json]");
        return ExitCode::from(2);
    };
    println!("Reading {}", input.display());
    let output = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("Data/data.json"));

    let import = match planner_core::docs::import_file(&input) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    for w in &import.warnings {
        eprintln!("warning: {w}");
    }
    if let Err(e) = import.data.save(&output) {
        eprintln!("error: {e}");
        return ExitCode::FAILURE;
    }
    let d = &import.data;
    println!(
        "Wrote {}: {} items, {} resources, {} recipes, {} machines",
        output.display(),
        d.items.len(),
        d.resources.len(),
        d.recipes.len(),
        d.machines.len()
    );
    ExitCode::SUCCESS
}
