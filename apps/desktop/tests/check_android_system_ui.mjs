/** Test the bridge's real TypeScript implementation with deterministic DOM,
 * native bridge, and RAF stand-ins. It does NOT validate Android system insets. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const file = readFileSync(new URL("../src/android-system-ui.ts", import.meta.url), "utf8");
const source = ts.transpileModule(file.replace('import { android } from "./api";', ""),
  { compilerOptions: { module: ts.ModuleKind.CommonJS } }).outputText;

function exercise(android) {
  let shell, surface = "#F9F9FC", handle = 0, events = {}, sent = [];
  const observers = [], queue = [];
  const root = { querySelector: () => shell };
  const doc = { documentElement: {}, getElementById: () => root };
  const context = {
    android, exports: {},
    document: doc,
    window: {
      FluxZipSystemBars: { postMessage: value => sent.push(value) },
      matchMedia: () => ({ addEventListener: (event, f) => events.media = f }),
      addEventListener: (name, f) => events[name] = f,
    },
    getComputedStyle: () => ({ getPropertyValue: () => surface }),
    requestAnimationFrame: f => { queue.push(f); return ++handle; },
    MutationObserver: class {
      constructor(f) { this.f = f; observers.push(this); }
      observe(node) { this.node = node; }
      disconnect() { this.node = null; }
    },
  };
  vm.runInNewContext(source, context);
  context.exports.installAndroidSystemUi();
  const flush = () => { while (queue.length) queue.shift()(); };
  const mutate = node => { observers.filter(o => o.node === node).forEach(o => o.f()); flush(); };
  flush();
  assert.deepEqual(sent, []);
  shell = {};
  mutate(root);
  if (!android) { assert.deepEqual(sent, []); return; }
  assert.deepEqual(sent, ["#F9F9FC"]);
  events.focus(); flush();
  assert.equal(sent.length, 1, "unchanged colors must not be sent twice");
  surface = "#121316"; mutate(doc.documentElement);
  assert.equal(sent.at(-1), "#121316");
  surface = "#E8EAFE"; mutate(shell);
  assert.equal(sent.at(-1), "#E8EAFE");
  surface = "invalid"; events.media(); flush();
  assert.equal(sent.length, 3);
}
exercise(true);
exercise(false);
console.log("PASS Android system-bar bridge: mount, dark theme, dynamic palette, invalid color, deduplication, desktop no-op.");
