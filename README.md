# EKCAD

A Mac app for designing 3D-printable toys and models. See [REQUIREMENTS.md](REQUIREMENTS.md) for the plan, results and known limits. Version 1.0 has every Must and Should item:

- **Build:** drag and drop shapes, holes, threads, bevel and worm gears, patterns, measuring, section view
- **Sketch:** constraints, sizes and formulas, tracing a picture, and the features that make solids
- **Sculpt:** brushes, protected areas, painting, even remesh and fewer triangles
- **Mechanism, Track, Sign:** plugins that can be switched off in the app

It imports STL, 3MF, OBJ, STEP, SVG, DXF and pictures, and exports STL, 3MF, GLB and STEP.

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

1. Set the new version in `src-tauri/tauri.conf.json` and the three `Cargo.toml` files, and commit.
2. Tag it and push the tag: `git tag 1.1 && git push origin 1.1`.

[GitHub Actions](.github/workflows/release.yml) then tests and builds the app and puts a DMG on the tag's release page. It stops if the tag and the version differ. The app is not notarized, so macOS blocks the first start until you click "Open Anyway" in System Settings > Privacy & Security.

## Layout

| Folder | What it holds |
|---|---|
| `crates/ekcad-core` | Geometry: solids, signs, mechanisms and their motion, track, sculpting, remeshing, import and export. No graphics |
| `crates/ekcad-view` | The native 3D view and the engine thread that owns the design |
| `src-tauri` | The Mac app shell |
| `vendor/cadrum` | cadrum 0.9.3, with uneven stretching added (`transform_stretch`) |
| `ui` | Panels and toolbars (React) |

Raise `RECIPE` in `crates/ekcad-core/src/eval.rs` whenever the same step starts to give a different shape. Otherwise existing files keep showing their old saved result.

The app keeps your library parts, track systems, track pieces and the recovery copy in `~/Library/Application Support/com.eklab.ekcad`.

## Adding a plugin

Add an entry to `PLUGINS` in `ui/src/plugins.tsx` with its tools, columns, right-click menu and keys. What it makes is a step kind in `crates/ekcad-core`, and what it does while open is a module in `crates/ekcad-view/src/engine`.

Mesh data never enters the web page. The page sends small commands and shows the state it gets back.

## License

Copyright 2026 Edward Wong and EKLAB, who own EKCAD.

EKCAD is source-available under the [PolyForm Noncommercial License 1.0.0](LICENSE.md). It is free for personal and other noncommercial use. **Business use needs written approval from EKLAB or Edward Wong.**

Parts made by others keep their own licenses, among them OpenCASCADE (LGPL 2.1 with an exception) and cadrum (MIT).
