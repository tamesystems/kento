#!/usr/bin/env node
/**
 * Builds a self-contained static bundle of the Kento Browser Playground in `apps/playground/dist/`
 * suitable for GitHub Pages, Cloudflare Pages, or any static file host.
 *
 * Includes:
 * - `index.html` rewritten to import `./kento/index.mjs`
 * - `kento/` (JS wrapper + compiled `kento_wasm_bg.wasm`)
 * - `presets/*.json` merged from the 6 buildable real-world brands in `examples/real-world/`
 */

import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const playgroundDir = path.resolve(__dirname, "..");
const repoRoot = path.resolve(playgroundDir, "../..");
const distDir = path.join(playgroundDir, "dist");
const wasmDist = path.join(repoRoot, "packages/kento/dist/wasm");
const kentoSrc = path.join(repoRoot, "packages/kento/src/index.mjs");

if (!existsSync(path.join(wasmDist, "kento_wasm_bg.wasm"))) {
  console.error(
    "Missing WASM bundle. Run `npm --prefix packages/kento run build:wasm` first.",
  );
  process.exit(1);
}

rmSync(distDir, { recursive: true, force: true });
mkdirSync(path.join(distDir, "kento/wasm"), { recursive: true });
mkdirSync(path.join(distDir, "presets"), { recursive: true });
mkdirSync(path.join(distDir, "assets"), { recursive: true });

// Copy JS wrapper and adjust its internal import to `./wasm/kento_wasm.js`.
const wrapper = readFileSync(kentoSrc, "utf8").replaceAll(
  "../dist/wasm/",
  "./wasm/",
);
writeFileSync(path.join(distDir, "kento/index.mjs"), wrapper, "utf8");
cpSync(wasmDist, path.join(distDir, "kento/wasm"), { recursive: true });
cpSync(path.join(repoRoot, "assets"), path.join(distDir, "assets"), {
  recursive: true,
});

// Copy shared playground module and HTML entrypoints with self-contained relative paths.
cpSync(
  path.join(playgroundDir, "playground-core.mjs"),
  path.join(distDir, "playground-core.mjs"),
);
for (const page of ["index.html", "playground.html"]) {
  const html = readFileSync(path.join(playgroundDir, page), "utf8")
    .replaceAll("../../packages/kento/src/index.mjs", "./kento/index.mjs")
    .replaceAll("./dist/presets/", "./presets/");
  writeFileSync(path.join(distDir, page), html, "utf8");
}

function deepMerge(target, source) {
  if (!source || typeof source !== "object" || Array.isArray(source)) {
    return source;
  }
  const out =
    target && typeof target === "object" && !Array.isArray(target)
      ? { ...target }
      : {};
  for (const [k, v] of Object.entries(source)) {
    if (
      v &&
      typeof v === "object" &&
      !Array.isArray(v) &&
      !Object.prototype.hasOwnProperty.call(v, "$value") &&
      out[k] &&
      typeof out[k] === "object" &&
      !Array.isArray(out[k]) &&
      !Object.prototype.hasOwnProperty.call(out[k], "$value")
    ) {
      out[k] = deepMerge(out[k], v);
    } else {
      out[k] = v;
    }
  }
  return out;
}

function mergeBrand(brandDir, resolverName, contexts) {
  const resolver = JSON.parse(
    readFileSync(path.join(brandDir, resolverName), "utf8"),
  );
  let merged = {};
  for (const item of resolver.resolutionOrder ?? []) {
    const ref = item.$ref ?? "";
    let sources = [];
    if (ref.startsWith("#/sets/")) {
      const setName = ref.slice("#/sets/".length);
      sources = resolver.sets?.[setName]?.sources ?? [];
    } else if (ref.startsWith("#/modifiers/")) {
      const modName = ref.slice("#/modifiers/".length);
      const mod = resolver.modifiers?.[modName];
      const ctxName = contexts[modName] ?? mod?.default;
      sources = mod?.contexts?.[ctxName] ?? [];
    }
    for (const src of sources) {
      if (src.$ref) {
        const doc = JSON.parse(
          readFileSync(path.join(brandDir, src.$ref), "utf8"),
        );
        merged = deepMerge(merged, doc);
      }
    }
  }
  return merged;
}

const REAL_WORLD_PRESETS = [
  ["shopify-polaris", "shopify-polaris.resolver.json", {}],
  ["figma-sds", "figma-sds.resolver.json", { theme: "light" }],
  ["microsoft-fluent", "microsoft-fluent.resolver.json", { theme: "default" }],
  ["ibm-carbon", "ibm-carbon.resolver.json", { breakpoint: "md" }],
  ["adobe-spectrum", "adobe-spectrum.resolver.json", { theme: "light", size: "desktop" }],
  ["github-primer", "github-primer.resolver.json", { theme: "light", size: "default" }],
];

for (const [brand, resolverFile, contexts] of REAL_WORLD_PRESETS) {
  const dir = path.join(repoRoot, "examples/real-world", brand);
  const merged = mergeBrand(dir, resolverFile, contexts);
  writeFileSync(
    path.join(distDir, "presets", `${brand}.json`),
    `${JSON.stringify(merged, null, 2)}\n`,
    "utf8",
  );
}

console.log(`Playground bundle built at ${distDir} (${REAL_WORLD_PRESETS.length} real-world presets).`);
