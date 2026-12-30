// What differs between a Mac and a Windows PC in the page.

export const PC = navigator.userAgent.includes("Windows");
export const HERE = PC ? "this PC" : "this Mac";

type Held = { metaKey: boolean; ctrlKey: boolean };
/** The key for shortcuts is held: Command, or Control on a PC. */
export const command = (e: Held) => (PC ? e.ctrlKey : e.metaKey);
/** The other one of the two is held. */
export const otherKey = (e: Held) => (PC ? e.metaKey : e.ctrlKey);
/** Control-click is the right button of a Mac with only one. */
export const asRight = (e: Held) => !PC && e.ctrlKey;

/** Signs for keys, written as on a Mac, the way this computer writes them. */
export function signs(keys: string) {
  if (!PC) return keys;
  const last = keys.replace(/[⌘⇧]/g, "").replace("⌫", "Del");
  return (keys.includes("⌘") ? "Ctrl+" : "") + (keys.includes("⇧") ? "Shift+" : "") + last;
}

/** WebView2 has shortcuts of its own, such as for loading the page again. None of them belong here. */
export function quietBrowser() {
  if (!PC) return;
  window.addEventListener("keydown", (e) => {
    const key = e.key.toLowerCase();
    if (["f3", "f5", "f7"].includes(key) || (e.ctrlKey && !e.altKey && ["f", "g", "h", "j", "o", "p", "r", "s", "u", "+", "-", "=", "0"].includes(key))) e.preventDefault();
  });
}
