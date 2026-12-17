// Release builds are GUI apps: no console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod choices;
mod graph_view;
mod results;
mod tabs;

extern crate gpui_kit as gpui;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::*;
use planner_core::{GameData, Settings};

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let startup = load_startup();
            let bounds = Bounds::centered(None, size(px(1100.), px(780.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Satisfactory Planner".into()),
                        ..Default::default()
                    }),
                    window_min_size: Some(size(px(760.), px(520.))),
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
                    cx.new(|cx| app::PlannerApp::new(startup, window, cx))
                },
            )
            .detach_and_log_err(cx);
        });
}

/// What the app starts with: game data, the default settings and the saves folder.
pub struct Startup {
    pub data: Result<Arc<GameData>, String>,
    /// Where the data came from, and any problems loading it, for the status bar.
    pub data_status: String,
    pub defaults: Settings,
    pub saves_dir: PathBuf,
}

fn load_startup() -> Startup {
    let bundled = planner_core::find_project_path("Data/data.json");
    let (data, data_status) = match planner_core::source::load(bundled.as_deref()) {
        Ok(loaded) => {
            let mut status = loaded.source.describe();
            for w in loaded.warnings.iter().filter(|w| !w.starts_with("recipe ")) {
                status.push_str(" · ");
                status.push_str(w);
            }
            (Ok(Arc::new(loaded.data)), status)
        }
        Err(e) => (Err(e.to_string()), String::new()),
    };
    let saves_dir = planner_core::find_project_path("Saves").unwrap_or_else(|| {
        let dir = PathBuf::from("Saves");
        let _ = std::fs::create_dir_all(&dir);
        dir
    });
    let defaults =
        Settings::load(&saves_dir.join("default.json")).unwrap_or_else(|_| builtin_defaults(&data));
    Startup {
        data,
        data_status,
        defaults,
        saves_dir,
    }
}

/// Used when `Saves/default.json` is missing: generous limits, every recipe on.
fn builtin_defaults(data: &Result<Arc<GameData>, String>) -> Settings {
    let mut s = Settings::default();
    if let Ok(data) = data {
        for key in data.resources.keys() {
            s.resource_limits.insert(key.clone(), 10_000.0);
        }
    }
    s
}
