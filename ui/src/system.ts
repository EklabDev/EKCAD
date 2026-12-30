// What differs between a Mac and a Windows PC in the page.

export const PC = navigator.userAgent.includes("Windows");
export const HERE = PC ? "this PC" : "this Mac";
export const ALT = PC ? "Alt" : "Option";
export const RETURN = PC ? "Enter" : "Return";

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

/** Takes back what WebView2 does by itself: shortcuts, such as for loading the page again, and
 *  that a clicked button or slider keeps the keyboard. On a Mac it does not, and shortcuts rely on that. */
export function quietBrowser() {
  if (!PC) return;
  window.addEventListener("keydown", (e) => {
    const key = e.key.toLowerCase();
    if (["f3", "f5", "f7"].includes(key) || (e.ctrlKey && !e.altKey && ["f", "g", "h", "j", "o", "p", "r", "s", "u", "+", "-", "=", "0"].includes(key))) e.preventDefault();
    // Alone, it would open the menu of the window.
    if (key === "alt") e.preventDefault();
  });
  window.addEventListener("keyup", (e) => e.key === "Alt" && e.preventDefault());
  window.addEventListener("click", (e) => {
    // Some buttons ask again until they lose the keyboard. Without a count it came from the keyboard, which then has to stay.
    const at = document.activeElement;
    if (e.detail > 0 && at instanceof HTMLElement && at.contains(e.target as Node) && !at.matches("[data-keep]") && at.matches("button, input[type=range], input[type=checkbox], input[type=radio]")) at.blur();
  });
}
