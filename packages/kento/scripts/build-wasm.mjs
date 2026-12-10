#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const pkgRoot = resolve(__dirname, "..");
const repoRoot = resolve(pkgRoot, "..", "..");
const outDir = resolve(pkgRoot, "dist", "wasm");

mkdirSync(outDir, { recursive: true });

console.log("Building kento-wasm (wasm32-unknown-unknown --profile wasm)...");
execFileSync(
  "cargo",
  [
    "build",
    "-p",
    "kento-wasm",
    "--target",
    "wasm32-unknown-unknown",
    "--profile",
    "wasm",
  ],
  { cwd: repoRoot, stdio: "inherit" },
);

const wasmPath = resolve(
  repoRoot,
  "target",
  "wasm32-unknown-unknown",
  "wasm",
  "kento_wasm.wasm",
);

console.log("Running wasm-bindgen (--target web)...");
execFileSync(
  "wasm-bindgen",
  ["--target", "web", "--out-dir", outDir, wasmPath],
  { cwd: repoRoot, stdio: "inherit" },
);

console.log(`WASM bundle ready at ${outDir}`);
