# EKCAD

A Mac app for designing 3D-printable toys and models. See [REQUIREMENTS.md](REQUIREMENTS.md) for the plan. Stages 0 (prototype), 1 (Build mode, basic sculpting, color and export), 2 (Sketch mode and features), 3 (Sign mode, with SVG, DXF and picture import) and 4 (Mechanism mode: linkages and gears that move, and the parts to print them) are built. Build mode also has bevel gears and worm gears.

## Build and test

Needs Xcode, Node, CMake and Rust with the `stable-aarch64-apple-darwin` toolchain.

```bash
npm install && npm --prefix ui install
npm run build    # makes target/release/bundle/macos/EKCAD.app
npm test
cargo run --release -p ekcad-core --example speed
cargo run --release -p ekcad-core --example export -- design.ekcad out.3mf
```

## Layout

| Folder | What it holds |
|---|---|
| `crates/ekcad-core` | Geometry: solids, signs, mechanisms and their motion, sculpting, remeshing, import and export. No graphics |
| `crates/ekcad-view` | The native 3D view and the engine thread that owns the design |
| `src-tauri` | The Mac app shell |
| `vendor/cadrum` | cadrum 0.9.3, with uneven stretching added (`transform_stretch`) |
| `ui` | Panels and toolbars (React) |

Raise `RECIPE` in `crates/ekcad-core/src/eval.rs` whenever the same step starts to give a different shape. Otherwise existing files keep showing their old saved result.

The app keeps your library parts and the recovery copy in `~/Library/Application Support/com.eklab.ekcad`.

Mesh data never enters the web page. The page sends small commands and shows the state it gets back.
