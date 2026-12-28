/** Keep Android's native inset backdrop and status/navigation icon contrast in
 * step with the *resolved* Material surface, including the optional wallpaper
 * palette and manual light/dark preference. The native layout handles insets;
 * this function never adds CSS padding or guesses any system-bar dimension.
 */
import { android } from "./api";

type SystemBarsWindow = Window & {
  FluxZipSystemBars?: { postMessage: (surface: string) => void };
};

export function installAndroidSystemUi() {
  if (!android) return;
  const root = document.getElementById("root");
  if (!root) return;
  let frame = 0;
  let lastSurface = "";
  let shell: Element | null = null;
  const shellObserver = new MutationObserver(schedule);
  function update() {
    frame = 0;
    const next = root!.querySelector(".app-shell.android");
    if (next !== shell) {
      shellObserver.disconnect();
      shell = next;
      if (shell) shellObserver.observe(shell, { attributes: true, attributeFilter: ["style", "class"] });
    }
    if (!shell) return;
    const color = getComputedStyle(shell).getPropertyValue("--md-surface").trim();
    if (!/^#[a-f\d]{6}$/i.test(color) || color === lastSurface) return;
    const bridge = (window as SystemBarsWindow).FluxZipSystemBars;
    if (bridge) {
      try {
        bridge.postMessage(color);
        lastSurface = color;
      } catch { /* Older WebViews fall back to the native OS theme. */ }
    }
  }
  function schedule() {
    if (!frame) frame = requestAnimationFrame(update);
  }
  const rootObserver = new MutationObserver(schedule);
  rootObserver.observe(root, { childList: true });
  const themeObserver = new MutationObserver(schedule);
  themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", schedule);
  window.addEventListener("focus", schedule);
  schedule();
}
