#!/usr/bin/env node
/**
 * Builds the 100% offline Kento Figma Plugin into `apps/figma-plugin/dist/`:
 * - `dist/code.js`: stripped of ES `export` keywords for Figma's plugin sandbox
 * - `dist/ui.html`: single self-contained HTML file with `@tamesystems/kento` WASM
 *   base64-inlined and initialized via `initFromBytes(...)` (zero network access).
 */

import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const pluginDir = path.resolve(__dirname, "..");
const repoRoot = path.resolve(pluginDir, "../..");
const distDir = path.join(pluginDir, "dist");
const wasmDir = path.join(repoRoot, "packages/kento/dist/wasm");
const wasmPath = path.join(wasmDir, "kento_wasm_bg.wasm");
const wasmGluePath = path.join(wasmDir, "kento_wasm.js");
const kentoIndexPath = path.join(repoRoot, "packages/kento/src/index.mjs");

if (!existsSync(wasmPath) || !existsSync(wasmGluePath)) {
  console.error("Missing WASM bundle. Run `npm --prefix packages/kento run build:wasm` first.");
  process.exit(1);
}

rmSync(distDir, { recursive: true, force: true });
mkdirSync(distDir, { recursive: true });

// 1. Emit Figma sandbox script (`dist/code.js`, plain script without ESM `export` keywords).
const codeSrc = readFileSync(path.join(pluginDir, "src/code.js"), "utf8").replace(
  /^export /gm,
  "",
);
writeFileSync(path.join(distDir, "code.js"), codeSrc, "utf8");

// 2. Inline WASM glue + Kento wrapper + base64 WASM bytes into `dist/ui.html`.
const wasmB64 = readFileSync(wasmPath).toString("base64");
const wasmGlue = readFileSync(wasmGluePath, "utf8");
const kentoWrapper = readFileSync(kentoIndexPath, "utf8");

// Create blob-free inline module bootstrapper for Figma's sandboxed UI iframe.
const inlineModule = `<script type="module">
const wasmGlueSrc = ${JSON.stringify(wasmGlue)};
const glueUrl = URL.createObjectURL(new Blob([wasmGlueSrc], { type: "text/javascript" }));
const wrapperSrc = ${JSON.stringify(kentoWrapper)}.replace("../dist/wasm/kento_wasm.js", glueUrl);
const wrapperUrl = URL.createObjectURL(new Blob([wrapperSrc], { type: "text/javascript" }));
const kento = await import(wrapperUrl);
const binStr = atob(${JSON.stringify(wasmB64)});
const bytes = new Uint8Array(binStr.length);
for (let i = 0; i < binStr.length; i++) bytes[i] = binStr.charCodeAt(i);
kento.initFromBytes(bytes);
window.__KENTO__ = kento;
</script>`;

const uiSrc = readFileSync(path.join(pluginDir, "src/ui.html"), "utf8");
const uiOut = uiSrc.replace("<!--INLINED_KENTO_WASM-->", inlineModule);
writeFileSync(path.join(distDir, "ui.html"), uiOut, "utf8");

console.log(
  `Built offline Kento Figma plugin at ${distDir} (ui.html = ${(uiOut.length / 1024).toFixed(1)} KiB).`,
);
