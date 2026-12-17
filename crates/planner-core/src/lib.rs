//! Core of the Satisfactory production planner: game data, settings, the
//! linear-programming model and text reports. No UI code lives here.

pub mod data;
pub mod docs;
pub mod graph;
pub mod model;
pub mod report;
pub mod settings;
pub mod source;

use std::path::{Path, PathBuf};

pub use data::GameData;
pub use model::{Backend, Plan, optimize, optimize_with};
pub use settings::{Objective, Settings, Weights};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path}: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{0}")]
    Docs(String),
    #[error("unknown item '{0}'")]
    UnknownItem(String),
    #[error("no plan meets these outputs within the resource limits and enabled recipes")]
    Infeasible,
    #[error("the objective is unbounded: some item can be produced without limit")]
    Unbounded,
    #[error("solver error: {0}")]
    Solver(String),
}

impl Error {
    pub(crate) fn io(path: &Path, source: std::io::Error) -> Self {
        Error::Io {
            path: path.to_path_buf(),
            source,
        }
    }

    pub(crate) fn json(path: &Path, source: serde_json::Error) -> Self {
        Error::Json {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Finds a project file such as `Data/data.json` or a folder such as `Saves`,
/// looking in the working directory, then next to the executable and in its
/// parent folders (so `cargo run` and a copied release build both work).
pub fn find_project_path(relative: &str) -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        roots.extend(exe.ancestors().skip(1).take(4).map(Path::to_path_buf));
    }
    roots.into_iter().map(|r| r.join(relative)).find(|p| p.exists())
}
