# EKCAD 1.3 plan

Written on 2026-12-28 from your list. It adds to [REQUIREMENTS.md](REQUIREMENTS.md) and [PLAN-1.1.md](PLAN-1.1.md) and keeps their rules: one design file, everything is a timeline step, new modes are plugins that can be switched off.

## 1. What is in it

| Stage | What | Done when |
|---|---|---|
| 17. Faces and projection | Flat faces on imported meshes, and edges of bodies projected into a sketch | You click a flat side of an STL, sketch on it, project an edge onto it, and extrude or cut from there |
| 18. Inspect and ruler | Select edges and faces to read sizes, and moves that wait for your numbers | Two faces give their distance or angle, and a drag shows how far it went from the start and can be corrected |
| 19. Voronoi | A Voronoi pattern on a flat face or a closed sketch area | A pattern on a face is extruded as bars, or cut out as cells |
| 20. Molecule | Molecules from the Protein Data Bank as models | A structure is found by its ID and becomes one closed body with a loop for a chain |
| 21. Stabilizers | Printable stabilizers for long keys, in a case or by themselves | A case shows housings, sliders and wires in place under its long keys, and lays the parts out for printing with a guide to bend the wires |

Stage 17 comes first because Inspect and Voronoi use its mesh faces too.

**State:** stages 17 to 21 are built and tested. The stabilizers were checked by calculation only, none has been printed yet. Section 8 has its limits. Searching and fetching molecules was only tested against a copy of the servers on the same computer, not yet against the real ones. Known limits:

- The outline of a whole body, seen from one direction, cannot be projected. Only its edges and faces can.
- A hole that is added to a face later is not projected by itself. Click the face again.
- If edges that met in a corner no longer meet, for example after that corner was rounded, the drawing keeps its last shape and the step shows a warning.
- The ruler measures one thing at a time: moving and turning around one axis together, or pulling one side. Turning around another axis or pulling another side starts a new measurement.
- Inspect cannot select the edges of a mesh face by themselves, only the face, its area and the length around it.
- A Voronoi pattern of more than 150 cells is extruded as a mesh, because an exact solid would take too long. Edges of a mesh cannot be rounded. A pattern has at most 2,000 cells.
- If the body under a pattern is deleted while the pattern is turned off or the timeline is moved back before it, solids made from the pattern stay, but the pattern asks for another face.
- A molecule is built as the file lists its atoms. If the complete molecule only arises from copies turned by symmetry, those copies are not added.
- Balls and sticks take up to 6,000 atoms, spheres 8,000. Larger molecules are shown as a ribbon or a surface.
- Struts hold loose parts together and are not part of the molecule. A note says how many there are.
- The surface style reports places that are too thin, but does not thicken them.

## 2. Faces on imported meshes

Extruding onto a mesh and cutting into it already work. What is missing is a plane to draw on.

| ID | Requirement | Priority |
|---|---|---|
| MF-1 | In Sketch and Work plane, a click on a mesh makes a face of the connected triangles that lie in one plane around that spot. It lights up before the click | Must |
| MF-2 | Small unevenness is allowed (0.01 mm at first) and can be changed | Must |
| MF-3 | On a surface that is not flat, the click still gives a small face, down to one triangle | Must |
| MF-4 | An extrusion from such a face joins the mesh without a gap, and a cut leaves no thin skin | Must |
| MF-5 | The face is found again after the design changes. If it is gone, the app says so and keeps the last place | Must |
| MF-6 | The outline of the face, with straight edges and full circles, can be used in the sketch | Must |
| MF-7 | Works on sculpted bodies and on parts the app makes as meshes | Should |

The body stays a mesh. Rounding edges and hollowing still need a solid body.

## 3. Projected edges

Today a sketch can copy an edge only if it is straight and lies in the sketch plane, and no button shows it.

| ID | Requirement | Priority |
|---|---|---|
| PE-1 | A Project tool in the sketch: click an edge of any earlier body, at any height or angle, and it is drawn straight onto the plane | Must |
| PE-2 | Click a face to project all its edges | Must |
| PE-3 | Lines, arcs and circles stay what they are. A tilted circle becomes an ellipse | Must |
| PE-4 | Projected edges are real lines, so they close areas for extruding. A switch makes them helper lines | Must |
| PE-5 | They follow the body when it changes, until they are unlinked | Must |
| PE-6 | The outline of a whole body | Could |

## 4. Ruler

| ID | Requirement | Priority |
|---|---|---|
| RU-1 | A switch turns the ruler on and off. Off at first, then remembered | Must |
| RU-2 | After a drag, a box beside the object shows how far it moved or turned from its original place | Must |
| RU-3 | The numbers can be typed over. Return sets them, Escape puts the object back | Must |
| RU-4 | Dragging again before that adds to the same measurement | Must |
| RU-5 | It is one step for Undo, however often the numbers were changed | Must |
| RU-6 | The original place stays visible as a shadow | Must |
| RU-7 | The same for pulling a side | Should |

A click somewhere else keeps the movement. The key is R. With the ruler on, distances from the original place snap to the grid, and Drop onto work plane is measured too. Lining up, spreading and typing a position apply at once, as before.

## 5. Inspect

This grows out of Measure, in the same place and with the same key (M).

| ID | Requirement | Priority |
|---|---|---|
| IN-1 | One edge: length, and radius if it is round | Must |
| IN-2 | One face: area, and radius if it is round | Must |
| IN-3 | Two of them: nearest distance, and the angle | Must |
| IN-4 | Shift and click selects more, with total length and total area | Must |
| IN-5 | Works on mesh faces | Must |
| IN-6 | What is selected stays lit, and values can be copied | Should |

## 6. Voronoi

| ID | Requirement | Priority |
|---|---|---|
| VO-1 | A pattern inside a flat face or a closed sketch area, with holes left out | Must |
| VO-2 | Cell size, width of the bars, border, rounding, evenness and variation, changed later as a step | Must |
| VO-3 | Extrude the bars, or cut out the cells | Must |
| VO-4 | Curved faces such as rings and bracelets | After 1.3 |

## 7. Molecule

| ID | Requirement | Priority |
|---|---|---|
| MO-1 | Get a structure by its ID from the Protein Data Bank. The app asks before it first contacts the server | Must |
| MO-2 | Open a structure file without internet | Must |
| MO-3 | Styles: balls and sticks, sticks, spheres, tube, ribbon. DNA shows both strands and its rungs | Must |
| MO-4 | Nothing is thinner than a limit you set, so it can be printed or cast | Must |
| MO-5 | One closed body, with struts where parts do not touch | Must |
| MO-6 | A loop for a chain | Must |
| MO-7 | Colors by element or chain | Must |
| MO-8 | Small molecules by name, from PubChem | Should |
| MO-9 | A smooth surface style | Should |

## 8. Stabilizers

Holders that keep long keys level: for each key two housings, two sliders and a steel wire. They belong to the Keyboard plugin. The wire is bought or bent on a printed guide, because plastic is far too soft for it.

| ID | Requirement | Priority |
|---|---|---|
| ST-1 | A switch in the case, "Make the stabilizers too", makes them for every long key with an MX switch. Off at first | Must |
| ST-2 | Three ways to hold them: clipped into the plate, or on the board with screws or with clips. In a case, the choice under Stabilizers decides between plate and screws | Must |
| ST-3 | Put together, they are in place under the caps, with their wires. Side by side, there are housings, sliders and a bending guide, but no wires | Must |
| ST-4 | An object of its own, "Stabilizers", makes them for a typed list of key lengths, without a case | Must |
| ST-5 | A fit test to print first, with three sliders of different room | Must |
| ST-6 | Room, cross, clips and wire can be adjusted, with presets for filament and resin printers | Must |
| ST-7 | The app says how many parts, screws and wires are needed, and how long each wire is cut | Must |
| ST-8 | The openings in the case fit these housings, also in thick plates | Must |
| ST-9 | Warn where a housing, wire or screw touches a part, a post, a switch or another stabilizer | Must |
| ST-10 | Nothing needs supports on a filament printer | Should |
| ST-11 | Choc and Alps switches, and keys shorter than 2U | After 1.3 |

Known limits:

- **Not yet tried in print.** Fit and movement were only calculated. Grip, strength, wear, noise and the force to snap the wire in are not known. Print the fit test before a whole set.
- The bending guide has not been tried either. Spring steel needs pliers, a hardened M2 screw and eye protection, and it is not known whether the plastic holds the screw.
- Thin walls and the cross are close to what a 0.4 mm nozzle can print, so "Check the print" may mark them.
- Clips for the board exist only in the object, not in the case. They bend across their layers and may break in PLA.
- Housings on the board need larger openings in the plate than bought ones. A case made here has them. For another plate, use the kind that clips into the plate.
- If the board has no holes for stabilizers, they can only be clipped into the plate. Without a plate there is nothing to hold them.
- The room and the cross can be corrected by printing only the sliders again. Another wire, snap or clip needs new housings.
- They are meshes, so they cannot be exported as STEP.

## 9. Files

Version 14, once for all of 1.3. Designs from 1.2 open in 1.3, but 1.2 cannot open designs saved in 1.3.

## 10. Decisions

These are my choices where your list left it open. Tell me if you want one changed.

| # | Topic | Choice |
|---|---|---|
| Q1 | A surface that is not flat | A click still makes a small face |
| Q2 | Projected edges | Real lines that follow the body |
| Q3 | Click elsewhere with the ruler box open | Keeps the movement |
| Q4 | Inspect and Measure | One tool, named Inspect |
| Q5 | Voronoi on curved faces | After 1.3 |
| Q6 | Name of the molecule plugin | Molecule |
| Q7 | Small molecules from PubChem | Included, as they suit jewelry |
