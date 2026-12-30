# EKCAD requirements

Status: draft 5, 2026-12-24, with four rounds of notes applied. Approved. Stages 0 to 5 are built; results are in sections 10 to 19.

EKCAD is an installable desktop app for designing 3D-printable things. It combines Tinkercad's drag-and-drop ease, Fusion 360's sketch-to-solid workflow, and dedicated modes for mechanisms (gears and linkages), track, signs and sculpting. It is for toy and game models.

**How to review:** change any priority or strike any line below. Refer to items by ID (for example "drop SK-9, make GR-6 a Must").

Priorities: **Must** = needed for version 1.0. **Should** = wanted in 1.0, can slip. **Later** = after 1.0.

---

## 1. Decisions

| # | Topic | Decision |
|---|---|---|
| D1 | App shell | Tauri |
| D2 | Operating system | macOS, and Windows since 1.3.1 |
| D3 | Purpose | Toy models and game models |
| D4 | Motion preview | Gears and linkages only, and it comes first in Mechanism mode. No moving vehicle on track |
| D5 | "Handy tools" | Modes optimized for a type of design: Mechanism (2D and 3D), Track, Sculpt, and Sign (2D artwork with a different height per segment) |
| D6 | Slicer | Bambu Studio, which is the source of truth for color. EKCAD's color export is best effort |
| D7 | Use | Personal |
| D8 | Core language | Rust wherever a good option exists; C++ libraries only where Rust has no equal |
| D9 | File | One EKCAD design file. Modes are tools and views acting on that same design |
| D10 | Changing an original | Automatically remeshes any mesh made from it |
| D12 | Sculpting speed | Follow Blender's approach as closely as possible: native Rust sculpting and graphics sharing memory |
| D13 | Mesh to solid | Out of scope |
| D14 | Track | A generic track designer for any toy or model. Matching real products is left to the designer |
| D15 | Plugins | Build, Sketch and Sculpt are the core. Mechanism, Track and Sign are plugins that can be switched off, and later modes join them |
| D11 | Broken timeline step | Warn, and carry on from the last result that worked, as Fusion 360 does |

Assumptions still open to correction:

- **A1. Bed size** is selectable, defaulting to 256 x 256 x 256 mm, with a 0.4 mm nozzle. The printer model has not been stated.
- **A2. "Game model"** is read as both printed tabletop pieces and models for video games, so GLB export is included (IO-9).

Confirmed wording:

- **Plane** (in a linkage): a flat layer that parts sit on, with its own thickness.
- **Surface finish** (in a mechanism): edge style, spokes or cut-outs, and surface texture.

---

## 2. Core ideas

1. **One design file, six modes.** Modes are different views and tools acting on the same design, never separate documents. Switching is one click and keeps your selection and camera. Everything made in any mode is a step in the same timeline and can be used in every other mode.

   | Mode | For |
   |---|---|
   | Build | Dragging, dropping and combining shapes |
   | Sketch | Dimensioned 2D drawings turned into 3D |
   | Mechanism | Gears and linkages: prove the motion in 2D, check it in 3D, then turn it into parts |
   | Track | Roller coasters, toy track and model train track |
   | Sign | Flat artwork where each segment gets its own height and color |
   | Sculpt | Freeform shaping, remeshing and painting |

2. **Two kinds of body.** *Solid* bodies are exact and editable by dimension. *Mesh* bodies are triangles that can be sculpted. The app always shows which kind you have.
3. **Parametric by default.** Every solid, gear, linkage and track remembers its inputs, so changing a number rebuilds it.

### Solid and mesh together

Solid and mesh bodies live side by side in the same design. You can align, color, combine and cut them against each other, and export them together to STL or 3MF.

**Solid to mesh** is a saved step in the timeline, not a one-time conversion:

1. The step remembers its settings (detail level, remesh size) and stays linked to the original solid.
2. Sculpting and painting are saved as a layer on top of that mesh.
3. Changing the original remeshes automatically, then puts the sculpt layer back onto the new shape.
4. Putting the sculpt back is best effort. It works well for small changes. Where the surface moved a lot or disappeared, EKCAD marks those areas and keeps the previous version so nothing is lost.

**Mesh to solid is out of scope** (D13). The original solid is always kept, so you can go back to it at any time, without the sculpting. Imported meshes stay as meshes, and can still be combined with solids (BD-9).

---

## 3. Functional requirements

### 3.1 Build mode (Tinkercad style)

| ID | Requirement | Priority |
|---|---|---|
| BD-1 | Drag shapes from a library onto a workplane: box, cylinder, sphere, cone, torus, wedge, pyramid, prism, tube, text | Must |
| BD-2 | Move, rotate and scale with on-screen handles, and type exact values | Must |
| BD-3 | Snap to grid, faces, edges and centers | Must |
| BD-4 | Mark any shape as a "hole", then group to cut it out | Must |
| BD-5 | Union, subtract, intersect; ungroup restores the originals | Must |
| BD-6 | Place a temporary workplane on any flat face, or keep named work planes at an offset or angle to draw on, drop on and snap to | Must |
| BD-7 | Object tree with name, show/hide, lock and group | Must |
| BD-9 | Combine a mesh body with a solid body (union, subtract, intersect); the result is a mesh and both originals are kept | Must |
| BD-8 | Save your own parts to a reusable library | Must |

### 3.2 Sketch mode: 2D to 3D (Fusion 360 style)

| ID | Requirement | Priority |
|---|---|---|
| SK-1 | Sketch on a base plane or any flat face | Must |
| SK-2 | Line, rectangle, circle, arc, polygon, slot, spline, text | Must |
| SK-3 | Trim, extend, offset, mirror, fillet, construction lines, copy and paste, circular and rectangular patterns, live symmetry, freehand and pull curves | Must |
| SK-4 | Constraints: coincident, horizontal, vertical, parallel, perpendicular, tangent, equal, concentric, symmetric | Must |
| SK-5 | Driving dimensions, with a clear display of under- and over-constrained sketches | Must |
| SK-6 | Extrude (add, cut, intersect, with taper) and revolve | Must |
| SK-7 | Sweep along a path, and loft between profiles | Must |
| SK-8 | Fillet, chamfer, shell | Must |
| SK-9 | Named parameters and formulas, such as `wall = 2` and `width = wall * 10` | Should |
| SK-10 | Timeline: edit, reorder, suppress or roll back earlier steps, with a draggable rollback bar | Must |
| SK-14 | A step that fails shows a warning, and later steps continue from its last working result; the warning stays until fixed | Must |
| SK-11 | Import SVG and DXF as sketches (SVG is also the main input for Sign mode) | Must |
| SK-12 | Trace over a reference image, with scale calibration | Should |
| SK-13 | Threads and screw holes in standard metric sizes | Should |

### 3.3 Common tools (available in every mode where they apply)

| ID | Requirement | Priority |
|---|---|---|
| HT-1 | Measure distance, angle, radius, area and volume | Must |
| HT-2 | Align and distribute | Must |
| HT-3 | Mirror, plus linear, circular and along-path patterns | Must |
| HT-4 | Section view | Must |
| HT-5 | Undo and redo across every mode, including sculpting | Must |
| HT-6 | Split a body with a plane, with optional alignment pegs | Must |
| HT-7 | Command search (press a key, type a tool name) and customizable shortcuts | Should |
| HT-8 | View cube: click a side, edge or corner to look from there, drag to turn; home, fit, zoom, and a view without perspective | Must |
| HT-9 | One snap grid control, always in view | Must |
| HT-10 | Right-click menu on the empty view and on objects: copy, cut, paste, duplicate, delete and what else fits | Must |
| HT-11 | Properties in columns: one for the whole design, more for what is selected, each opened and closed on its own | Must |
| HT-12 | Switch plugins on and off. A design keeps what a switched-off plugin made | Must |

### 3.4 Sculpt mode

| ID | Requirement | Priority |
|---|---|---|
| SC-1 | One-click switch from any body, choosing a detail level | Must |
| SC-2 | Brushes: draw, clay, smooth, grab, inflate, crease, flatten, pinch | Must |
| SC-3 | Brush size, strength and falloff; hold a key to invert or smooth | Must |
| SC-4 | X/Y/Z symmetry in any combination, across any work plane, and rotational symmetry | Must |
| SC-5 | **Uniform remesh** at a chosen resolution, one click, with triangle count shown first | Must |
| SC-6 | Remesh fuses overlapping shapes into one watertight surface | Must |
| SC-7 | Remesh keeps painted colors | Must |
| SC-8 | Mask areas to protect them | Must |
| SC-9 | Keep chosen faces flat or fixed, such as mounting faces and holes | Should |
| SC-10 | Reduce triangle count while preserving shape | Must |
| SC-11 | Add detail only under the brush (dynamic topology) | Should |
| SC-12 | Pen tablet pressure | Should |
| SC-13 | Changing the original solid remeshes automatically and puts the sculpt and paint back, best effort, keeping the previous version | Must |
| SC-15 | Pause automatic remeshing, for heavy models | Should |
| SC-14 | Quad remesh with edge flow | Later |

### 3.5 Color

| ID | Requirement | Priority |
|---|---|---|
| CL-1 | Color per body | Must |
| CL-2 | Color per face on solids | Must |
| CL-3 | Paint color with a brush on sculpted meshes | Must |
| CL-4 | Palette limited to your loaded filaments (for example 4 slots) | Must |
| CL-5 | Colors survive grouping, cutting and remeshing | Must |
| CL-6 | Split a model into one body per color | Should |
| CL-7 | Import an image and apply it as color | Later |

### 3.6 Mechanism mode: workflow

Mechanism mode puts motion first. The Windows program *Linkage* by David Rector is the reference for the 2D step.

1. **Simulate in 2D.** Draw simple lines, pivots and gear circles. Run it and adjust until the motion is right. No part shapes yet.
2. **Arrange in 3D.** Put each part on a plane, set plane thickness, and check in 3D that nothing collides.
3. **Build the parts.** Lengths and ratios from step 1 become real, printable gears, bars and pins, using the settings below.

| ID | Requirement | Priority |
|---|---|---|
| ME-1 | Run, pause, step and scrub the motion while still editing | Must |
| ME-2 | Any number of driving inputs, rotating or sliding, each with its own speed | Must |
| ME-3 | When a mechanism cannot move, show which joint or part is the cause | Must |
| ME-4 | Named planes with order, thickness and gap; assign each part to a plane | Must |
| ME-5 | 3D preview with motion, showing planes and highlighting collisions through the full cycle | Must |
| ME-6 | Reorder planes and change thickness from the 3D view | Must |
| ME-7 | Suggest a plane arrangement that avoids collisions | Should |
| ME-8 | Global settings: gear type, tooth size, bar style, joint type, thickness, clearance, edge style, surface finish, color | Must |
| ME-9 | Any part can override any global setting; overrides are marked and can be reset | Must |
| ME-10 | Parts stay linked to the 2D design, so changing a length or ratio rebuilds them | Must |
| ME-11 | Scale the whole mechanism while keeping holes, pins and clearances at printable size | Should |
| ME-12 | Parts list with quantities and sizes | Should |
| ME-13 | Chain or belt drive between two wheels | Later |

### 3.7 Mechanism mode: gears

| ID | Requirement | Priority |
|---|---|---|
| GR-1 | Spur gear from module, tooth count, pressure angle, thickness and bore, with true involute teeth | Must |
| GR-2 | Internal (ring) gear, and rack and pinion | Must |
| GR-3 | Helical and herringbone gears | Must |
| GR-4 | Meshing: drop one gear near another and it snaps to the correct distance and tooth alignment | Must |
| GR-5 | Show the ratio, speed and direction of every gear in a train | Must |
| GR-6 | Planetary gear set builder that rejects tooth counts that cannot assemble | Should |
| GR-7 | Bevel gears, and worm and wheel | Should |
| GR-8 | Print clearance (backlash) setting; warn on undercut or teeth too thin to print | Must |
| GR-9 | Bore options: round, D-shaft, hex, keyway; hubs and spokes | Should |
| GR-10 | Ratio finder: enter a target ratio, get tooth-count options | Should |
| GR-11 | Motion preview: turn one gear and the whole train follows | Must |
| GR-12 | Gears start as simple circles with a ratio; the tooth type is chosen when building | Must |

### 3.8 Mechanism mode: linkages

| ID | Requirement | Priority |
|---|---|---|
| LK-1 | Draw a linkage in 2D from bars, pivots, sliders and fixed points | Must |
| LK-2 | Drag any joint, or run a driving crank, and see it move live | Must |
| LK-3 | Trace the path of any point | Must |
| LK-4 | Templates: four-bar, slider-crank, scissor, parallel, Jansen and Klann walking legs | Must |
| LK-5 | One click turns the proven 2D linkage into 3D bars, pins and spacers, using its planes and settings | Must |
| LK-6 | Joint choices: printed pin, screw, snap-fit, print-in-place, each with adjustable clearance | Must |
| LK-8 | Drive a linkage from a gear train | Must |
| LK-9 | Cams and followers | Later |
| LK-10 | Draw a desired path and have the app propose a linkage | Later |

### 3.9 Track mode

A generic track designer for any toy or model: roller coasters, toy trains, toy roads, model trains, marble runs or your own idea. All use the same tools with different presets.

**Every field below is optional.** Choosing a track system fills in all of them, and you change only what you want, for the whole track or one piece.

| Field | Meaning |
|---|---|
| Cross section | Rail and bed shape, from a preset or your own sketch |
| Tilt | Banking angle at the start and end of a piece |
| Connector | How pieces join, and which ends have one |
| Segment length | 1/8, 1/4, 1/2, full, x2, x4, or an exact length |
| Lanes | Single, double or more, with lane spacing |
| Curve | Radius and angle |
| Height change | Rise or drop across the piece |

| ID | Requirement | Priority |
|---|---|---|
| TR-1 | Free path: draw track as a smooth 3D curve with draggable points, with height and tilt at each point | Must |
| TR-2 | Pieces: snap together from a library, joining automatically at the connectors | Must |
| TR-3 | Mix both methods in one track; help close a circuit | Must |
| TR-4 | Smooth joins, with no kinks or sudden twists; automatic banking option | Must |
| TR-16 | All fields in the table above, set for the whole track or overridden per piece | Must |
| TR-15 | Track systems (presets): roller coaster, toy train, toy road, model train, marble run, and your own saved ones | Must |
| TR-17 | Segment lengths based on one unit length that you set: 1/8, 1/4, 1/2, full, x2, x4 or exact. Warn when a short piece has no room for its connectors | Must |
| TR-18 | Double track, with correct inner and outer curves | Must |
| TR-19 | Split track: left, right and Y junctions, and merges | Must |
| TR-20 | Special pieces: crossing, bridge, slope, station, buffer stop, loop, corkscrew, helix | Must |
| TR-21 | Design your own special piece in any mode, add connectors, and save it to the library | Must |
| TR-22 | Movable switch in a junction, as a printed part | Should |
| TR-5 | Cross sections: twin tube with spine, box rail, wooden style, flat-bottom train rail, grooved toy track, road with walls, marble channel | Must |
| TR-6 | Custom cross section from your own sketch | Must |
| TR-23 | Connectors: peg and socket, puzzle tab, clip, pin, or your own, with adjustable clearance | Must |
| TR-24 | Any track gauge, with common model gauges as starting points: N (9 mm), HO (16.5 mm), O (32 mm) | Should |
| TR-7 | Cross-ties (sleepers) at an adjustable spacing, with optional ballast bed | Must |
| TR-8 | Automatic supports down to the ground or a base, avoiding the track below; movable by hand | Must |
| TR-9 | Split long pieces to fit the print bed, with connectors and part numbers | Must |
| TR-25 | Parts list: how many of each piece the layout needs | Should |
| TR-10 | Matching car or train generated from the track gauge, as a static part | Should |
| TR-12 | Warn where curves, slopes or track spacing are too tight for the vehicle (a geometry check, no motion) | Should |
| TR-26 | Edit a track system and save it as your own, so that all its pieces stay compatible | Must |
| TR-27 | Every lane of a wide piece has a connector of its own at both ends, and each can be continued | Must |
| TR-28 | Handles on the selected piece in the 3D view for length, direction, height and lean | Must |
| TR-29 | Build a ride piece by piece: direction, slope and lean, with a preview of the next piece | Must |
| TR-30 | More junctions, including three ways, fans, crossovers and turntables, and junctions made by hand with any number of ends | Must |
| TR-14 | Terrain base | Later |

### 3.10 Sign mode

For designs that are mainly 2D: signs, name plates, badges, logos, coasters for drinks, key tags.

| ID | Requirement | Priority |
|---|---|---|
| SG-1 | Start from text, drawn shapes, or an imported SVG | Must |
| SG-2 | Artwork is split into closed segments automatically; click one or many to select | Must |
| SG-3 | Give each segment its own height, raised or recessed, by typing or dragging | Must |
| SG-4 | Give each segment its own color | Must |
| SG-5 | Live 2D and 3D views side by side | Must |
| SG-6 | Set height by group: all segments of one color, or a saved height preset | Must |
| SG-7 | Base plate: rectangle, rounded, circle, or an outline that follows the artwork, with optional border | Must |
| SG-8 | Text uses any installed Mac font and stays editable; letters can follow a curve | Must |
| SG-9 | Neighboring segments join with no gaps or overlaps | Must |
| SG-10 | Snap heights to the print layer height | Must |
| SG-11 | Warn on strokes or gaps too thin to print | Must |
| SG-12 | Warn when colors share a layer, which needs more filament changes than one color per height band | Should |
| SG-13 | Trace a PNG or JPG into color segments, with a chosen number of colors | Should |
| SG-14 | Edge style per segment: square, chamfered or rounded | Should |
| SG-15 | Mounting: screw holes, keyholes, magnet pockets, key-ring loop | Should |
| SG-16 | Inlay: separate parts that press-fit together with set clearance | Should |
| SG-17 | Stencil: cut-through letters with automatic bridges | Later |

### 3.11 Files, import and export

| ID | Requirement | Priority |
|---|---|---|
| IO-1 | Export STL (binary), for one body, a selection or everything, with solids and meshes together | Must |
| IO-2 | Export 3MF with units, separate parts, names and colors, with solids and meshes together. Color is best effort; Bambu Studio has the final say | Must |
| IO-3 | Pre-export check: watertight, thin walls, fits the bed; repair where possible | Must |
| IO-4 | Export quality setting with a triangle count preview | Must |
| IO-5 | Import STL, 3MF and OBJ as mesh bodies | Must |
| IO-6 | Import and export STEP | Should |
| IO-7 | "Open in Bambu Studio" button | Must |
| IO-8 | One design file holding every mode's work and the full editable history, plus saved results so it opens quickly; autosave and crash recovery | Must |
| IO-9 | Export GLB with colors, at a chosen triangle count, for game engines | Should |

**STL cannot carry color in any standard way.** Colored models should go out as 3MF. Slicers differ in how they read 3MF color, and Bambu Studio also stores its own filament data in 3MF files. Stage 0 tests which form it reads best. Final color setup happens in Bambu Studio.

---

## 4. Quality requirements

Targets are proposed, to be measured on an Apple M2 Max.

| ID | Requirement |
|---|---|
| NF-1 | Installs as a normal Mac app and works fully offline, with no account |
| NF-2 | Viewport holds 60 fps on a 1 million triangle scene |
| NF-3 | Sculpting stays responsive (30 fps or better) on a 1 million triangle mesh |
| NF-4 | Remeshing to 500,000 triangles takes under 5 seconds |
| NF-5 | Typical dimension edits rebuild in under 1 second; longer work shows progress and can be cancelled |
| NF-6 | Geometry work never freezes the interface |
| NF-7 | Millimeters by default, inches available |
| NF-8 | Automated tests check gear geometry, exported dimensions and watertightness |

## 5. Out of scope

- Mechanical simulation: stress, forces, materials (Mechanism mode simulates motion only)
- CAM and CNC toolpaths
- Converting a mesh into a solid (D13)
- Ready-made presets that fit real Tomica, Plarail or other branded track (D14)
- Built-in slicing or printer control
- Cloud storage and multi-user editing
- Engineering or safety validation of real rides
- Moving vehicle, ride camera or speed estimate on track (D4)
- Windows and Linux versions (D2)
- Photorealistic rendering, character rigging and animation (GLB export is static)

---

## 6. Proposed technology

Versions, licenses and activity were checked on 2026-12-23. Stage 0 now uses the parts it needs.

| Part | Choice | Language | Notes |
|---|---|---|---|
| App shell | Tauri 2 | Rust | |
| Design file, timeline, modes | Built for EKCAD | Rust | |
| Sculpting and remesh | Built for EKCAD | Rust | See section 7 |
| Gears, linkages, track, signs | Built for EKCAD | Rust | |
| Sketch constraints | `ezpz` | Rust | MIT; made for Zoo Design Studio. Must be checked against SK-4. Fallback: planegcs, FreeCAD's solver (C++) |
| 3MF | `threemf` or `lib3mf` crate | Rust | Pick after testing color with Bambu Studio |
| SVG import | `usvg` | Rust | MIT or Apache-2.0 |
| Exact solids | OpenCascade, called from Rust | C++ | LGPL-2.1. Bindings: `cadrum` or `opencascade-sys`. The pure Rust option, `truck`, had its last modeling release in September 2024, and this project needs dependable fillets, shells and STEP |
| Mesh booleans | Manifold, called from Rust (`manifold3d`) | C++ | Apache-2.0; designed to output watertight meshes |
| Interface | React | TypeScript | |
| 3D view | Native Rust view with `wgpu`, drawn with Metal | Rust | Shares memory with the sculpting code, as Blender does. Fallback: three.js (section 7) |

These licenses pose no problem for personal use. Review the LGPL terms if you ever distribute the app.

## 7. How fast sculpting works

Blender is open source, so its approach is known. Forger is closed source and Maxon does not publish its internals, so nothing here claims to describe it. This is general knowledge of the field, plus a summary of Blender's own report on its 2024 rewrite; the full article could not be opened.

The main idea: **never touch the whole model during a stroke.**

| Technique | What it does | In EKCAD |
|---|---|---|
| Split the mesh into chunks | The model is held as a tree of small patches, so finding what is under the brush skips nearly everything | Yes |
| Update only touched chunks | Only changed patches get new positions and shading, and only those go to the graphics card | Yes |
| Use every CPU core | Each core works on different chunks at once | Yes, simple in Rust |
| Compact data layout | Positions sit in plain arrays that a CPU reads quickly | Yes |
| Save only what changed for undo | Undo stores the touched chunks, not a copy of the model | Yes |
| Postpone the costly work | Remeshing runs between strokes, never during one | Yes |
| Native graphics with no copying | The sculpting code and the graphics code share memory | Yes, through a native Rust view |

Blender reports that its 2024 rewrite (version 4.3) made brushes about 8 times faster and entering sculpt mode over 5 times faster, with about 30% less memory. That came from restructuring how data is stored and processed, so EKCAD should start with that structure.

**Why Tauri needs care.** A 1 million triangle mesh is roughly 12 MB of positions and shading. Sending all of it 60 times a second is about 700 MB per second. Sending only a brush area of 2% is about 0.25 MB per frame, which is far more manageable.

**The plan is a native Rust view (`wgpu`).** Rust owns both the mesh and the graphics buffers, so stroke data never passes through the web interface. The web part draws only panels, menus and toolbars. This is the closest match to how Blender works.

The cost is more work up front: selection, handles and camera controls are written in Rust, and the native view has to sit cleanly together with the web panels in one window. Stage 0 proves that first.

**Fallback:** if the two cannot be combined well, run the same Rust sculpting code inside the web view (compiled to WebAssembly) and draw with three.js. The sculpting code is written so that it works either way.

## 8. Main risks

| Risk | Plan |
|---|---|
| Combining a native Rust view with Tauri's web panels in one window | Prove it first in stage 0; the fallback is in section 7 |
| Sculpting speed | Follow section 7, and measure against section 4 in stage 0 |
| Color differences in Bambu Studio | Accepted. Best effort, with Bambu Studio as the source of truth |
| Fillets and shells fail on complex solids, a known weakness of CAD kernels | Clear error on the failing step; never lose the model |
| Timeline edits break later steps that refer to changed faces | Follow Fusion 360: try to resolve, otherwise warn and use the last working result (SK-14) |
| Sculpting does not fit after a large change to the original | Mark the affected areas and keep the previous version (SC-13) |
| Scope: this is several apps in one | One design file and one timeline underneath; each mode is a set of tools on top. Ship in stages |

## 9. Build order

Each stage ends with something you can install and use.

| Stage | Contents | Done when |
|---|---|---|
| 0. Prototype | Tauri app with a native Rust 3D view beside web panels: solid to mesh, sculpt, automatic remesh when the solid changes, STL and 3MF export | Sculpting meets its speed targets, and a mixed solid and mesh export opens in Bambu Studio |
| 1. Foundation and Build | The single design file, timeline with last-working-result fallback, drag and drop, booleans, part library, split, color, export | You can design and print a simple two-color part |
| 2. Sketch | Constraints, extrude, revolve, sweep, loft, timeline | You can design a dimensioned bracket and change it later |
| 3. Sign | Segments, heights, colors, text, SVG import | A multi-height, multi-color sign prints correctly |
| 4a. Mechanism: motion | 2D linkages and gears, simulation, planes, 3D preview | A gear-driven walking leg runs in 2D and 3D with collisions shown |
| 4b. Mechanism: parts | Global and per-part settings, real gears, bars and joints | That same design prints and moves freely |
| 5. Track | Track systems, pieces, double and split track, free path, supports | A toy train layout with a junction and a small closed coaster both print and fit together |
| 6. Sculpt | Full brush set, masking, color painting | You can sculpt and paint a part from any other mode, then print it |
| 7. Version 1.0 | Remaining Must and Should items, polish | All Must items pass |

Stages 3 to 6 can be reordered to match what you want to use first.

## 10. Stage 0 results

Measured on 2026-12-23 on the M2 Max, in the built app unless noted.

| Question | Result |
|---|---|
| Can a native Rust 3D view share a window with Tauri's web panels? | Yes. The three.js fallback is not needed |
| Is sculpting fast enough? (NF-3: 30 fps at 1 million triangles) | 60 fps, limited by the display. One brush dab takes under 1 ms of processor time, also at 2 million triangles (core benchmark) |
| Is remeshing fast enough? (NF-4: 500,000 triangles in 5 s) | About 0.05 s (core benchmark) |
| Does sculpting survive a change to the solid? (SC-13) | Yes, with stretched features following along. Areas with no matching surface are reported |
| Does Bambu Studio read our colors? (IO-2) | Yes, including painted areas. It opens its own color matching step |
| Are exports watertight? (IO-3) | Yes, confirmed by Bambu Studio and by the Manifold library |

Known limits: one adjustable shape, sharp edges are slightly softened by remeshing, about 110 million grid cells at most per remesh, and no project file yet.

## 11. Stage 1 results

Checked on 2026-12-24 on the M2 Max.

| Question | Result |
|---|---|
| Can you design a two-color part? | Yes. A 70 × 30 mm tag with raised text and a hole was made in the app |
| Does it reach Bambu Studio? | Yes. "Open in Bambu Studio" opened its color matching step with exactly two colors. The file is closed and 70 × 30 × 7 mm |
| Does it slice? | The shape does, for the H2C and X1C, using Bambu Studio's command line. That ignores face colors, so a two-filament slice and a real print are **not yet checked** |
| Is sculpting still fast? (NF-3) | Yes: 100 fps at 1 million triangles in the app |
| Do tests pass? | 32 automated tests |

Known limits:

- Snapping (BD-3) uses the edges and centers of each body's bounding box, not every edge.
- Undo after leaving Sculpt removes that whole sculpting session in one step.
- Text has five fonts to choose from.
- Library parts are deleted in Finder.
- The size warning assumes a 256 mm bed.

## 12. Stage 2 results

Checked on 2026-12-24 on the M2 Max.

| Question | Result |
|---|---|
| Can you design a dimensioned bracket? | Yes, made in the app: a plate with two holes, an upright, a fillet and a hole through the upright |
| Can you change it later? | Yes. Changing one named size, or the width in the first sketch, updates everything after it |
| Do later sketches follow the body? | Yes, where they were snapped to its straight edges, corners or hole centers. The same works for constraints and dimensions |
| Is the exported bracket right? | Yes. Bambu Studio's command line reports a closed 60 × 30 × 30 mm part with the calculated volume, and slices it. Not printed |
| Is a busy sketch fast enough? | 324 circles and 18 rectangles: 14 ms per pointer move, 32 ms per step while dragging a circle (engine test, without the window) |
| Do tests pass? | 44 automated tests |

Moved to later:

- SVG and DXF import (SK-11): stage 3, together with Sign.
- Tracing a reference image (SK-12), and threads and screw holes (SK-13): built in stage 7.

Known limits:

- Points that were not snapped or dimensioned to a body stay where they are when the body changes.
- Curved edges of a body can only be snapped to at their ends or center.
- If a change adds or removes edges, a sketch or fillet looks for the most similar edge, which can be the wrong one.

## 13. Additions before stage 3

Checked on 2026-12-24 on the M2 Max.

| Addition | Result |
|---|---|
| Work planes at an offset or an angle | From the bed, a face or another plane, or through a straight edge. They are steps in the timeline |
| Stretching combined bodies on one side | Side handles move only that side. Exact sizes can be typed. The body stays an editable solid |
| Rollback bar | Drag it, use the arrow keys, or the four buttons. The view follows while dragging |
| Copy, paste, mirror and patterns | In Build and in Sketch, with circular and rectangular patterns. Copies in Build follow the original |
| Symmetry in Sketch | Across the axes and any lines, plus repeats around a point, in any combination |
| Symmetry in Sculpt | X, Y and Z, plus repeats around an axis. Centered on the body, the origin or a work plane |
| Free-form sketch tools | Freehand, a curve pulled by its points, and adding points to curves |
| Do tests pass? | 60 automated tests |

Known limits:

- Patterns along a path (part of HT-3) are not built yet.
- The number of copies in a sketch pattern is fixed once it is made. In Build it can be changed later.
- Sketch text cannot be mirrored or turned.
- Dragged bodies do not snap to tilted planes.

## 14. Stage 3 results

Checked on 2026-12-24 on the M2 Max.

| Question | Result |
|---|---|
| Is Sign mode complete? | SG-1 to SG-16 and SK-11 are built. SG-17 (stencil) stays Later |
| Does a sign come out as a sound model? | Yes. Bambu Studio reports one closed part, for a lettered sign and for an 80 mm badge made from an SVG |
| Does it slice? | Yes, 25 and 22 layers with no error, but the command-line run used only one filament. Slicing in several colors has not been checked |
| Is it live? | The badge (20 segments, 5,768 triangles) rebuilds in 42 ms |
| Do tests pass? | 73 automated tests |
| Has one been printed? | Not yet, so "prints correctly" is still open |

Known limits:

- A sign is a mesh. It can be sculpted, combined and exported, but not filleted or sketched on.
- SVG: clips, masks, effects and embedded pictures are left out, and a gradient becomes one color. DXF: text is left out, and binary files are not read. The app says so when it happens.
- Colors are matched to the eight in the palette.
- "One color per layer" works best when each color has its own height. Colors that share a height still share layers.

## 15. Stage 4a results

Checked on 2026-12-24 on the M2 Max.

| Question | Result |
|---|---|
| Does a gear-driven walking leg run in 2D and 3D? | Yes, in both views at once, from one clock. One round is 5.3 s, and it repeats |
| Are collisions shown? | Yes. Parts that touch turn red in both views, are named in the panel, and are marked on the time bar. Distances are checked over the whole round |
| Is it clear what blocks a movement? | Yes. The parts turn yellow, and the panel names the bar and the pivot it cannot reach |
| Can it be edited while running? | Yes. A drag pauses it, applies where the parts are at that moment, and then it goes on |
| Is it live? | Working out one round of the leg (321 positions) took 3 ms, and its 3D parts 14 ms |
| What is built? | ME-1 to ME-7, GR-2, GR-4 to GR-6, GR-10 to GR-12, LK-1 to LK-4 and LK-8. LK-9, LK-10 and ME-13 stay Later |
| Do tests pass? | 87 automated tests |

Known limits (those about 3D parts were solved in stage 4b):

- The base is one plate under all fixed pivots. Fixed pivots reach it through pins, and those pins count in the collision check.
- "Arrange" tries many orders and keeps the best one. If parts still touch, it says so, but it does not prove that no better order exists.
- A motion that does not repeat within the checked time is shown only that far.
- The Klann leg uses the proportions of US patent 6260862, as listed on https://en.wikipedia.org/wiki/Klann_linkage.

## 16. Stage 4b results

Checked on 2026-12-24 on the M2 Max. Nothing has been printed yet.

| Question | Result |
|---|---|
| Does the walking leg become real parts? | Yes, 17 pieces: base, bars, gears with teeth, and caps. Every piece is a body of its own with a name |
| Do the parts move freely? | On the computer, yes. All 9 ready-made mechanisms were built with all 4 kinds of joint and moved through a whole round in 60 steps. No two solid pieces overlapped. A gear turned by half a tooth on purpose was caught |
| Are the teeth right? | Sides are within 0.005 mm of a true involute. Meshed gears, racks and rings of all three tooth types could be turned by 80% of the set backlash and not by 160% of it, at 40 places in the motion |
| Do joints hold, and can they be put together? | Yes. No bar or gear can be lifted off a closed joint, and with caps off every ready-made mechanism comes apart upward, piece by piece |
| Do they slice? | Yes. The leg with pins and with snap-fits, a helical planetary set and a four-bar printed in place were sliced by Bambu Studio for the A1. The leg takes 2 h 48 min. Printed in place needs support |
| Is it live? | Real parts appear 25 to 165 ms after a change |
| What is built? | ME-8 to ME-12, GR-1, GR-3, GR-8, GR-9, LK-5, LK-6. GR-7 followed later, see section 17 |
| Do tests pass? | 97 automated tests |

How it works:

- At every joint the lowest part carries the pin and the others turn on it. The top one has a recess for the cap, hook or screw head, so nothing sticks out of the planes.
- Settings apply to all parts. A part that differs is marked, and each setting can be reset. Tooth type, size, slant and pressure angle are shared by all gears that mesh.
- "Lay out flat for printing" puts the pieces next to each other on the bed. Pieces that would hang in the air are turned upside down if that helps.

Known limits:

- Clearances are the usual values for a 0.4 mm nozzle, not measured on a print. Print one joint first and adjust.
- Bevel gears and worm gears turn around axes that are not parallel, so they do not fit in the flat 2D design. They are gear pairs in Build mode instead (section 17).
- Screws need more room than the standard sizes give: thinner pins or wider bars, and a thicker base. The app says how much.
- Herringbone teeth inside a ring cannot be put together afterwards. The app warns.
- A joint that slides along a bar makes that bar longer than the collision check knows. The app warns.
- Large layouts are not split over several beds.

## 17. Bevel gears and worm gears (GR-7)

Checked on 2026-12-24 on the M2 Max. Nothing has been printed yet.

They are under "Gear pairs" in Build mode. A pair is one step that makes two bodies in the right place to each other. Its settings can be changed at any time, and a slider turns the pair to see it run.

| Question | Result |
|---|---|
| Do the teeth fit? | On the computer, yes. 22 pairs were turned through more than three teeth in 48 steps. Turned by 70% of the backlash nothing touched, and at 160% the teeth met. A gear half a tooth off was caught |
| Which pairs were checked? | Bevel gears from 9 to 60 teeth with shafts at 45° to 120°, and worms with 1 to 4 threads, left and right-handed, with wheels of 15 to 60 teeth |
| Do they slice? | Yes, with Bambu Studio for the A1. The standard bevel pair takes 1 h 41 min without support, the worm pair 2 h 9 min with support |
| Is it live? | New shapes take about 0.15 to 0.9 s, worms being the slowest. Turning reuses the shapes |
| Do tests pass? | 104 automated tests |

How it works:

- Both bevel gears are cut by the same flat gear rolling around them, so their teeth fit at every ratio and angle.
- The worm cuts its own wheel, slice by slice, so the wheel wraps around the thread.
- The panel shows the distances needed to build a housing around the pair.

Known limits:

- They do not take part in Mechanism mode: no motors, no collision check with other parts.
- Bevel teeth are straight, not spiral.
- There is no housing. Shafts and their holders are up to the design.
- The thread of a worm overhangs, so the worm needs support.

## 18. Stage 5 results (Track)

Checked on 2026-12-24 on the M2 Max. Nothing has been printed yet, so "prints and fits" is only shown on the computer.

| Question | Result |
|---|---|
| What is built? | All Must and Should items of section 3.9. TR-14 (terrain) stays for later |
| Do the parts fit? | On the computer, yes. All seven systems were built with every built-in connector, at 0.6, 1 and 1.7 times their size: all parts closed, none overlapping. Pulled apart, the pegs, tabs and clips catch |
| Does the car run? | A car was moved along straights, curves, junctions, stations, crossings and slopes of every system without rubbing, given 0.25 mm of play. A platform right after a model train junction does block the branch, and the app says so |
| Does a circuit close? | Yes. A toy train layout with a junction was closed in the app by filling the gap with ordinary pieces. A bent piece fills any other gap |
| Do they slice? | Yes, with Bambu Studio for the A1, in one color. Five sample train parts (straight, curve, junction, switch, car) take about 14 h without support. The small closed coaster (17 parts, 4 plates) takes about 25 h with support |
| Do tests pass? | 129 automated tests |

How it works:

- A track is one step in the timeline. Pieces keep to their neighbours, so changing one moves the rest.
- Ends stand level along the track, so any two fit. Slopes start and end softly.
- Leaning is worked out for each joint. Short curves lean less than the number you set, because a stiff car cannot follow a quick twist.
- Equal pieces are made once and counted together in the parts list.
- Your own systems and pieces are files in the app's folder, next to the part library.

Known limits:

- Coaster track is raised and thin, so it needs support from the slicer.
- "Lay out flat" puts all parts in one row. Bambu Studio has to spread them over plates (Arrange).
- One track can have up to 250 parts.
- The wheels of the car do not turn.
- Double coaster track has one spine per lane, held together by the sleepers.
- Connector clearance is 0.25 mm by default. Print two short pieces first to find what suits your printer.

## 19. Track editing, columns, menus, view cube and plugins

Checked on 2026-12-24 on the M2 Max. Nothing has been printed yet.

| Question | Result |
|---|---|
| What is built? | HT-8 to HT-12 and TR-26 to TR-30 |
| Do the new pieces slice? | Yes, with Bambu Studio for the A1, in one color and without warnings: a turntable (7 h), a fan with two switches (10.5 h), a three-way junction (7.7 h), and a two-lane straight and curve (17.5 h) |
| Do tests pass? | 158 automated tests |

How it works:

- A junction is a list of ways between ends. The ready-made ones are starting points: "Change it by hand" turns any of them into ends you can drag, add and remove.
- A column for the selection slides over the view, so the picture does not jump. In Mechanism and Sign it has a place of its own.
- A plugin is one entry in `ui/src/plugins.tsx`: its tools, columns, menu and keys. Plugins are part of the app. There are no plugins to download.
- Opening a step made by a switched-off plugin switches that plugin on again.
- The timeline has no menu while Sketch, Sculpt or a plugin is open, just as its buttons are off then.

Not built:

- Automatic points, stop rails with a lever, bendable rails and tunnel rails.
- Bridge piers as separate pieces. Raised track gets supports instead.

## 20. Stages 6 and 7 results: version 1.0

Checked on 2026-12-24 and 25 on the M2 Max. Nothing has been printed yet.

| Question | Result |
|---|---|
| What is built? | Every Must and Should item. The seven Later items are not (SC-14, CL-7, ME-13, LK-9, LK-10, SG-17, TR-14) |
| Can you sculpt and paint a part, then print it? | A sculpted box in three colors exports as one closed body with exactly those colors, and slices for the A1 in one color. Bambu Studio's command line ignores painted colors, so a slice in several colors is **not yet checked** |
| Is sculpting fast enough? | One touch of an 8 mm brush takes 0.7 ms with 1 million triangles and 0.9 ms with 2 million (core only, without drawing). An even remesh to 1 million takes about 0.1 s |
| How long does "Fewer triangles" take? | 0.64 s from 200,000 to 40,000 |
| Do tests pass? | 192 automated tests |

How it works:

- Protected areas are saved with the design.
- "Restore" brushes a sculpt back toward the shape it started from.
- Changing a filament's color changes it everywhere in the design, because bodies store the filament's number.
- Threads and imported shapes are meshes, so they cannot be filleted or exported as STEP.
- Inches change how sizes are shown and typed. Formulas and sketch sizes stay in millimeters unless you write `in`.
- Shortcuts, units, the printer and the export choices belong to the app, not to the design.

Known limits:

- Undo after leaving Sculpt takes back the whole session. Inside Sculpt it goes stroke by stroke.
- "Add detail under the brush" adds the triangles when the stroke ends.
- Stop works between steps. One long calculation cannot be cut short.
- Colors in imported files become the nearest filament.
- Not tried by hand: pen pressure, and the import dialogs in the app window.
