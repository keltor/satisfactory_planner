//! Where the game data comes from: the installed game's Docs export, a cached
//! import of it, or the bundled `Data/data.json`.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::{Error, GameData, docs};

/// Bump when the importer's output changes, so cached imports are redone.
const IMPORTER_VERSION: u32 = 1;

/// Overrides: a Docs `.json` file, or a game install folder.
pub const DOCS_ENV: &str = "SATISFACTORY_DOCS";
pub const GAME_DIR_ENV: &str = "SATISFACTORY_DIR";

const DEFAULT_LOCALE: &str = "en-US";

/// Steam's app id for Satisfactory.
const STEAM_APP_ID: &str = "526870";

#[derive(Debug, Clone)]
pub enum DataSource {
    /// Imported from the game's Docs file just now.
    Game(PathBuf),
    /// A cached import of this Docs file, still current.
    Cached(PathBuf),
    /// The data file shipped with the planner.
    Bundled(PathBuf),
}

impl DataSource {
    pub fn describe(&self) -> String {
        match self {
            DataSource::Game(p) | DataSource::Cached(p) => format!("Game data from {}", p.display()),
            DataSource::Bundled(p) => {
                format!("Satisfactory was not found; using the bundled {}", p.display())
            }
        }
    }
}

pub struct Loaded {
    pub data: GameData,
    pub source: DataSource,
    /// Problems worth showing (e.g. the game was found but could not be read).
    pub warnings: Vec<String>,
}

/// Loads game data, preferring the installed game. `bundled` is the fallback
/// `Data/data.json`.
pub fn load(bundled: Option<&Path>) -> Result<Loaded, Error> {
    let mut warnings = Vec::new();
    if let Some(docs_path) = find_game_docs() {
        match load_from_game(&docs_path) {
            Ok((data, source, mut w)) => {
                warnings.append(&mut w);
                return Ok(Loaded {
                    data,
                    source,
                    warnings,
                });
            }
            Err(e) => warnings.push(format!(
                "Could not read the game's data ({e}); using the bundled data."
            )),
        }
    }
    let Some(bundled) = bundled else {
        return Err(Error::Docs(
            "Satisfactory was not found and Data/data.json is missing. \
             Set SATISFACTORY_DIR to the game folder."
                .into(),
        ));
    };
    Ok(Loaded {
        data: GameData::load(bundled)?,
        source: DataSource::Bundled(bundled.to_path_buf()),
        warnings,
    })
}

fn load_from_game(docs_path: &Path) -> Result<(GameData, DataSource, Vec<String>), Error> {
    let stamp = Stamp::of(docs_path)?;
    let cache = cache_dir();
    if let Some(dir) = &cache
        && let Ok(text) = std::fs::read_to_string(dir.join("source.json"))
        && serde_json::from_str::<Stamp>(&text).is_ok_and(|s| s == stamp)
        && let Ok(data) = GameData::load(&dir.join("data.json"))
    {
        return Ok((data, DataSource::Cached(docs_path.to_path_buf()), Vec::new()));
    }

    let import = docs::import_file(docs_path)?;
    if let Some(dir) = &cache {
        // A failed cache write only costs a re-import next time.
        let _ = std::fs::create_dir_all(dir)
            .ok()
            .and_then(|_| import.data.save(&dir.join("data.json")).ok())
            .and_then(|_| serde_json::to_string(&stamp).ok())
            .and_then(|s| std::fs::write(dir.join("source.json"), s).ok());
    }
    Ok((
        import.data,
        DataSource::Game(docs_path.to_path_buf()),
        import.warnings,
    ))
}

/// Identifies a Docs file version, to know when the cache is stale.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Stamp {
    path: PathBuf,
    size: u64,
    modified: u64,
    importer: u32,
}

impl Stamp {
    fn of(path: &Path) -> Result<Self, Error> {
        let meta = std::fs::metadata(path).map_err(|e| Error::io(path, e))?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        Ok(Self {
            path: path.to_path_buf(),
            size: meta.len(),
            modified,
            importer: IMPORTER_VERSION,
        })
    }
}

/// Per-user cache folder for imported data.
pub fn cache_dir() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        env("LOCALAPPDATA").map(|d| d.join("SatisfactoryPlanner"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Caches/SatisfactoryPlanner"))
    } else {
        env("XDG_CACHE_HOME")
            .or_else(|| env("HOME").map(|h| h.join(".cache")))
            .map(|d| d.join("satisfactory-planner"))
    }
}

/// Finds the installed game's Docs export (`CommunityResources/Docs/en-US.json`).
pub fn find_game_docs() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os(DOCS_ENV).map(PathBuf::from)
        && p.is_file()
    {
        return Some(p);
    }
    game_dirs().iter().find_map(|dir| docs_in(dir))
}

/// The Docs file in a game install folder, preferring English.
fn docs_in(game_dir: &Path) -> Option<PathBuf> {
    let docs = game_dir.join("CommunityResources").join("Docs");
    [
        format!("{DEFAULT_LOCALE}.json"),
        "en-GB.json".into(),
        "Docs.json".into(),
    ]
    .into_iter()
    .map(|name| docs.join(name))
    .find(|p| p.is_file())
}

/// Candidate install folders: the override, Steam libraries, then Epic.
fn game_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(p) = std::env::var_os(GAME_DIR_ENV) {
        dirs.push(PathBuf::from(p));
    }
    for steam in steam_roots() {
        for library in steam_libraries(&steam) {
            dirs.push(library.join("steamapps").join("common").join("Satisfactory"));
        }
    }
    if cfg!(windows) {
        for base in [
            r"C:\Program Files\Epic Games",
            r"C:\Program Files (x86)\Epic Games",
        ] {
            for name in [
                "Satisfactory",
                "SatisfactoryExperimental",
                "SatisfactoryEarlyAccess",
            ] {
                dirs.push(Path::new(base).join(name));
            }
        }
    }
    dirs.dedup();
    dirs
}

fn steam_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        roots.push(r"C:\Program Files (x86)\Steam".into());
        roots.push(r"C:\Program Files\Steam".into());
    } else if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        roots.push(home.join(".steam/steam"));
        roots.push(home.join(".local/share/Steam"));
        roots.push(home.join("Library/Application Support/Steam"));
    }
    roots.retain(|r| r.is_dir());
    roots
}

/// The Steam root plus every library listed in its `libraryfolders.vdf`,
/// libraries that list Satisfactory first.
fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
    let mut libraries = vec![steam.to_path_buf()];
    let vdf = steam.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(vdf) {
        let mut with_game = Vec::new();
        for (path, block) in parse_library_folders(&text) {
            if block.contains(&format!("\"{STEAM_APP_ID}\"")) {
                with_game.push(path);
            } else {
                libraries.push(path);
            }
        }
        with_game.extend(libraries);
        libraries = with_game;
    }
    libraries.dedup();
    libraries
}

/// Pulls `"path" "..."` entries, with the text of each library's block, out of
/// Steam's `libraryfolders.vdf`.
fn parse_library_folders(text: &str) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(ix) = rest.find("\"path\"") {
        rest = &rest[ix + 6..];
        let Some(start) = rest.find('"') else { break };
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else { break };
        let path = after[..end].replace("\\\\", "\\");
        let block_end = after.find("\"path\"").unwrap_or(after.len());
        out.push((PathBuf::from(path), after[..block_end].to_string()));
        rest = &after[end + 1..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::parse_library_folders;

    #[test]
    fn reads_steam_library_folders() {
        let vdf = r#""libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"apps"
		{
			"228980"		"0"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"apps"
		{
			"526870"		"30444073156"
		}
	}
}"#;
        let libs = parse_library_folders(vdf);
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[0].0.to_string_lossy(), r"C:\Program Files (x86)\Steam");
        assert!(!libs[0].1.contains("526870"));
        assert_eq!(libs[1].0.to_string_lossy(), r"D:\SteamLibrary");
        assert!(libs[1].1.contains("\"526870\""));
    }
}
