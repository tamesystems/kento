#!/usr/bin/env node
/**
 * Reproducible head-to-head benchmark comparing:
 *   - Kento native CLI (`./target/release/kento build`)
 *   - Kento WASM (`@tamesystems/kento/node`, in-process)
 *   - Terrazzo CLI (`tz build` with `@terrazzo/plugin-css`)
 *   - Style Dictionary v4 (`style-dictionary build`, `usesDtcg: true`, `css/variables`)
 *
 * All tools compile identical DTCG 2025.10 inputs to a single CSS custom-properties file
 * for a fair apples-to-apples comparison.
 */

import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { performance } from "node:perf_hooks";
import { fileURLToPath } from "node:url";
import * as kentoWasm from "../packages/kento/src/node.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");
const tmpDir = path.join(__dirname, ".tmp");
const kentoBin = path.join(repoRoot, "target/release/kento");
const tzBin = path.join(__dirname, "node_modules/.bin/tz");
const sdBin = path.join(__dirname, "node_modules/.bin/style-dictionary");

if (!existsSync(kentoBin)) {
  console.error("Missing release binary. Run `cargo build --release --bin kento` first.");
  process.exit(1);
}

const WARMUP = 2;
const RUNS = 7;

function median(values) {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 0 ? (sorted[mid - 1] + sorted[mid]) / 2 : sorted[mid];
}

function benchCmd(cmd, args, cwd) {
  // Verify once before timing.
  const probe = spawnSync(cmd, args, { cwd, encoding: "utf8" });
  if (probe.status !== 0) {
    const err = (probe.stderr || probe.stdout || "").trim().split("\n").slice(0, 2).join(" ");
    return { ok: false, error: err || `exit ${probe.status}` };
  }
  for (let i = 0; i < WARMUP; i++) {
    execFileSync(cmd, args, { cwd, stdio: "ignore" });
  }
  const times = [];
  for (let i = 0; i < RUNS; i++) {
    const t0 = performance.now();
    execFileSync(cmd, args, { cwd, stdio: "ignore" });
    times.push(performance.now() - t0);
  }
  return { ok: true, medianMs: median(times), minMs: Math.min(...times) };
}

function benchFn(fn) {
  const probe = fn();
  if (!probe.ok) return { ok: false, error: "failed" };
  for (let i = 0; i < WARMUP; i++) fn();
  const times = [];
  for (let i = 0; i < RUNS; i++) {
    const t0 = performance.now();
    fn();
    times.push(performance.now() - t0);
  }
  return { ok: true, medianMs: median(times), minMs: Math.min(...times) };
}

function deepMerge(target, source) {
  if (!source || typeof source !== "object" || Array.isArray(source)) return source;
  const out = target && typeof target === "object" && !Array.isArray(target) ? { ...target } : {};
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
  const resolver = JSON.parse(readFileSync(path.join(brandDir, resolverName), "utf8"));
  let merged = {};
  for (const item of resolver.resolutionOrder ?? []) {
    const ref = item.$ref ?? "";
    let sources = [];
    if (ref.startsWith("#/sets/")) {
      sources = resolver.sets?.[ref.slice("#/sets/".length)]?.sources ?? [];
    } else if (ref.startsWith("#/modifiers/")) {
      const modName = ref.slice("#/modifiers/".length);
      const mod = resolver.modifiers?.[modName];
      const ctxName = contexts[modName] ?? mod?.default;
      sources = mod?.contexts?.[ctxName] ?? [];
    }
    for (const src of sources) {
      if (src.$ref) {
        merged = deepMerge(merged, JSON.parse(readFileSync(path.join(brandDir, src.$ref), "utf8")));
      }
    }
  }
  return merged;
}

function buildSynthetic2500() {
  const color = { $type: "color", primitive: {}, semantic: {} };
  for (let p = 0; p < 50; p++) {
    const pKey = `p${String(p).padStart(2, "0")}`;
    const sKey = `s${String(p).padStart(2, "0")}`;
    color.primitive[pKey] = {};
    color.semantic[sKey] = {};
    for (let step = 0; step < 20; step++) {
      const shade = `n${String(step).padStart(2, "0")}`;
      const r = Number((((p * 17 + step * 11) % 255) / 255).toFixed(4));
      const g = Number((((p * 31 + step * 7) % 255) / 255).toFixed(4));
      const b = Number((((p * 13 + step * 19) % 255) / 255).toFixed(4));
      const hex =
        "#" +
        [r, g, b]
          .map((c) => Math.round(c * 255).toString(16).padStart(2, "0"))
          .join("");
      color.primitive[pKey][shade] = {
        $value: { colorSpace: "srgb", components: [r, g, b], alpha: 1, hex },
      };
      color.semantic[sKey][shade] = {
        $value: `{color.primitive.${pKey}.${shade}}`,
      };
    }
  }
  const spacing = { $type: "dimension" };
  for (let i = 0; i < 500; i++) {
    spacing[`s${String(i).padStart(3, "0")}`] = {
      $value: { value: i * 2, unit: "px" },
    };
  }
  return { color, spacing };
}

rmSync(tmpDir, { recursive: true, force: true });
mkdirSync(tmpDir, { recursive: true });

// Prepare 4 benchmark suites.
const suites = [];

// 1. Shopify Polaris (67 tokens, strict DTCG 2025.10, single merged file + resolver)
{
  const dir = path.join(tmpDir, "shopify-polaris");
  mkdirSync(dir, { recursive: true });
  const merged = mergeBrand(
    path.join(repoRoot, "examples/real-world/shopify-polaris"),
    "shopify-polaris.resolver.json",
    {},
  );
  const tokensStr = JSON.stringify(merged, null, 2);
  writeFileSync(path.join(dir, "tokens.json"), tokensStr);
  suites.push({
    name: "Shopify Polaris",
    tokens: 67,
    dir,
    tokensStr,
    strict: true,
    resolverDir: path.join(repoRoot, "examples/real-world/shopify-polaris"),
    resolverFile: "shopify-polaris.resolver.json",
  });
}

// 2. Figma SDS (298 tokens, auto-fixed to strict DTCG 2025.10)
{
  const dir = path.join(tmpDir, "figma-sds");
  mkdirSync(dir, { recursive: true });
  const merged = mergeBrand(
    path.join(repoRoot, "examples/real-world/figma-sds"),
    "figma-sds.resolver.json",
    { theme: "light" },
  );
  const fixed = kentoWasm.fixDocument(JSON.stringify(merged));
  const tokensStr = fixed.changed ? fixed.formatted : JSON.stringify(merged, null, 2);
  writeFileSync(path.join(dir, "tokens.json"), tokensStr);
  suites.push({
    name: "Figma SDS (fixed)",
    tokens: 298,
    dir,
    tokensStr,
    strict: true,
  });
}

// 3. GitHub Primer (1,473 tokens across 52 files)
{
  const dir = path.join(tmpDir, "github-primer");
  mkdirSync(dir, { recursive: true });
  const merged = mergeBrand(
    path.join(repoRoot, "examples/real-world/github-primer"),
    "github-primer.resolver.json",
    { theme: "light", size: "default" },
  );
  const tokensStr = JSON.stringify(merged, null, 2);
  writeFileSync(path.join(dir, "tokens.json"), tokensStr);
  suites.push({
    name: "GitHub Primer",
    tokens: 1473,
    dir,
    tokensStr,
    strict: false,
  });
}

// 4. Synthetic 2,500-token strict DTCG 2025.10 stress suite
{
  const dir = path.join(tmpDir, "stress-2500");
  mkdirSync(dir, { recursive: true });
  const tokensStr = JSON.stringify(buildSynthetic2500(), null, 2);
  writeFileSync(path.join(dir, "tokens.json"), tokensStr);
  suites.push({
    name: "Stress Corpus (2,500)",
    tokens: 2500,
    dir,
    tokensStr,
    strict: true,
  });
}

const tzPkg = JSON.parse(
  readFileSync(path.join(__dirname, "node_modules/@terrazzo/cli/package.json"), "utf8"),
);
const sdPkg = JSON.parse(
  readFileSync(path.join(__dirname, "node_modules/style-dictionary/package.json"), "utf8"),
);

const results = [];

for (const suite of suites) {
  // Kento manifest (single CSS target)
  writeFileSync(
    path.join(suite.dir, "kento.toml"),
    `[project]\nname = "bench"\nsources = ["tokens.json"]\n\n[validation]\nstrict = ${suite.strict}\n\n[targets.css]\nplugin = "css"\noutput = "out-kento/tokens.css"\npreserve_references = true\n`,
  );

  // Terrazzo config (single CSS plugin)
  writeFileSync(
    path.join(suite.dir, "terrazzo.config.mjs"),
    `import css from "${path.join(__dirname, "node_modules/@terrazzo/plugin-css/dist/index.js")}";\nexport default {\n  tokens: ["./tokens.json"],\n  outDir: "./out-tz/",\n  plugins: [css({ filename: "tokens.css" })],\n};\n`,
  );

  // Style Dictionary v4 config (single CSS variables target, usesDtcg: true)
  writeFileSync(
    path.join(suite.dir, "sd.config.mjs"),
    `export default {\n  source: ["tokens.json"],\n  usesDtcg: true,\n  log: { verbosity: "silent" },\n  platforms: {\n    css: {\n      transformGroup: "css",\n      buildPath: "out-sd/",\n      files: [{ destination: "tokens.css", format: "css/variables" }],\n    },\n  },\n};\n`,
  );

  const kentoCli = benchCmd(kentoBin, ["build", "--manifest", "kento.toml"], suite.dir);
  const kentoWasmRes = benchFn(() =>
    kentoWasm.compileCss(suite.tokensStr, { preserveReferences: true }),
  );
  const tzCli = benchCmd(tzBin, ["build", "--config", "terrazzo.config.mjs"], suite.dir);
  const sdCli = benchCmd(sdBin, ["build", "--config", "sd.config.mjs"], suite.dir);

  results.push({
    name: suite.name,
    tokens: suite.tokens,
    kentoCli,
    kentoWasm: kentoWasmRes,
    tzCli,
    sdCli,
  });
}

// Also benchmark Kento native CLI directly on the raw 52-file GitHub Primer resolver!
const primerMultiDir = path.join(tmpDir, "primer-52-files");
cpSync(path.join(repoRoot, "examples/real-world/github-primer"), primerMultiDir, {
  recursive: true,
});
writeFileSync(
  path.join(primerMultiDir, "kento.toml"),
  `[project]\nname = "primer"\nresolver = "github-primer.resolver.json"\n\n[validation]\nstrict = false\n\n[targets.css]\nplugin = "css"\noutput = "out-kento/tokens.css"\ncontexts = true\npreserve_references = true\n`,
);
const primerMulti = benchCmd(kentoBin, ["build", "--manifest", "kento.toml"], primerMultiDir);

function fmt(r) {
  return r.ok ? `${r.medianMs.toFixed(1)}ms` : `n/a (${r.error.slice(0, 32)})`;
}

console.log(`Hardware: ${os.cpus()[0]?.model ?? "unknown"} (${os.cpus().length} cores, ${os.platform()}/${os.arch()})`);
console.log(`Node: ${process.version} | Terrazzo CLI: ${tzPkg.version} | Style Dictionary: ${sdPkg.version}`);
console.log(`Runs: ${RUNS} measured after ${WARMUP} warmup (median wall-clock, single CSS target)\n`);
console.log("| Corpus | Tokens | Kento CLI (Rust) | Kento WASM (Node) | Terrazzo CLI | Style Dictionary v4 | Speedup vs Terrazzo | Speedup vs SD |");
console.log("| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
for (const row of results) {
  const vsTz =
    row.kentoCli.ok && row.tzCli.ok
      ? `${(row.tzCli.medianMs / row.kentoCli.medianMs).toFixed(1)}×`
      : "—";
  const vsSd =
    row.kentoCli.ok && row.sdCli.ok
      ? `${(row.sdCli.medianMs / row.kentoCli.medianMs).toFixed(1)}×`
      : "—";
  console.log(
    `| ${row.name} | ${row.tokens.toLocaleString()} | **${fmt(row.kentoCli)}** | ${fmt(row.kentoWasm)} | ${fmt(row.tzCli)} | ${fmt(row.sdCli)} | ${vsTz} | ${vsSd} |`,
  );
}
console.log(
  `\nMulti-context 52-file GitHub Primer (all 6 theme/size contexts -> CSS): Kento CLI = **${fmt(primerMulti)}**`,
);

rmSync(tmpDir, { recursive: true, force: true });
