# EKCAD overview

A guide for a developer joining the team. It explains what the app is, how the pieces fit, and where to look when you change something.

For the product plan and what each stage delivered, see [REQUIREMENTS.md](REQUIREMENTS.md), [PLAN-1.1.md](PLAN-1.1.md) and [PLAN-1.3.md](PLAN-1.3.md). For how to build, test and release, see [README.md](README.md).

---

## 1. What this app is

EKCAD is a desktop CAD app for macOS and Windows for designing 3D-printable toys and models. You work in one design. Modes are tools and views on that same design: Build, Sketch, Sculpt, and plugins such as Mechanism, Track, Sign, Keyboard, Lithophane, Heads, Maps, Blocks, Molecule and SCAD.

The app is personal, and offline. The 3D picture is drawn by native Rust (Metal on a Mac and Direct3D 12 on Windows, through `wgpu`). What else differs is in `ekcad-core/src/system.rs`, `src-tauri/src/native_view_windows.rs` and `ui/src/system.ts`. The panels, menus and toolbars are a React page in a Tauri window.

Three ideas explain almost every file:

1. **One design, one timeline.** Everything you make is a step. Modes never open a second document.
2. **The design lives in Rust.** The web page never holds mesh or solid data. It sends small commands and draws the state it gets back.
3. **Solids and meshes sit side by side.** Solids are exact and stay editable by dimension. Meshes are triangles you can sculpt. Combining them always yields a mesh.

Units in the model are millimetres. `x` goes right, `y` goes back, `z` goes up. The print bed is the plane `z = 0`.

---

## 2. How the process is laid out

```mermaid
flowchart TB
  subgraph window["One macOS window"]
    page["React page<br/>panels, menus, toolbars<br/>transparent over the 3D view"]
    metal["Native Metal view<br/>behind the page"]
  end

  subgraph tauri["src-tauri"]
    shell["main.rs<br/>Tauri commands, menus, quit"]
    attach["native_view.rs<br/>puts the Metal view behind WKWebView"]
  end

  subgraph view["crates/ekcad-view"]
    engine["Engine thread<br/>owns the design, camera, GPU"]
    worker["Worker thread<br/>rebuild, files, export"]
    mover["Motion thread<br/>mechanism playback"]
    scripts["SCAD runner"]
    link["Unix socket<br/>AI helper"]
  end

  subgraph core["crates/ekcad-core"]
    design["Design + timeline"]
    eval["Evaluator<br/>steps → bodies"]
    geom["Solids, meshes, sculpt"]
  end

  helper["ekcad --mcp<br/>crates/ekcad-ai"]

  page -->|"invoke send(commands)"| shell
  shell --> engine
  engine -->|"event state"| page
  attach --> engine
  engine --> metal
  engine --> worker
  engine --> mover
  engine --> scripts
  worker --> eval
  eval --> design
  eval --> geom
  helper --> link
  link --> engine
```

| Folder | Role |
|---|---|
| `src-tauri` | The app. Starts Tauri, attaches the native view, forwards commands. |
| `ui` | React panels. No geometry. |
| `crates/ekcad-view` | Camera, GPU, engine thread, plugins while they are open, AI tools. |
| `crates/ekcad-core` | Geometry, timeline, evaluation, file format, import and export. Knows nothing about windows. |
| `crates/ekcad-ai` | The small MCP helper an AI app starts. It talks to the open EKCAD over a local socket. |
| `vendor/cadrum` | OpenCASCADE bindings, with one-axis stretch added. |

`ekcad-core` is the place for shapes. `ekcad-view` is the place for interaction. The page is the place for labels, fields and buttons.

---

## 3. The window you see

The page is a CSS grid: a mode bar on top, a tool column on the left, a transparent hole in the middle, property columns on the right, a timeline at the bottom, and a status line.

```
┌──────────────────────────────────────────────────────────┐
│  Mode bar: Build  Sketch  Sculpt  [pinned plugins]  More │
├──────────┬───────────────────────────────┬───────────────┤
│ Tools    │                               │ Properties    │
│          │   3D view (native, behind)    │ and selection │
│          │   page is see-through here    │               │
├──────────┴───────────────────────────────┴───────────────┤
│  Timeline + rollback bar                                 │
├──────────────────────────────────────────────────────────┤
│  Grid, units, busy text, warnings                        │
└──────────────────────────────────────────────────────────┘
```

`ui/src/Viewport.tsx` is that hole. It reports its size and pointer events to Rust. The Metal view sits **behind** the transparent `WKWebView` (`src-tauri/src/native_view.rs`). Clicks in the hole never hit a canvas in JavaScript; they become `Command::Pointer` on the engine thread.

Build, Sketch and Sculpt always stay in the mode bar. Two plugin places can be pinned. The rest live under More. That logic is in `ui/src/plugins.tsx`.

---

## 4. How a click becomes a shape

The page and the engine talk in one direction each: commands in, state out.

```mermaid
sequenceDiagram
  participant User
  participant Page as React page
  participant Tauri as src-tauri
  participant Engine as Engine thread
  participant Worker as Worker thread
  participant GPU as Metal view

  User->>Page: drag a box onto the bed
  Page->>Tauri: invoke send([commands])
  Tauri->>Engine: Command over mpsc
  Engine->>Engine: add a Shape step to Design
  Engine->>Worker: Job::Evaluate
  Worker->>Worker: Evaluator rebuilds changed steps
  Worker-->>Engine: Command::Done
  Engine->>GPU: upload only what changed
  Engine-->>Page: event "state" (names, timeline, selection)
  Page->>Page: redraw panels
  GPU->>User: new picture
```

Important details:

- `ui/src/engine.ts` queues commands and sends them in batches, so order is kept.
- `src-tauri/src/main.rs` command `send` writes those commands into the engine inbox.
- The engine loop (`crates/ekcad-view/src/engine.rs`, `Engine::run`) drains the inbox, ticks playback and autosave, publishes `State`, then draws a frame.
- Slow work (rebuild, save, load, export, remesh, import) goes to `crates/ekcad-view/src/worker.rs`, so the view stays live.
- `State` is small on purpose: body names, timeline rows, which mode is open, warnings. Large extras such as sign outlines, lithophane pictures, SCAD text and map tiles are asked for with separate Tauri commands.

Mesh vertices never cross into the web page. If you find yourself wanting to send a mesh to React, that is the wrong layer.

---

## 5. The design file

A design is an ordered list of steps. Bodies are **results** of steps. The file on disk is a zip named `.ekcad`.

```mermaid
flowchart LR
  subgraph file["design.ekcad  (zip)"]
    json["design.json<br/>timeline, parameters, filaments"]
    imports["import/…  original files"]
    sculpt["sculpt/….mesh  sculpt layers"]
    results["results/…  saved solids and meshes"]
  end

  json --> Design
  Design --> Step1["Step 1  Shape: box"]
  Design --> Step2["Step 2  Sketch"]
  Design --> Step3["Step 3  Feature: extrude"]
  Design --> Step4["Step 4  Sculpt"]
  Step1 --> BodyA["Body (1, 0)"]
  Step3 --> BodyB["Body (3, 0)"]
  Step4 --> BodyC["Body (4, 0)"]
```

Read `crates/ekcad-core/src/design.rs` first. The types that matter:

| Type | Meaning |
|---|---|
| `Design` | Steps, rollback position, named parameters, filaments. |
| `Step` | One timeline row: an `Op`, its outputs (`Out`), optional sculpt layer, optional imported bytes. |
| `Op` | What the step does: shape, sketch, extrude, combine, sculpt, mechanism, track, and so on. |
| `BodyId(step, index)` | Which step made the body, and which of that step’s results it is. |
| `Out` | Name, place, hole flag, hidden, locked, colour. Placement lives here, not in the geometry. |

A step id never changes and is never reused. Undo restores an earlier `Design`. The engine keeps 100 undo steps, and fewer sculpt snapshots because those are large.

The rollback bar only evaluates `design.active()`: the first `rollback` steps. Later steps stay in the file and come back when you drag the bar forward.

Formulas such as `wall * 2` are stored as strings and evaluated against `design.parameters` (`crates/ekcad-core/src/formula.rs`).

The file format is in `crates/ekcad-core/src/file.rs`. Saves write a `.partial` file and rename it, so a crash cannot leave a half-written design. The app also keeps a recovery copy under `~/Library/Application Support/com.eklab.ekcad`.

---

## 6. How a design is rebuilt

`Evaluator` in `crates/ekcad-core/src/eval.rs` walks the active steps in order and produces `Evaluated`: bodies, sketches, planes, and any problems.

```mermaid
flowchart TD
  start["For each active step"] --> sketch{"Sketch, Voronoi or plane?"}
  sketch -->|yes| draw["Solve / place it. No body."]
  sketch -->|no| suppressed{"Suppressed?"}
  suppressed -->|yes| pass["Pass the input body through"]
  suppressed -->|no| inputs["Collect input bodies"]
  inputs --> key["Fingerprint RECIPE + step + inputs + formulas"]
  key --> cache{"Cache hit?"}
  cache -->|yes| reuse["Reuse the saved Made"]
  cache -->|no| build["Build the geometry"]
  build --> fail{"Failed?"}
  fail -->|yes| last["Keep the last good result and record a warning"]
  fail -->|no| store["Store Made in the cache"]
  reuse --> next["Next step"]
  store --> next
  last --> next
  pass --> next
  draw --> next
```

Rules that follow from this:

- An edit rebuilds only steps whose fingerprint changed. Moving a body does not rebuild its shape.
- `RECIPE` in `eval.rs` is part of every fingerprint. **Raise it whenever the same step starts producing a different shape.** Otherwise old files keep showing the saved result.
- A step that fails shows a warning and later steps continue from its last working result (the Fusion 360 behaviour in SK-14).
- The worker owns the evaluator, so finished shapes are built once and reused.

`Part` in `crates/ekcad-core/src/geom.rs` is the common body type:

| `Geom` | What it is | Typical source |
|---|---|---|
| `Solid` | OpenCASCADE B-rep, behind a mutex | Build shapes, sketch features, many makers |
| `Mesh` | Ordinary triangles | Import, signs, some patterns, mixed booleans |
| `Sculpt` | Patch-based mesh for brushes | Sculpt mode |

Exact solids stay exact until a mesh is involved. A boolean of a solid and a mesh is a mesh. Mesh-to-solid conversion is out of scope.

---

## 7. Solids, meshes and sculpting

Sculpting is a timeline step (`Op::Sculpt`), not a separate document. The step remembers the original body, a triangle target, and a sculpt layer saved beside the design.

```mermaid
flowchart LR
  solid["Original solid or mesh"] --> remesh["Remesh to a sculpt mesh"]
  remesh --> brushes["Brush strokes on patches"]
  brushes --> layer["Sculpt layer saved in the file"]
  solid -->|"original changes"| again["Automatic remesh"]
  layer --> transfer["Put sculpt and paint back, best effort"]
  again --> transfer
  transfer --> result["Sculpted body"]
```

The sculpt mesh is split into patches of about 4096 triangles (`crates/ekcad-core/src/mesh.rs`). A brush only touches the patches under it. Those patches are what get uploaded to the GPU and what undo stores. Remeshing runs between strokes, not during one.

When the original changes, EKCAD remeshes and transfers the sculpt. Areas that no longer match are marked, and the previous sculpt is kept so nothing is lost. You can pause that automatic remesh for heavy models.

Sculpting and drawing share memory in the native view. That is why the 3D picture is not a three.js canvas.

---

## 8. Modes and plugins

Build, Sketch and Sculpt are the core. Everything else is a plugin that can be switched off. A design keeps what a switched-off plugin made. Opening a step of a switched-off plugin turns that plugin on again.

```mermaid
flowchart TB
  design["One Design"]

  subgraph coreModes["Always on"]
    build["Build<br/>shapes, holes, booleans, library"]
    sketch["Sketch<br/>draw, constrain, extrude, revolve, sweep, loft"]
    sculpt["Sculpt<br/>brushes, mask, paint, remesh"]
  end

  subgraph plugins["Plugins  ui/src/plugins.tsx"]
    keyboard["Keyboard"]
    mechanism["Mechanism"]
    track["Track"]
    sign["Sign"]
    litho["Lithophane"]
    scad["SCAD"]
    heads["Heads"]
    maps["Maps"]
    molecule["Molecule"]
    blocks["Blocks"]
  end

  addon["Addon: Voronoi<br/>ui/src/addons.ts"]

  design --- coreModes
  design --- plugins
  design --- addon
```

A plugin is one entry in `PLUGINS`:

- `ui/src/plugins.tsx` — tools, columns, menu, keys, how to open and close.
- A step kind (`Op::…`) in `ekcad-core`.
- A module under `crates/ekcad-view/src/engine/` for what happens while that mode is open.

| Plugin | Core | Engine while open | Page |
|---|---|---|---|
| Keyboard | `keyset.rs`, `keycap.rs`, `case.rs` | `keying.rs`, `casing.rs` | `Keyboard.tsx`, `Case.tsx` |
| Mechanism | `mechanism.rs`, `motion.rs`, `teeth.rs` | `moving.rs` | `Mechanism.tsx`, `BenchView.tsx` |
| Track | `track.rs`, `rails.rs`, `ways.rs` | `tracking.rs` | `Track.tsx` |
| Sign | `sign.rs` | `signing.rs` | `Sign.tsx`, `FlatView.tsx` |
| Lithophane | `litho.rs` | `lighting.rs` | `Litho.tsx` |
| SCAD | `scad.rs` | `scripting.rs` | `Scad.tsx` |
| Heads | `heads.rs`, `head/` | `heading.rs` | `Head.tsx` |
| Maps | `maps.rs`, `land.rs` | `mapping.rs` | `Map.tsx` |
| Molecule | `molecule.rs`, `chem.rs` | `molecules.rs` | `Molecule.tsx` |
| Blocks | `blocks.rs` | `blocking.rs` | `Blocks.tsx` |

Voronoi is an addon: it adds a step kind used from Build and Sketch, without its own mode.

Mechanism is the only mode that plays motion. Gears and linkages are simulated in 2D, arranged on planes, checked for collisions, then turned into printable parts. Track checks geometry; it does not run a vehicle.

---

## 9. Objects made from settings

Some bodies are not drawn by hand. A `Maker` describes its settings once; the shared panel, presets, formulas, undo, saving and the AI tools all follow from that list.

```mermaid
flowchart LR
  maker["Maker in object.rs / MAKERS"] --> panel["Shared settings panel"]
  maker --> file["Saved Object values"]
  maker --> ai["AI list_objects"]
  panel --> step["Op::Object or a dedicated Op"]
  file --> step
  step --> eval["Evaluator builds the bodies"]
```

Makers live in `crates/ekcad-core/src/object.rs` (`MAKERS`). Examples: storage box, key set, clicker, fit strip, keyboard case, lithophane, filament card, head, map, molecule.

To add one: write a maker like `storage_box.rs`, add it to `MAKERS`, say in `place` which modes offer it, and give it an icon in `ui/src/fields.tsx`.

---

## 10. Threads

The UI thread must never wait on geometry.

| Thread | Owns | Talks by |
|---|---|---|
| Tauri / AppKit main | Window, menus, attaching the Metal view | Tauri commands |
| Engine | Design, selection, camera, GPU, open mode | `mpsc` of `Command` |
| Worker | Evaluator, files, export, remesh, import | `Job` in, `Done` back as a command |
| Mover | Mechanism playback and 3D pieces | Commands back to the engine |
| SCAD runner | External OpenSCAD process | Commands back to the engine |
| AI socket | Incoming helper calls | Commands back to the engine |

The engine publishes `State` after handling input. The page listens for the `state` event and also reads the latest snapshot on startup, in case the first event arrived before React was listening.

On quit, Tauri sends `Command::Quit` and waits up to 15 seconds so unsaved work can be kept.

---

## 11. Colour, import and export

Bodies store a filament **number**, not an RGB colour. Changing a filament in the palette changes it everywhere. The default palette has eight slots (`crates/ekcad-core/src/color.rs`). Painted sculpt colours use the alpha channel as a mark so they survive a remesh of the original.

| Direction | Formats | Code |
|---|---|---|
| Import shapes | STL, 3MF, OBJ, STEP | `import.rs`, `bring.rs` |
| Import drawings | SVG, DXF, pictures | `sign.rs`, `trace.rs` |
| Import boards | KiCad, Gerber | `board.rs`, `gerber.rs` |
| Export | STL, 3MF, GLB, STEP | `export.rs` |

STL cannot carry colour. Coloured work goes out as 3MF. Bambu Studio is the source of truth for colour; EKCAD’s colour export is best effort. “Open in Bambu Studio” is part of export.

Before export the worker can check watertightness, thin walls and bed fit (`repair.rs`).

---

## 12. The AI connection

EKCAD has no model inside it. An AI app on the same computer can work on the **open** design after you switch AI on.

```mermaid
sequenceDiagram
  participant AI as AI app
  participant Helper as ekcad --mcp
  participant Socket as Unix socket
  participant Engine as Engine thread
  participant Page as React page

  AI->>Helper: MCP tool call
  Helper->>Socket: letter with session key
  Socket->>Engine: Command::Help
  Engine->>Engine: same edits as the UI
  Engine-->>Page: state update, person sees the change
  Engine-->>Helper: Answer
  Helper-->>AI: text and optional pictures
```

- Tool names and descriptions: `crates/ekcad-view/src/tools.rs`
- What each tool does: `crates/ekcad-view/src/engine/doing.rs`
- How a call is run, undone and asked about: `engine/helping.rs`
- Socket and key: `crates/ekcad-view/src/link.rs`
- MCP process: `crates/ekcad-ai`

Nothing listens on a network. The socket lives in the app data folder, only this user can open it, and the key changes at every start. Tools that change the design go through the same edits as the interface. Save, export and delete ask the person in the window first.

To try tools without a window:

```bash
cargo run --release -p ekcad-ai --example headless -- FOLDER
cargo run --release -p ekcad-ai --example helper -- FOLDER
```

---

## 13. Network use

The app works offline. Only Maps and Molecule use the internet, and only after you agree in the app.

- Maps: OpenStreetMap tiles, Nominatim, Overpass, height tiles. See `crates/ekcad-view/src/fetch.rs`.
- Molecule: Protein Data Bank and PubChem.

Agreement and server choices live in `Maps.json` next to the presets. Map answers are cached in `Map cache`.

---

## 14. Where to start reading

A useful first day:

1. `README.md` and this file.
2. `src-tauri/src/main.rs` and `native_view.rs` — how the window is put together.
3. `ui/src/engine.ts` and `ui/src/Viewport.tsx` — the page’s only link to Rust.
4. `crates/ekcad-core/src/design.rs` — the timeline.
5. `crates/ekcad-core/src/eval.rs` — rebuild, cache, last good result, `RECIPE`.
6. `crates/ekcad-view/src/engine.rs` — `start`, `Engine::run`, `Command`, `State`.
7. One mode end to end. Sketch is a good choice: `ui/src/Sketch.tsx`, `engine/sketching.rs`, `engine/features.rs`, `sketch.rs`, `solve.rs`, `feature.rs`.

Then pick the area you will change and read its core module plus its engine module.

Tests live next to the crates:

- `crates/ekcad-core/tests/` — geometry, files, mechanisms, track, and so on.
- `crates/ekcad-view/tests/` — engine behaviour without a window.

`npm test` runs `cargo test --release`. Geometry is unusable without optimisation, so even debug builds use `opt-level = 1` for the workspace and `3` for dependencies.

---

## 15. How to make a typical change

**A new Build tool that edits the timeline**

1. Add or extend an `Op` if the result must be saved.
2. Teach `Evaluator` to build it.
3. Add a `Command` and handle it on the engine.
4. Mirror the command type in `ui/src/engine.ts` and add the button in the page.
5. Write a core test for the shape, and a view test if interaction matters.
6. Raise `RECIPE` if existing steps would now rebuild differently.

**A new plugin**

Follow the README: one `PLUGINS` entry, one step kind, one engine module. Keep geometry in `ekcad-core`. Keep pointer handling and open-mode state in `ekcad-view`. Keep labels and fields in `ui`.

**A drawing or GPU change**

Stay in `ekcad-view` (`gpu.rs`, `camera.rs`, `handles.rs`, `shader.wgsl`). The page only reports the view rectangle and pointer.

**A file-format change**

Bump `VERSION` in `file.rs` and keep old files readable if you can. Saved results are a cache: if the fingerprint no longer matches, the step rebuilds.

---

## 16. House rules that are easy to miss

- Mesh data stays in Rust. The page sends commands and shows state.
- One design file. Modes are views on it.
- A failed step warns and keeps the last good result.
- Raise `RECIPE` when a step’s shape recipe changes.
- Shortcuts, units, printer and export choices belong to the app, not to the design. Filaments, parameters and the timeline belong to the design.
- Library parts, track systems, presets and recovery live in `~/Library/Application Support/com.eklab.ekcad`.
- Do not add fake data to the running app. Tests may use fixtures.
- SCAD needs a current OpenSCAD on the computer. EKCAD runs it; it does not vendor it.
- The license is PolyForm Noncommercial. Bundled parts keep their own licenses under `licenses/`.

---

## 17. Mental model in one paragraph

You are looking at a timeline of steps. The engine owns that timeline, rebuilds bodies on a worker, and draws them with Metal. The React page is a remote control: it never sees the triangles. Modes and plugins are different remote controls for the same timeline. When you change a number, the evaluator rebuilds only the steps that depend on it, and if a later step breaks, the last shape that worked stays on screen with a warning. That is the whole app.
