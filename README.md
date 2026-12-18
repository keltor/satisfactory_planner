# Satisfactory Planner

A desktop production planner for Satisfactory. You choose the outputs, the
resource limits and the recipes you have unlocked. A linear-programming solver
then works out which recipes to run and how many machines of each to build.

Version 2 is a Rust rewrite of the original Python tool. The UI is built with
[GPUI](https://gpui.rs) and [GPUI Kit](https://gpui-kit.com), and the model is
solved with [good_lp](https://github.com/rust-or/good_lp). It no longer needs
Python, PySimpleGUI, Pyomo or a separately installed GLPK. Save files from the
Python version load unchanged.

## Download

Windows builds are on the
[Releases](https://github.com/keltor/satisfactory_planner/releases) page.
Unzip `SatisfactoryPlanner-<version>-windows.zip` anywhere and run
`satisfactory-planner.exe`. If Satisfactory is installed, the planner reads the
game data from it on startup.

To publish a release, set the version in `Cargo.toml`, merge it to `main`,
then tag that commit and push the tag (`git tag v2.1.0 && git push origin v2.1.0`).
The **Release** workflow builds the zip and publishes it.

## Requirements

- A recent stable Rust, 1.88 or newer (`rustup` from <https://rustup.rs>).
- Windows: Visual Studio Build Tools with the "Desktop development with C++" workload.
- Linux: the usual GPUI dependencies (Vulkan, `libxkbcommon`, Wayland or X11 headers).

## Run

```bash
cargo run --release -p planner-gui
```

`Saves/default.json` holds the defaults that **Reset** restores. The app looks
for `Saves/` and `Data/` in the working folder, then next to the executable and
in its parent folders.

For a standalone build, copy `satisfactory-planner.exe` from `target/release/`
into a folder that also contains `Data/data.json` and `Saves/`. Every push to
`main` also builds this folder as a zip, attached to the CI run on GitHub
(the **SatisfactoryPlanner-windows** artifact).

## Game data

At startup the app reads the recipes and items straight from the installed
game. The game ships a Docs export at
`<Satisfactory>/CommunityResources/Docs/en-US.json`. The app looks for it:

1. at the path in `SATISFACTORY_DOCS` (a Docs `.json` file), or in the game
   folder given by `SATISFACTORY_DIR`;
2. in every Steam library, starting with the standard
   `C:\Program Files (x86)\Steam\steamapps\common\Satisfactory`
   (other libraries come from Steam's `libraryfolders.vdf`);
3. in the usual Epic Games folders.

The import takes about half a second. The result is cached in
`%LOCALAPPDATA%\SatisfactoryPlanner` (`~/.cache/satisfactory-planner` on Linux)
and redone automatically when the game updates. If the game is not installed,
the app uses the bundled `Data/data.json`. The status bar at the bottom of the
window shows which data is in use.

## Tabs

| Tab | Purpose |
| --- | --- |
| Resource Limits | Maximum extraction of each raw resource, per minute. |
| Weights | Penalties for the "lowest cost" goal. Each weight has its explanation below it. |
| Recipes | Enable or disable recipes. A filter box narrows the list. |
| Inputs | Items supplied from outside the factory. |
| Outputs | The goal (lowest cost, maximize one item, or maximize sink points) and the items to deliver. |
| Graph | A flow diagram of the plan, from resources through recipes to products, with the rate on every flow, grouped into subfactories. See below. |
| Results / Products / Ingredients | The plan, what consumes each item, and what each recipe consumes. **Copy as text** copies a tab to the clipboard. |

Machine counts are shown as `[n]`, at 100% clock speed.

### The Graph tab

- **Subfactories.** Recipes are boxed into subfactories, each named after what it makes, as a guide to what to build together. A recipe that feeds only one other recipe is built with it. A supply chain of three or more recipes becomes its own subfactory, and an item used in several places (a shared smelter or refinery line) gets one too. Raw resources that only one subfactory uses sit inside it. Untick **Subfactories** for one flat diagram.
- **Details.** Click a recipe, item or subfactory title for its stats in a side panel:
  - **Recipe:** machines to build and their clock speeds, the even underclock alternative, power, craft rates, and every ingredient and product with where it comes from and goes.
  - **Item:** its rate, share of the resource limit, extraction power, and sink points.
  - **Subfactory:** machines by type, power, the recipes it contains, and the items it brings in and sends out.

  Click a linked row to jump to that node.
- **Rearranging.** Drag a node, or a subfactory by its title, to move it. The flat and subfactory views keep their own arrangements until the next run, and **Reset layout** puts the current view back.
- **Shape.** Long production chains wrap into rows, like lines of text, so the diagram comes out close to the golden ratio (about 1.6 times as wide as it is tall) instead of a long strip. Flows that continue onto a later row run in lanes between the rows.
- **Navigating.** Drag the background to pan, use Ctrl+wheel or the toolbar to zoom, and hover over a node to highlight its flows.

## Command-line tools

Solve a saved settings file without the GUI:

```bash
cargo run -p planner-core --bin planner-cli -- Saves/max_power.json --all
```

Without `--data`, the CLI loads game data the same way the app does.

Refresh the bundled fallback `Data/data.json` from the installed game, or from a
Docs file you name:

```bash
cargo run -p planner-core --bin import-docs
cargo run -p planner-core --bin import-docs -- "path/to/Docs/en-US.json" Data/data.json
```

## Solver

The default solver is **microlp**, a pure-Rust simplex. It builds with no extra
tools and solves a full plan in well under a second.

[HiGHS](https://highs.dev) is available as an option. Building it needs CMake
and LLVM/libclang (`winget install Kitware.CMake LLVM.LLVM` on Windows):

```bash
cargo run --release -p planner-gui --features highs
```

## Model

The model works the same way as the Python version, with one exception (see
"Changes from the Python version" below). Each item balances
`supplied + produced = delivered + consumed`. Raw resources stay within their
limits. Extraction costs 0.168 MW per unit/min. The goal is one of:

- **Lowest weighted cost**: power, items on belts, machines, raw resources,
  "buildings scaled" (machine complexity) and "resources scaled" (rare
  resources cost more), plus a large penalty for leftover nuclear waste.
- **Maximize an item**.
- **Maximize AWESOME Sink points**.

### Changes from the Python version

- World-only items (Wood, Leaves, Mycelia, creature remains, Power Slugs, FICSMAS
  Gifts) are used only up to the amounts you list on the Inputs tab. The old
  model treated them as free and unlimited except when maximizing sink points.
  With current game data, which includes the Power Slug → Power Shard recipes,
  that let the solver "farm" free Power Shards.
- The solver reports when a plan is infeasible or unbounded. The old tool showed
  whatever GLPK left behind.
- The data no longer needs the hand-added `Power_Produced_Other/Fuel/Nuclear`
  items. Total power comes from `Power_Produced`.

`cargo test -p planner-core` runs regression tests. They compare the Rust
model with results from the original Pyomo/GLPK model on the game 1.0 data in
`crates/planner-core/tests/fixtures/`.

## Layout

```text
crates/planner-core   game data, settings, LP model, reports, CLI tools (no UI)
crates/planner-gui    the GPUI desktop app
Data/data.json        bundled game data, used when the game is not installed
Saves/                settings files; default.json is the startup/reset state
```

Version 1 of this tool was written in Python. It is still in the git history.

## License

The Rust code in this repository is released under the [MIT License](LICENSE).

Satisfactory and its game data are property of Coffee Stain Studios. The
planner reads the data from your own installed copy of the game.
