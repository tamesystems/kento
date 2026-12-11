#!/usr/bin/env node
/**
 * Builds a self-contained static bundle of the Kento Marketing Site, Documentation,
 * and Live Browser Playground in `apps/playground/dist/` suitable for GitHub Pages.
 *
 * Includes:
 * - `index.html`, `playground.html`, `docs.html` (pre-highlighted with `@pierre/highlights`)
 * - `kento/` (JS wrapper + compiled `kento_wasm_bg.wasm`)
 * - `highlights/` (minimal `@pierre/highlights` `emitter.wasm` + 5 language lexers + `pierre-dark`)
 * - `diff/` (zero-dependency `diff` ESM for live `kento fix` hunk diffs)
 * - `assets/` (SVG logos, favicon, OpenGraph card)
 * - `presets/*.json` merged from the 25 buildable real-world brands in `examples/real-world/`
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
const highlightsPkgDist = path.join(
  playgroundDir,
  "node_modules/@pierre/highlights/dist",
);
const diffPkgEsm = path.join(playgroundDir, "node_modules/diff/libesm");

if (!existsSync(path.join(wasmDist, "kento_wasm_bg.wasm"))) {
  console.error(
    "Missing WASM bundle. Run `npm --prefix packages/kento run build:wasm` first.",
  );
  process.exit(1);
}
if (!existsSync(path.join(highlightsPkgDist, "emitter.wasm.mjs"))) {
  console.error(
    "Missing @pierre/highlights. Run `npm --prefix apps/playground install` first.",
  );
  process.exit(1);
}

rmSync(distDir, { recursive: true, force: true });
mkdirSync(path.join(distDir, "kento/wasm"), { recursive: true });
mkdirSync(path.join(distDir, "highlights/langs"), { recursive: true });
mkdirSync(path.join(distDir, "highlights/themes"), { recursive: true });
mkdirSync(path.join(distDir, "diff"), { recursive: true });
mkdirSync(path.join(distDir, "presets"), { recursive: true });
mkdirSync(path.join(distDir, "assets"), { recursive: true });

// 1. Copy Kento WASM wrapper & binary
const wrapper = readFileSync(kentoSrc, "utf8").replaceAll(
  "../dist/wasm/",
  "./wasm/",
);
writeFileSync(path.join(distDir, "kento/index.mjs"), wrapper, "utf8");
cpSync(wasmDist, path.join(distDir, "kento/wasm"), { recursive: true });

// 2. Copy minimal @pierre/highlights browser bundle (emitter.wasm + 5 languages + pierre-dark)
const hlRuntimeFiles = [
  "ansi.js",
  "emitter.wasm.mjs",
  "highlighter.js",
  "languages.js",
  "theme.js",
  "token-types.js",
  "tokens.js",
];
for (const file of hlRuntimeFiles) {
  cpSync(
    path.join(highlightsPkgDist, file),
    path.join(distDir, "highlights", file),
  );
}
for (const lang of ["css", "json", "kotlin", "swift", "typescript"]) {
  cpSync(
    path.join(highlightsPkgDist, "langs", `${lang}.js`),
    path.join(distDir, "highlights/langs", `${lang}.js`),
  );
}
cpSync(
  path.join(highlightsPkgDist, "themes/pierre-dark.js"),
  path.join(distDir, "highlights/themes/pierre-dark.js"),
);

const highlightsWrapper = readFileSync(
  path.join(playgroundDir, "highlights.mjs"),
  "utf8",
).replaceAll("./node_modules/@pierre/highlights/dist/", "./highlights/");
writeFileSync(path.join(distDir, "highlights.mjs"), highlightsWrapper, "utf8");

// 3. Copy zero-dependency `diff` ESM and diff-view controller
cpSync(diffPkgEsm, path.join(distDir, "diff"), { recursive: true });
const diffViewWrapper = readFileSync(
  path.join(playgroundDir, "diff-view.mjs"),
  "utf8",
).replaceAll("./node_modules/diff/libesm/", "./diff/");
writeFileSync(path.join(distDir, "diff-view.mjs"), diffViewWrapper, "utf8");

// 4. Copy SVG brand assets & shared playground controller
cpSync(path.join(repoRoot, "assets"), path.join(distDir, "assets"), {
  recursive: true,
});
cpSync(
  path.join(playgroundDir, "playground-core.mjs"),
  path.join(distDir, "playground-core.mjs"),
);
cpSync(
  path.join(playgroundDir, "install.sh"),
  path.join(distDir, "install.sh"),
);

// 5. Build-time @pierre/highlights engine (with extra doc languages: toml, yaml, rust, shellscript)
const { codeToHtml, init, registerLanguages, wasmBytes } = await import(
  path.join(highlightsPkgDist, "highlighter.js")
);
const { default: emitterWasm } = await import(
  path.join(highlightsPkgDist, "emitter.wasm.mjs")
);
const { default: pierreDark } = await import(
  path.join(highlightsPkgDist, "themes/pierre-dark.js")
);
const langModules = await Promise.all(
  ["css", "json", "kotlin", "swift", "typescript", "toml", "yaml", "rust", "shellscript"].map(
    (name) => import(path.join(highlightsPkgDist, "langs", `${name}.js`)).then((m) => m.default),
  ),
);
await init(await WebAssembly.compile(wasmBytes(emitterWasm)));
registerLanguages(langModules);
const decoder = new TextDecoder();
const highlightBuild = (code, lang) =>
  decoder.decode(codeToHtml(code, { lang, theme: pierreDark }));

const initialInputJson = `{
  "color": {
    "$type": "color",
    "vermilion": {
      "$root": {
        "$value": {
          "colorSpace": "oklch",
          "components": [0.635, 0.205, 27.5],
          "hex": "#e8453c"
        }
      }
    },
    "button": {
      "primary": {
        "background": { "$value": "{color.vermilion.$root}" }
      }
    }
  }
}`;

const initialOutputCss = `/* Generated by Kento — do not edit manually */
:root {
  --color-vermilion: oklch(0.635 0.205 27.5);
  --color-button-primary-background: var(--color-vermilion);
}`;

const preHighlightedInput = highlightBuild(initialInputJson, "json");
const preHighlightedOutput = highlightBuild(initialOutputCss, "css");

for (const page of ["index.html", "playground.html"]) {
  let html = readFileSync(path.join(playgroundDir, page), "utf8")
    .replaceAll("../../packages/kento/src/index.mjs", "./kento/index.mjs")
    .replaceAll("./dist/presets/", "./presets/");
  if (page === "index.html") {
    html = html
      .replace("<!--PRE_HIGHLIGHT_INPUT-->", preHighlightedInput)
      .replace("<!--PRE_HIGHLIGHT_OUTPUT-->", preHighlightedOutput)
      .replace(
        '<textarea id="editor" spellcheck="false"',
        '<textarea id="editor" class="has-highlight" spellcheck="false"',
      );
  }
  writeFileSync(path.join(distDir, page), html, "utf8");
}

// Pre-highlight every `<pre data-lang="...">...</pre>` block inside docs.html
const DOC_LANG_MAP = {
  sh: "shellscript",
  toml: "toml",
  yaml: "yaml",
  rust: "rust",
  ts: "typescript",
  json: "json",
  css: "css",
};
const unescapeHtml = (s) =>
  s
    .replaceAll("&lt;", "<")
    .replaceAll("&gt;", ">")
    .replaceAll("&amp;", "&");
const docsHtml = readFileSync(path.join(playgroundDir, "docs.html"), "utf8").replace(
  /<pre data-lang="([a-z]+)">([\s\S]*?)<\/pre>/g,
  (_match, lang, body) => {
    const mapped = DOC_LANG_MAP[lang] ?? "json";
    return highlightBuild(unescapeHtml(body), mapped);
  },
);
writeFileSync(path.join(distDir, "docs.html"), docsHtml, "utf8");

// 6. Merge 25 real-world brand presets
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
  ["vercel-geist", "vercel-geist.resolver.json", { theme: "light" }],
  ["porsche-v3", "porsche-v3.resolver.json", { theme: "light" }],
  ["redhat-ux", "redhat-ux.resolver.json", { theme: "light" }],
  ["visa-nova", "visa-nova.resolver.json", { theme: "light" }],
  ["palantir-blueprint", "palantir-blueprint.resolver.json", { theme: "light" }],
  ["cisco-momentum", "cisco-momentum.resolver.json", { theme: "light" }],
  ["ebay-evo", "ebay-evo.resolver.json", { theme: "light" }],
  ["clarity-design", "clarity-design.resolver.json", { theme: "light" }],
  ["hashicorp-helios", "hashicorp-helios.resolver.json", { theme: "light" }],
  ["workday-canvas", "workday-canvas.resolver.json", { theme: "light" }],
  ["adobe-spectrum-2", "adobe-spectrum-2.resolver.json", { theme: "light" }],
  ["dell-dds", "dell-dds.resolver.json", { theme: "light" }],
  ["jstor-pharos", "jstor-pharos.resolver.json", {}],
  ["instructure-ui", "instructure-ui.resolver.json", { theme: "light" }],
  ["uswds", "uswds.resolver.json", {}],
  ["salesforce-lightning", "salesforce-lightning.resolver.json", {}],
  ["govuk", "govuk.resolver.json", {}],
  ["oracle-redwood", "oracle-redwood.resolver.json", { theme: "light" }],
  ["sap-horizon", "sap-horizon.resolver.json", { theme: "light" }],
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

console.log(
  `Site bundle built at ${distDir} (index + playground + docs + ${REAL_WORLD_PRESETS.length} presets + @pierre/highlights + fix-diff).`,
);
