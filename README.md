# EKCAD

An app for Mac and Windows for designing 3D-printable toys and models. See [REQUIREMENTS.md](REQUIREMENTS.md) for the plan, results and known limits. It has every Must and Should item of 1.0, and what came with 1.1 and 1.2:

- **Build:** drag and drop shapes, holes, threads, bevel and worm gears, patterns, measuring, section view, and splitting a file with several objects into single ones
- **Sketch:** constraints, sizes and formulas, tracing a picture, and the features that make solids
- **Sculpt:** brushes, protected areas, painting, even remesh and fewer triangles
- **Made to size:** objects made from a list of settings, with presets (new in 1.1)
- **Keyboard:** keycaps in eight profiles, for one key or a whole ISO or ANSI set, from a KiCad board or a Keyboard Layout Editor file, with a clicker and a fit strip. A tilted case with a plate around your own board, from a KiCad file or from Gerber and drill files (new in 1.1)
- **Lithophane:** pictures that show when light comes through them, in white or in color, flat, curved, double curved or wavy, with a frame, a foot or a stand, a preview lit from behind and of each layer of color, and a card to measure your filaments (new in 1.1)
- **SCAD:** shapes from OpenSCAD files, with a settings panel, the code beside the view, and a new result when a file changes. Needs a current [OpenSCAD](https://openscad.org/downloads.html#snapshots) on the computer (new in 1.1)
- **AI:** AI apps on the same computer, such as Claude, can work in the open design over MCP. Off until you switch it on (new in 1.1)
- **Heads:** heads to wear in anime, doll or furry style, made to your measurements, each part of the face tuned with sliders, with separate eye pieces, a hinge or a lift-off back, openings for air, marks on your own reference pictures, and sculpting that leaves the inside alone (new in 1.2)
- **Maps:** a model of a real place from OpenStreetMap, with ground, buildings, roads, water and green areas as layers (new in 1.2)
- **Blocks:** building with whole, part, slanted and round blocks that turn to the side they are put on, with mirrors (new in 1.2)
- **Blocks, Heads, Keyboard, Lithophane, Maps, Mechanism, SCAD, Sign, Track:** plugins that can be switched off in the app, or pinned to one of two places in the mode bar

It imports STL, 3MF, OBJ, STEP, SVG, DXF and pictures, and boards from KiCad and Gerber files for the Keyboard plugin, and exports STL, 3MF, GLB and STEP.

## Build and test

Needs Xcode, Node, CMake and Rust with the `stable-aarch64-apple-darwin` toolchain.

```bash
npm install && npm --prefix ui install
npm run build    # makes target/release/bundle/macos/EKCAD.app
npm test
cargo run --release -p ekcad-core --example speed
cargo run --release -p ekcad-core --example export -- design.ekcad out.3mf
```

## Release

1. Set the new version in `src-tauri/tauri.conf.json` and the four `Cargo.toml` files of the crates, commit and push. A version with a dash, such as `1.2.0-rc-1`, becomes a pre-release.
2. Run `scripts/release.sh` on a Mac that has the Developer ID certificate. It tests, builds, signs and notarizes the app, makes the tag, and puts a DMG on its release page. At the same time it has GitHub build the installer for Windows, which goes on the same page. That one is not signed. `--mac-only` leaves Windows out.

Pushing a tag builds nothing. To only try the build for Windows, run `gh workflow run release.yml --ref BRANCH -f system=windows` and take the installer from the finished run. As a spare way, [GitHub Actions](.github/workflows/release.yml) can build a tag when started by hand: `gh workflow run release.yml --ref 1.2.0`. That app is not notarized, so macOS blocks its first start until you click "Open Anyway".

If an included part changed, run `python3 scripts/licenses.py` after a release build and commit `licenses/`. The release stops if that list is out of date.

## Layout

| Folder | What it holds |
|---|---|
| `crates/ekcad-core` | Geometry: solids, signs, mechanisms and their motion, track, sculpting, remeshing, import and export. No graphics |
| `crates/ekcad-view` | The native 3D view and the engine thread that owns the design |
| `crates/ekcad-ai` | The small helper that an AI app starts. It speaks MCP and passes calls to the open EKCAD |
| `src-tauri` | The app shell for Mac and Windows |
| `vendor/cadrum` | cadrum 0.9.3, with uneven stretching added (`transform_stretch`) |
| `ui` | Panels and toolbars (React) |
| `licenses` | Licenses of the included parts, shown in the app and kept in the DMG |
| `scripts` | Makes the list of included licenses, and releases the app |

Raise `RECIPE` in `crates/ekcad-core/src/eval.rs` whenever the same step starts to give a different shape. Otherwise existing files keep showing their old saved result.

The app keeps your library parts, track systems, track pieces, presets and the recovery copy in `~/Library/Application Support/com.eklab.ekcad`.

## The AI connection

Click AI at the top, switch it on, and give the shown command to your AI app. EKCAD has no AI inside and sends your design nowhere itself. What the AI app sees of your design goes to the company that makes it.

The AI app starts `EKCAD.app/Contents/MacOS/ekcad --mcp` (on Windows `ekcad.exe --mcp`), which reaches the open EKCAD through a socket file that only you can open, with a key that changes at every start. Nothing listens on a network.

The tools, with everything an AI reads about them, are in `crates/ekcad-view/src/tools.rs`. What they do is in `engine/doing.rs`, and how a call is run, undone and asked about is in `engine/helping.rs`. To try them without a window or an AI, run `cargo run --release -p ekcad-ai --example headless -- FOLDER` and talk MCP to `--example helper -- FOLDER`.

## Maps, molecules and the internet

Only Maps and Molecule use the internet, and each only after you agreed to it in the app. Maps asks OpenStreetMap for pictures of the map, Nominatim for places, an Overpass server for streets and buildings, and Mapterhorn or Terrain Tiles for heights. All of them can be changed under "Servers". They see your internet address and what you ask for. Models made from the data have to name "© OpenStreetMap contributors", which is why it is on the underside.

Molecule asks the Protein Data Bank (rcsb.org) for proteins and DNA, and PubChem for small molecules. They see your internet address and what you search for or choose. A file you already have opens without the internet.

What was agreed and the servers are in `Maps.json`, and answers in `Map cache`, both next to the presets. How the servers are asked, and how often, is in `crates/ekcad-view/src/fetch.rs`.

## Adding a plugin

Add an entry to `PLUGINS` in `ui/src/plugins.tsx` with its tools, columns, right-click menu and keys. What it makes is a step kind in `crates/ekcad-core`, and what it does while open is a module in `crates/ekcad-view/src/engine`.

## Adding an object with settings

Write a `Maker` like `crates/ekcad-core/src/storage_box.rs`: its settings, its ready-made presets, the names of its bodies and a function that builds them. Add it to `MAKERS` in `object.rs`, say in `place` whether Build, Keyboard or Lithophane offers it, and give it an icon in `ui/src/fields.tsx`. The settings panel, presets, formulas, undo and saving then work without more code.

An AI app can use the new object at once, because its tools read the same list.

Mesh data never enters the web page. The page sends small commands and shows the state it gets back.

## License

Copyright 2026 Edward Wong and EKLAB, who own EKCAD.

EKCAD is source-available under the [PolyForm Noncommercial License 1.0.0](LICENSE.md). It is free for personal and other noncommercial use. **Business use needs written approval from EKLAB or Edward Wong.**

Parts made by others keep their own licenses, among them OpenCASCADE (LGPL 2.1 with an exception) and cadrum (MIT). All are in [licenses](licenses), with [how to build EKCAD with a changed kernel](licenses/changing-the-kernel.md). In the app they are under Settings > License.
