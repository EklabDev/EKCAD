import { kept } from "./settings";

export const known = (v: unknown) => Array.isArray(v) && v.every((k) => typeof k === "string");
/** The keys of all plugins that are switched off, with and without a mode. */
export const off = kept<string[]>("ekcad.plugins.off", [], known);

/** Plugins without a mode of their own. They add steps to Build and Sketch. */
export const ADDONS = [
  { key: "voronoi", name: "Voronoi", about: "Patterns of irregular cells on a face or in a sketch, to raise or to cut out", steps: ["voronoi"] },
];

/** Those that are switched on. */
export const useAddons = () => {
  const list = off.use();
  return ADDONS.filter((a) => !list.includes(a.key));
};
