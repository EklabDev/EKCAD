import { open } from "@tauri-apps/plugin-dialog";
import { draw, send, sign } from "./engine";

export const DRAWINGS = ["svg", "svgz", "dxf"];
export const PICTURES = ["png", "jpg", "jpeg"];

/** Asks for a drawing or picture and adds it to what is open. */
export async function importInto(what: "sketch" | "sign") {
  const extensions = what === "sign" ? [...DRAWINGS, ...PICTURES] : DRAWINGS;
  const path = await open({ filters: [{ name: "Drawings", extensions }] });
  if (path) what === "sign" ? sign({ do: "import", path }) : draw({ do: "import", path });
}

/** Puts a photo behind the open sketch. */
export async function choosePicture() {
  const path = await open({ filters: [{ name: "Pictures", extensions: PICTURES }] });
  if (path) draw({ do: "picture", path });
}

/** Asks for a PNG or JPG. */
export const askPicture = () => open({ filters: [{ name: "Pictures", extensions: PICTURES }] });

/** Asks for a drawing. */
export const askDrawing = () => open({ filters: [{ name: "Drawings", extensions: DRAWINGS }] });

/** Asks for a keyboard: a KiCad board, or a file from Keyboard Layout Editor. */
export const askLayout = () => open({ filters: [{ name: "Boards and layouts", extensions: ["kicad_pcb", "json", "txt"] }] });

/** Asks for a circuit board: a KiCad file, or what a factory gets. */
export const askBoard = () => open({ filters: [{ name: "Circuit boards", extensions: ["kicad_pcb", "zip", "gbr", "gm1", "gko", "gml", "gm", "ger", "drl", "xln", "txt"] }] });

/** Asks for a file with a map. */
export const askMap = () => open({ filters: [{ name: "OpenStreetMap", extensions: ["osm", "xml"] }] });

/** Asks for a file with a molecule. */
export const askMolecule = () => open({ filters: [{ name: "Molecules", extensions: ["cif", "mmcif", "pdb", "ent", "sdf", "mol"] }] });

export async function importShapes() {
  const path = await open({ filters: [{ name: "3D shapes", extensions: ["stl", "obj", "3mf", "step", "stp"] }] });
  if (path) send({ type: "bring", path });
}
