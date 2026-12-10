import { readFileSync } from "node:fs";
import { initFromBytes } from "./index.mjs";

const wasmUrl = new URL("../dist/wasm/kento_wasm_bg.wasm", import.meta.url);
initFromBytes(readFileSync(wasmUrl));

export * from "./index.mjs";
