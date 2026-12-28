# EKCAD 1.1 and 1.2 plan

Reviewed on 2026-12-25, with your decisions in it. Stages 8 to 13 are built, which is all of version 1.1. Stages 14 to 16 are version 1.2, released as 1.2.0 on 2026-12-27. It adds to [REQUIREMENTS.md](REQUIREMENTS.md) and keeps its rules: one design file, everything is a timeline step, new modes are plugins that can be switched off.

## 1. What is in it

| Stage | Contents | Done when |
|---|---|---|
| 8. Foundation | Shorter mode bar, one shared settings panel for parametric objects, license inside the app | Five modes at most show in the bar, and a test object with settings works from the panel, a file and undo |
| 9. Keycaps | Keyboard plugin, part 1 | A full 105-key ISO set and the set for the 30-key steno board export and slice, and one printed cap fits a switch |
| 10. Keyboard case | Keyboard plugin, part 2: board import, plate, case, tilt | The KisledG6 board gets a tilted case, and the printed case takes the real board |
| 11. Lithophane | Flat and curved, white and color | A flat color picture and a curved white one print and look right against a light |
| 12. SCAD | Run a folder of SCAD files with a settings panel | KeyV2 opens from its folder, and changing a setting or the text beside the view changes the result |
| 13. AI (MCP) | Let AI apps see and change the open design | An AI app makes a keycap set and a case from a written request, and each change can be undone |
| **1.1.0 was released here on 2026-12-26** | | |
| 14. Heads (version 1.2) | Kigurumi and furry heads | An anime full-face head in your size prints in parts, closes with its hinge, and can be worn |
| 15. Maps (version 1.2) | A model of a real place from OpenStreetMap | A place is found by name, an area is drawn, and the chosen layers become a model in colors |
| 16. Blocks (version 1.2) | Building with blocks | A model of whole, part, slanted and round blocks is built with the pointer alone and exports as one body |

**Stage 8 was finished on 2026-12-25.** The test object is a storage box, under "Made to size" in Build. The pinned plugins are Keyboard and Mechanism.

Stages 9 to 13 can be reordered. Each one ends with something you can use.

Reasons for this order:

- The shared settings panel comes first, because four of the five ideas are "an object with many settings". Built once, it also gives the AI a list of what it can set.
- Heads come last. They are the largest and least certain part, and they use Sculpt, splitting and the AI connection.

## 2. Mode bar

| ID | Requirement | Priority |
|---|---|---|
| MB-1 | At most five modes in the bar, on one line, then "More" with the rest | Must |
| MB-2 | Build, Sketch and Sculpt always stay. The other two places are plugins you pin | Must |
| MB-3 | A mode opened from More takes the last place while it is open, so you always see where you are | Must |
| MB-4 | Pin and reorder in the Plugins window. Command search finds every mode | Must |

Below 1000 px of window width, Fit and Reset view leave the bar to keep it on one line. The view has its own buttons for them.

Pinned places do not move on their own. A bar that reorders itself by recent use makes you look for the button each time.

## 3. Shared settings for parametric objects

| ID | Requirement | Priority |
|---|---|---|
| PO-1 | An object describes its settings: name, group, kind (number, choice, switch, text, color, picture), limits and unit. One panel shows them all | Must |
| PO-2 | Presets: ready-made, and your own saved ones | Must |
| PO-3 | Number fields take formulas and named sizes, as elsewhere | Must |
| PO-4 | The result is a normal body: color, cut, sculpt and export work on it | Must |

A saved preset keeps numbers, not formulas, because another design may not have the same named sizes. A picture is kept in the design.

## 4. Keyboard plugin

### Keycaps

KeyV2 is GPL-3 and takes 14 seconds for one cap with your installed OpenSCAD (measured). So the plan is to build keycaps ourselves, as real solids, with the same settings under the same names. No KeyV2 code is copied. KeyV2 itself still works through the SCAD plugin.

| ID | Requirement | Priority |
|---|---|---|
| KC-1 | Profiles: Cherry MX (Cherry profile) and SA first, then OEM, DSA, DCS, XDA, ASA, MT3. The shapes are matched to measurements, not guaranteed identical | Must |
| KC-2 | Settings as in KeyV2: key size, top size, height, tilt, skew, wall, top thickness, corner radius, dish type and depth | Must |
| KC-3 | Stems: Cherry MX, box, Choc, Alps, with adjustable fit. Stabilizer stems for 2u and wider | Must |
| KC-4 | Legends: any Mac font or an SVG, on top or front, engraved, raised, or as a second color flush with the surface | Must |
| KC-5 | Homing bar or dots, spacebar with outward dish | Must |
| KC-12 | **Size in U:** pick 1, 1.25, 1.5, 1.75, 2, 2.25, 2.75, 3, 6, 6.25, 6.5 or 7, or type any other. 1U is the normal key. Tall 2U keys for the number pad | Must |
| KC-13 | **Row:** pick the row and the cap gets that row's height and tilt for its profile. In a set, the row comes from the key's place and can be changed. Flat profiles such as DSA and XDA are the same in every row | Must |
| KC-11 | ISO Enter in its true shape, and stepped caps lock | Must |
| KC-14 | **Full ISO keyboard:** a ready 105-key set with every size, row, stabilizer, homing bar and legend in place: function row, ISO Enter, short left Shift with the extra key beside it, arrows, navigation keys and number pad. Smaller sets from it: TKL, 75%, 65% and 60%. ANSI too | Must |
| KC-15 | Legends for other languages: UK first, then German, French, Spanish and Nordic | Should |
| KC-6 | Any other set from a layout: from your board file, from a KLE file, or built by clicking | Must |
| KC-7 | Clicker preset: one to four keys with a small case | Must |
| KC-8 | Fit test: a strip of stems with rising clearance, to find what suits your printer | Must |
| KC-10 | Artisan caps: sculpt or put a model on top while the stem stays exact | Should |

**Built in stage 9 on 2026-12-25.** What to know about it:

- **Shapes.** SA uses its published rows and size. The heights of Cherry, OEM, DSA and XDA and the size of DCS are published too. The tilts of Cherry, OEM and MT3, and most of ASA, are estimates.
- **Stems.** The Cherry MX cross and the 2U stabilizer distance are published sizes. The sizes for Choc, Alps and the clicker's switch opening are not confirmed. Print a fit strip before a set, the same way up as the caps.
- **Not printed yet.** The full ISO set and the set for the 30-key steno board were sliced with Bambu Studio (X1C, 0.2 mm, tree supports). No cap was tried on a switch.
- **Supports.** Caps are hollow, so they need supports inside when they stand upright. A full set does not fit on one plate: use Arrange in Bambu Studio.
- **Artisan caps.** Turn on "Stem as its own body" under Making. Then sculpt the cap, or group a model with it, and the stem stays exact.
- **Solids.** Caps are fine meshes unless "Exact solids" is on. An exact cap takes seconds to over a minute, and is made again each time the design is opened. A set has at most 128 keys.

### Board and case

| ID | Requirement | Priority |
|---|---|---|
| KB-1 | Import a KiCad board: outline, thickness, holes, and the position and rotation of every switch, controller and connector | Must |
| KB-2 | Import Gerber and drill files: outline and holes. Switches are found from their hole pattern and you confirm them | Must |
| KB-3 | Draw or edit the outline: around the board with an even margin, or your own sketch | Must |
| KB-4 | Plate with switch cutouts (14 mm, adjustable) and stabilizer cutouts | Must |
| KB-5 | Case: wall, floor, corner radius, edge style, height, space under the board | Must |
| KB-6 | **Tilt:** typing angle by a wedge-shaped case or by feet, with front height shown | Must |
| KB-7 | Mounting: standoffs at the board's screw holes, or a tray with a lip. Screw, heat-set insert or snap | Must |
| KB-8 | Openings for USB and reset, placed from the board and movable | Must |
| KB-9 | Split a case larger than the bed, with pegs and a hidden seam | Must |
| KB-10 | Warn where parts, screws or caps touch, using the caps from this design | Must |
| KB-11 | Gasket and top mounting | Should |
| KB-12 | Split keyboards: left and right halves, mirrored, with tenting | Should |

Checked with your boards (read only): the 30-key steno board and KisledG6 both contain a complete outline, and all 28 and 18 switches with their positions. The KiCad file is the better source, because **a Gerber file does not say what a switch is**. Your present steno case is 262 mm wide, wider than a 256 mm bed.

**Built in stage 10 on 2026-12-25.** What to know about it:

- **Start.** Keyboard, then "Case for a board". The case stands on its own wedge at 6°. The flat view shows the board, and openings, posts and switches are clicked and dragged there.
- **Your boards.** KisledG6, the 30-key steno board and the Scotto board each get a case without a warning, held by screws in the board, by a lip, by a top frame and by gaskets. The Gerber files of KisledG6 and the steno board give the same case size as their KiCad files.
- **Gerber files** do not say what a part is. A controller is found by its two rows of pins, so the plate is open above it, but you put in the USB opening. Diodes near a post are not known either: KisledG6 gets M3 screws from its Gerber files and M2.5 from KiCad, where a diode is seen to be in the way of M3.
- **Two halves in one file** each get their own case. Splitting works from left to right only: a case that is too deep for the printer stays whole, and the app says so.
- **The steno case is 269 mm wide.** It fits on a 256 mm bed if it is turned by about 34°, and the app says so. Splitting it is a choice.
- **Stabilizers.** The two 2U keys of KisledG6 have no stabilizer holes in the board. The plate gets cutouts for clip-in ones instead. If you use none, choose "None" under Plate.
- **Not printed yet.** Four of the cases were sliced with Bambu Studio without supports and without a warning. No real board was put into one. Print the plate first and try a switch and the screw holes.
- **Sizes that are not confirmed:** the Choc plate cutout (14.0 mm, makers disagree between 13.8 and 14.0), the room for clips in a plate thicker than the switch allows, the bumps of the snap-in tray, the gasket tabs and strips, and the room for the grip of a micro-USB cable.
- **Fixed from stage 9.** Keycaps of the "own" profile had the wrong width if the distance between keys was not 19.05 mm.

## 5. Lithophane plugin

| ID | Requirement | Priority |
|---|---|---|
| LI-1 | From a PNG or JPG: crop, brightness, contrast, invert, smooth, with a preview lit from behind | Must |
| LI-2 | Shapes: flat, curved (part of a cylinder), double curved (part of a sphere), wavy | Must |
| LI-3 | Thinnest and thickest point, size, frame, and a base plate or foot to stand on | Must |
| LI-4 | White only: brightness becomes thickness, corrected for the filament | Must |
| LI-5 | Color: thin cyan, magenta and yellow layers under a white relief. Dark comes from the white thickness, with black as an option | Must |
| LI-6 | Every color is a separate body with its filament, so Bambu Studio needs no color matching | Must |
| LI-10 | The layers of color can be seen in the 3D view: all drawn apart, or one alone, without the white around them | Must |
| LI-7 | Calibration card to measure your filaments, and one saved value per filament | Must |

Color works best **flat**. Lying on the bed, each color is a few layers and needs few filament changes. A curved one is printed standing, so the printer changes filament on nearly every layer. That is possible, but slow and wasteful. EKCAD says so once when you choose it.

**Built in stage 11 on 2026-12-25.** What to know about it:

- Slicing: 100 % infill always, and 0.1 mm layers for color. The step in the timeline says what its shape needs.
- Lying, a color is up to five layers thick, and more layers make it stronger. Standing, that would need walls thinner than a nozzle can print. There, each color is a sheet of one printed line, and a spot is stronger the more of its layers have the color. Slice those with the Arachne wall generator: the classic one makes some of the sheets too thick or leaves them out.
- The lit picture is calculated from the thickness of every filament, so it shows what to expect. Smooth skies can show slight steps.
- How much light a filament lets through is a usual value for PLA until you measure it. The light card does that: print it, hold it against the screen and choose the step that disappears. The value is kept for the filament, also for the next designs.
- Color needs cyan, magenta and yellow. If the design has none, they take places under Your filaments that no body uses.
- Checked by slicing in Bambu Studio and by calculating the light through the finished bodies. Not checked yet: a real print against a light.

## 6. SCAD plugin

| ID | Requirement | Priority |
|---|---|---|
| OS-1 | Choose a folder and a main file. Other files it uses are found | Must |
| OS-2 | Settings panel made from the file's Customizer comments: groups, sliders, choices, text | Must |
| OS-3 | Runs in the background, can be stopped, and keeps the last good result. Errors show the file and line | Must |
| OS-4 | Runs again when a file changes, in EKCAD or in your own editor | Must |
| OS-5 | The files are kept with the design, so it opens on another Mac | Must |
| OS-7 | The code in a pane on the right, beside the 3D view: colored text, line numbers, errors marked on their line, a list of the files. Saving runs it | Must |
| OS-8 | Needs a current OpenSCAD. A 2021 version is not used, and EKCAD says where to get a new one | Must |

It uses the OpenSCAD app on your Mac instead of a copy inside EKCAD. That keeps every library working and keeps OpenSCAD's GPL license out of our code. The result is a mesh: it can be sculpted, cut and painted, but has no edges to fillet.

Your OpenSCAD is from 2021 and made for Intel Macs. It is retired: EKCAD will only use the newer versions with the fast engine. Those are published as test versions, for example `OpenSCAD-2026.12.25.dmg` on files.openscad.org. Installing it replaces the old app, and is the first step of stage 12.

The settings panel and the code show the same file. Moving a slider does not rewrite your code. "Write into the file" does that when you want it.

Only the shape is taken over. Colors are added in EKCAD.

A SCAD file can only read files, not run programs, but it can read any file you can. EKCAD asks before running a folder it has not seen.

**Built in stage 12 on 2026-12-25.** What to know about it:

- Checked with KeyV2: its `customizer.scad` opens with 53 settings and is made in under a second. `keys.scad` finds its 76 files. A changed setting and a changed line of code both change the shape.
- The new OpenSCAD comes without the MCAD library. Files that use it need MCAD in `~/Documents/OpenSCAD/libraries`.
- The question before running is asked again for another folder, and for a design whose files you have not run before. In wide folders such as Downloads or the Desktop, a yes is only for the one file. Libraries that are in a design but not on this Mac are asked about too.
- If the folder on this Mac holds other files than the design, the files in the design count until you click "Use the folder on this Mac".
- Files with letters that are not UTF-8 run, but are only shown. Change them in your own editor.
- EKCAD only runs an OpenSCAD that is signed by its makers, from 2025 or later.

## 7. AI connection (MCP)

EKCAD becomes a server that AI apps can connect to. EKCAD itself contains no AI and needs no key.

| ID | Requirement | Priority |
|---|---|---|
| AI-1 | Works on the design that is open, and you see each change happen | Must |
| AI-2 | Off until you switch it on. Reachable only from this Mac, with a secret key | Must |
| AI-3 | About 20 clear tools instead of every internal command: look at the design, take a picture, add and change objects, sketch, combine, measure, check the print, export | Must |
| AI-4 | Every change is a normal step with undo. "Undo what the AI did" takes back one whole request | Must |
| AI-5 | Ask before saving over a file, exporting or deleting | Must |
| AI-6 | Pictures of the view from any side, so the AI can check its own work | Must |
| AI-7 | Every parametric object is available without extra work, through PO-1 | Must |

It fits well: the app already runs on a list of commands, and the official Rust kit for MCP is actively updated. What an AI app sees of your design goes to that app's company. The switch says so.

**Built in stage 13 on 2026-12-26.** What to know about it:

- Checked with Claude Code. From a written request it made a 65% ISO keycap set with UK labels and a case around it with a USB-C cutout, and one click took all of it back. From another it drew a wall hook, checked it for printing and exported it after a yes.
- There are 27 tools. They cover shapes, objects, sketches, solids, keycaps and cases. There are none for Mechanism, Track, Sign, Sculpt and SCAD.
- One call of a tool is one undo step. If something in it does not work, the whole call is taken back, and the AI is told why.
- EKCAD asks before every save and export, and before deleting anything the AI did not make for the same request. Importing a file does not need a question.
- While you draw a sketch, sculpt or are in the middle of a step, the AI can look but not change anything.
- Sizes in sketches, solids and objects follow your named sizes later. The sizes of plain shapes, and places, get the value of that moment, and the AI is told so.
- A question waits in a small bar while you type or drag. The Stop button ends the call and switches the connection off.
- Each AI app has to be connected once. The AI window shows the text for Claude Code and Claude Desktop. The text names the place of the app, so do it again if you move EKCAD.
- Only one open EKCAD can have the connection at a time.

## 8. Head plugin (version 1.2)

| ID | Requirement | Priority |
|---|---|---|
| HD-1 | Three styles: anime, doll (like a ball-jointed doll, with a fuller nose, lids and lips) and furry | Must |
| HD-2 | Your measurements first: head circumference, width, depth, chin to crown, eye distance, glasses. The inside is made to fit them, with padding. The padding is not the same everywhere: the measurements set the least, and forehead and mouth get as much more as the shape has (decided 2026-12-26) | Must |
| HD-3 | Face settings: face width, cheeks, chin, forehead, how far mouth and chin stand out seen from the side, nose, eye shape, size, tilt, height and spacing, mouth shape and position, ears | Must |
| HD-4 | A shelf of ready parts to pick by picture: face shapes, eyes, mouths, ears | Must |
| HD-5 | Coverage: full first, then 3/4 and half face. A half face is worn with an elastic band through slots at the sides | Must |
| HD-6 | Opening: a hinge between front and back first, then a lift-off back. Closed by magnets, latches or screws on the seam | Must |
| HD-7 | Reference picture, front and side, lying over the model. Drag marks for eyes, mouth and chin, and the settings follow | Must |
| HD-8 | The eyes of the head are open. The eye pieces are models of their own, put in from inside after printing and held by small magnets. They are flat, so they print with the colors on the bed. Small holes to look through lie only in the dark part of the eye. How well one sees through them does not limit the shape (decided 2026-12-26) | Must |
| HD-16 | The ears belong to the front half, and the seam passes behind them | Must |
| HD-19 | **Tune each part.** Pick a part (face, brows, eyes, iris, lashes, nose, mouth, ears) in the panel or by clicking it on the head. The view goes to it, with its ready shapes, and a slider with a value to type for each setting | Must |
| HD-20 | The face around the eyes turns to the front instead of following the round of the head, so the eye pieces lie close behind the lids | Must |
| HD-18 | Shape and proportions come first. The only limit on them is that the head of the wearer fits | Must |
| HD-17 | The side view counts as much as the front: a hollow at the eyes, a nose that stands clear of the face, and a jaw line that rises from chin to ear. It is traced from pictures of real masks and kept to within 1 mm | Must |
| HD-9 | Openings for air, and a warning if they are too small or if the head cannot be taken off quickly | Must |
| HD-10 | Even wall, cut into parts for your bed, with pegs and numbers | Must |
| HD-11 | Furry: an upper muzzle and a shorter jaw with an open mouth between them. Muzzle length, width and angle, nose, teeth, ears, cheek shape, thicker muzzle wall. The base is a cat: whisker pads with holes for whiskers, a split lip, slit pupils, and ears as pieces of their own on pins | Must |
| HD-13 | **Sculpt only the outside.** The inside, the seam, the hinge, the closing and the eye rims are fixed, and no brush can move them. A brush also stops where the wall would become too thin. Sculpting stays when a setting changes | Must |
| HD-14 | Suggest settings from the picture, through a connected AI app. You see the suggestion over the picture before it is used | Must |
| HD-15 | Wig line and attachment points for hair | Must |

**State on 2026-12-26, in 1.2.0-rc-2.** All of the table is built. New since 1.2.0-rc-1: 3/4 and half face (HD-5), a lift-off back, latches and screws (HD-6), reference pictures with marks (HD-7), openings for air with a warning (HD-9), cutting for the bed with pegs and numbers (HD-10), sculpting only the outside (HD-13), suggestions from an AI app (HD-14), and the wig line (HD-15). The ears of anime and doll heads now follow the line of the face. When a sculpted half is cut into pieces later, the sculpting goes on over all of them. No head has been printed or worn yet.

**New in 1.2.0-rc-3 (2026-12-27).** HD-19 and HD-20, a color of their own for lashes, and the layers of a color lithophane in the 3D view. Heads from earlier versions get the new area around the eyes when they are opened. How far it turns is a setting (Eyes turned to the front), and at 0 the face follows the round of the head as before. The deepest corner of an eye now lies about 7 to 9 mm behind the skin, where it was up to 15 mm.

**New in 1.2.0-rc-4 (2026-12-27).** A body that holds several separate objects, such as an STL with copies, can be split into single ones, from the right-click menu, the panel or by an AI app. Files have version 13.

**Released as 1.2.0 (2026-12-27).** The same as 1.2.0-rc-4.

**About choosing settings from a picture.** I do not expect a reliable automatic result, because one drawing does not show depth and face finders are made for real faces. HD-7 is the dependable way: you place about ten marks and the face follows. HD-14 uses the AI connection from stage 13: the AI looks at the picture, proposes settings, and compares its result with the picture. So it needs an AI app that can see pictures, and its quality depends on that app. HD-7 works without one.

**The fixed inside.** A head is two surfaces: the inside, made from your measurements, and the outside, which you shape. Sculpt works on the outside only. The wall between them is checked after every stroke, so padding, hinge and fit stay as they were set.

**Base models.** Many head bases online forbid changes or business use, so none are used. The ones you sent are only looked at. The bases are made for EKCAD. My first ones will be plain. How good they look depends on your corrections, or on a base you own.

### Maps (stage 15)

| ID | Requirement | Priority |
|---|---|---|
| MA-1 | Find a place by name or address, and draw a rectangle on the map or put a square of 1 km there | Must |
| MA-2 | Layers that can be switched on and off: ground with hills, buildings with their heights and roofs, roads, paths, railways, water, green areas. Each is a body with its own color | Must |
| MA-3 | Whole area, round or hexagon, with size, height of the hills and thickness of the base as settings | Must |
| MA-4 | A file exported from openstreetmap.org works too, also without the internet | Must |
| MA-5 | Nothing is asked for before you have seen which servers it goes to and agreed. The servers can be changed. Answers are kept, so that the same area is not asked for twice | Must |
| MA-6 | "© OpenStreetMap contributors" is on the map, in the panel and on the underside of the model | Must |

An area can have sides of up to a few kilometres with buildings, and larger ones without them. Many buildings have no height on the map. Theirs is guessed, and the panel says for how many. The public servers are run by volunteers, limit how much one may ask, and are busy at times.

### Blocks (stage 16)

| ID | Requirement | Priority |
|---|---|---|
| BL-1 | 32 shapes: whole, 3/4, 1/2 and 1/4 blocks, beams and plates, slopes and corners, long slopes, and round edges, corners and hollows | Must |
| BL-2 | A block goes on the side that is clicked, and is turned to stand on it. It can also be turned and tipped over | Must |
| BL-3 | Lines by dragging, areas with Shift, and up to three mirrors | Must |
| BL-4 | Remove, paint, swap the shape, and pick up a block that is there | Must |
| BL-5 | It is one body for printing, and the panel says when pieces do not hold together | Must |

Nothing but building blocks: no wheels, weapons or other parts with a function. A model can have up to 10,000 blocks.

## 9. Risks

You accepted these on 2026-12-25.

| Risk | What to do |
|---|---|
| Faces look wrong | One plain anime base first. Continue only when you like it |
| Air, sight and heat in a head | Checks in HD-8 and HD-9 are guidance, not a guarantee. Try it with somebody present |
| Keycap stems too tight or loose | Fit strip first (KC-8) |
| Dished caps with legends are slow as solids | Test this first in stage 9. Otherwise use fine meshes for the preview |
| Litho colors differ from the picture | Calibration card. Color stays best effort |
| AI suggestions for a face are poor | The marks of HD-7 always work, and a suggestion can be thrown away |
| Nothing has been printed yet, not even from 1.0 | Print one keycap and one small case part during stages 9 and 10 |

## 10. Not in 1.1

Editing boards or switch wiring, making keycap molds, hair and wigs as models, an AI inside EKCAD, writing SCAD files from an EKCAD design, downloading plugins.

## 11. Decisions

| # | Topic | Decision |
|---|---|---|
| P1 | Releases | 1.1 after stage 13. Heads, maps and blocks are version 1.2 |
| P2 | First profiles | Cherry MX and SA |
| P3 | First case mounting | Standoffs and screws |
| P4 | Pinned at first | Keyboard and Mechanism |
| P5 | Color lithophane | Bambu PLA Basic cyan, magenta, yellow and white |
| P6 | First AI app | Claude |
| P7 | First head | Anime, full face, with hinge. Doll and furry were added on 2026-12-26 |
| P8 | License | Free for personal use. Business use needs written approval from Edward Wong or EKLAB. See [LICENSE.md](LICENSE.md) |
| P9 | Removed | Print position for caps, lamp cylinder and filament change count for lithophanes, SCAD colors, AI setup button, AI without a window, moving jaw |

## 12. License

| ID | Requirement | Priority |
|---|---|---|
| LC-1 | License and owner shown in the app, and kept in the DMG | Must |
| LC-2 | The licenses of the included parts are in the app and the DMG. The solid kernel (OpenCASCADE) is LGPL 2.1, which asks for its notice and for a way to build EKCAD with a changed kernel | Must |
| LC-3 | No GPL code inside EKCAD. That is why keycaps are built anew, and OpenSCAD stays a separate app | Must |

EKCAD was linked against a kernel in another folder, and that works. Compiling a changed OpenCASCADE from its source has not been tried.

## 13. Sources

- KeyV2 settings and license: <https://github.com/rsheldiii/KeyV2>
- OpenSCAD Customizer format: <https://files.openscad.org/documentation/manual/Customizer.html>. Test versions: <https://openscad.org/downloads>
- Gerber reader for Rust: <https://docs.rs/crate/gerber_parser/0.5.0>
- MCP kit for Rust: <https://github.com/modelcontextprotocol/rust-sdk>
- Color lithophanes (vendor guides, rules of thumb): <https://qidi3d.com/blogs/print-lab/multi-material-color-lithophane-printing-guide>, <https://www.elegoo.com/blogs/3d-printer-user-guide/print-your-first-full-color-translucent-lithophane-with-cmyk-filament>
- Kigurumi masks: <https://kig.wiki/start/mask-basics/>, <https://kig.wiki/diy-mask/open-source-resources/>. No reliable size chart was found, so heads start from your measurements
