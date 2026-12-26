#!/usr/bin/env node
/**
 * Builds the pure-Blood, zero-`unsafe`, zero-host-imports WebAssembly core (`kento_wasm_bg.wasm`)
 * and emits the zero-dependency ES module glue (`kento_wasm.js`) into `packages/kento/dist/wasm/`.
 *
 * Requires Blood (`blood` on PATH or `~/.blood/bin/blood`) and `wasm-ld` (auto-detected on macOS Homebrew).
 * Zero `wasm-bindgen-cli`, zero Rust toolchain required.
 */
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const pkgRoot = resolve(__dirname, "..");
const repoRoot = resolve(pkgRoot, "..", "..");
const bloodDir = repoRoot;
const outDir = resolve(pkgRoot, "dist", "wasm");
const wasmOut = resolve(outDir, "kento_wasm_bg.wasm");
const glueOut = resolve(outDir, "kento_wasm.js");

mkdirSync(outDir, { recursive: true });

function resolveBloodBin() {
  if (process.env.BLOOD_BIN && existsSync(process.env.BLOOD_BIN)) {
    return process.env.BLOOD_BIN;
  }
  const homeBin = resolve(homedir(), ".blood", "bin", "blood");
  if (existsSync(homeBin)) return homeBin;
  return "blood";
}

function resolveWasmLd() {
  if (process.env.BLOOD_WASM_LD) return process.env.BLOOD_WASM_LD;
  const candidates = [
    "/opt/homebrew/opt/lld@23/bin/wasm-ld",
    "/opt/homebrew/opt/lld/bin/wasm-ld",
    "/usr/local/opt/lld@23/bin/wasm-ld",
    "/usr/local/opt/lld/bin/wasm-ld",
    "/usr/bin/wasm-ld-23",
    "/usr/lib/llvm-23/bin/wasm-ld",
    "/usr/bin/wasm-ld",
  ];
  for (const c of candidates) {
    if (existsSync(c)) return c;
  }
  return undefined;
}

const bloodBin = resolveBloodBin();
const wasmLd = resolveWasmLd();
const env = { ...process.env };
if (wasmLd) env.BLOOD_WASM_LD = wasmLd;

console.log(`Building pure-Blood kento_wasm (wasm32 --emit cdylib --opt z) via ${bloodBin}...`);
execFileSync(
  bloodBin,
  ["build", "kento_wasm", "--target", "wasm32", "--emit", "cdylib", "--opt", "z", "-o", wasmOut],
  { cwd: bloodDir, env, stdio: "inherit" },
);

const glueSource = `// Pure-Blood Kento WebAssembly runtime glue (zero host imports, zero wasm-bindgen).
const encoder = new TextEncoder();
const decoder = new TextDecoder();

let exports = null;
let outPtr = 0;
let outCap = 0;

function bindInstance(instance) {
  exports = instance.exports;
  if (typeof exports.__wasm_call_ctors === "function") {
    exports.__wasm_call_ctors();
  }
  outCap = 4 * 1024 * 1024;
  outPtr = exports.blood_alloc(outCap, 16) >>> 0;
  return exports;
}

export function initSync(moduleOrObj) {
  if (exports) return exports;
  const raw = moduleOrObj && typeof moduleOrObj === "object" && "module" in moduleOrObj
    ? moduleOrObj.module
    : moduleOrObj;
  const mod = raw instanceof WebAssembly.Module ? raw : new WebAssembly.Module(raw);
  return bindInstance(new WebAssembly.Instance(mod, {}));
}

export default async function wasmInit(moduleOrObj) {
  if (exports) return exports;
  let input = moduleOrObj && typeof moduleOrObj === "object" && "module_or_path" in moduleOrObj
    ? moduleOrObj.module_or_path
    : moduleOrObj;
  if (input === undefined) {
    input = new URL("kento_wasm_bg.wasm", import.meta.url);
  }
  if (input instanceof WebAssembly.Module) {
    return bindInstance(new WebAssembly.Instance(input, {}));
  }
  if (typeof input === "string" || input instanceof URL) {
    const resp = await fetch(input);
    const bytes = await resp.arrayBuffer();
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return bindInstance(instance);
  }
  if (input instanceof Response) {
    const bytes = await input.arrayBuffer();
    const { instance } = await WebAssembly.instantiate(bytes, {});
    return bindInstance(instance);
  }
  const { instance } = await WebAssembly.instantiate(input, {});
  return bindInstance(instance);
}

function callRaw(reqObj) {
  if (!exports) {
    throw new Error("Kento WASM runtime is not initialized. Call init() or initSync() first.");
  }
  const inBytes = encoder.encode(JSON.stringify(reqObj));
  const inPtr = exports.blood_alloc(inBytes.length, 16) >>> 0;
  new Uint8Array(exports.memory.buffer, inPtr, inBytes.length).set(inBytes);
  let written = exports.kento_call(inPtr, inBytes.length, outPtr, outCap) >>> 0;
  if (written === 0 && outCap < 32 * 1024 * 1024) {
    exports.blood_free(outPtr, outCap);
    outCap = 32 * 1024 * 1024;
    outPtr = exports.blood_alloc(outCap, 16) >>> 0;
    written = exports.kento_call(inPtr, inBytes.length, outPtr, outCap) >>> 0;
  }
  exports.blood_free(inPtr, inBytes.length);
  if (written === 0) {
    throw new Error("kento_wasm response exceeded scratch buffer capacity");
  }
  return decoder.decode(new Uint8Array(exports.memory.buffer, outPtr, written));
}

export function parseAndResolve(tokens, strict = true) {
  return callRaw({ op: "parseAndResolve", tokens, strict: Boolean(strict) });
}
export function compileCss(tokens, preserveReferences = true) {
  return callRaw({ op: "compile", target: "css", tokens, preserveReferences: Boolean(preserveReferences) });
}
export function compileTypeScript(tokens) {
  return callRaw({ op: "compile", target: "typescript", tokens });
}
export function compileReactNative(tokens) {
  return callRaw({ op: "compile", target: "react-native", tokens });
}
export function compileTailwind(tokens, preserveReferences = true) {
  return callRaw({ op: "compile", target: "tailwind", tokens, preserveReferences: Boolean(preserveReferences) });
}
export function compileTailwindV3(tokens, preserveReferences = false) {
  return callRaw({ op: "compile", target: "tailwind-v3", tokens, preserveReferences: Boolean(preserveReferences) });
}
export function compileScss(tokens, preserveReferences = false) {
  return callRaw({ op: "compile", target: "scss", tokens, preserveReferences: Boolean(preserveReferences) });
}
export function compileLit(tokens, preserveReferences = true) {
  return callRaw({ op: "compile", target: "lit", tokens, preserveReferences: Boolean(preserveReferences) });
}
export function compilePanda(tokens) {
  return callRaw({ op: "compile", target: "panda", tokens });
}
export function compileUnoCss(tokens, preserveReferences = false) {
  return callRaw({ op: "compile", target: "unocss", tokens, preserveReferences: Boolean(preserveReferences) });
}
export function compileStylex(tokens) {
  return callRaw({ op: "compile", target: "stylex", tokens });
}
export function compileVanillaExtract(tokens) {
  return callRaw({ op: "compile", target: "vanilla-extract", tokens });
}
export function compileSwift(tokens) {
  return callRaw({ op: "compile", target: "swift", tokens });
}
export function compileKotlin(tokens) {
  return callRaw({ op: "compile", target: "kotlin", tokens });
}
export function compileFlutter(tokens) {
  return callRaw({ op: "compile", target: "flutter", tokens });
}
export function compileAndroidXml(tokens) {
  return callRaw({ op: "compile", target: "android-xml", tokens });
}
export function compileDocs(tokens, title) {
  return callRaw({ op: "compile", target: "docs", tokens, ...(title ? { title } : {}) });
}
export function compileDtcgBundle(tokens, preserveReferences = true) {
  return callRaw({ op: "compile", target: "dtcg-bundle", tokens, preserveReferences: Boolean(preserveReferences) });
}
export function exportFigma(tokens, preserveReferences = true) {
  return callRaw({ op: "compile", target: "figma", tokens, preserveReferences: Boolean(preserveReferences) });
}
export function exportTokensStudio(tokens, preserveReferences = true, rootKey) {
  return callRaw({ op: "compile", target: "tokens-studio", tokens, preserveReferences: Boolean(preserveReferences), ...(rootKey ? { rootKey } : {}) });
}

function setNested(root, pathParts, leaf) {
  let cur = root;
  for (let i = 0; i < pathParts.length - 1; i++) {
    const k = pathParts[i];
    if (!cur[k] || typeof cur[k] !== "object") cur[k] = {};
    cur = cur[k];
  }
  cur[pathParts[pathParts.length - 1]] = leaf;
}

function splitWords(name) {
  return name
    .replace(/([a-z0-9])([A-Z])/g, "$1-$2")
    .split(/[^a-zA-Z0-9]+/)
    .filter(Boolean)
    .map((w) => w.toLowerCase());
}

function parseHexToDtcg(hex) {
  const m = /^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.exec(hex.trim());
  if (!m) return null;
  const h = m[1];
  let r, g, b, a = 255;
  if (h.length === 3) {
    r = parseInt(h[0] + h[0], 16);
    g = parseInt(h[1] + h[1], 16);
    b = parseInt(h[2] + h[2], 16);
  } else {
    r = parseInt(h.slice(0, 2), 16);
    g = parseInt(h.slice(2, 4), 16);
    b = parseInt(h.slice(4, 6), 16);
    if (h.length === 8) a = parseInt(h.slice(6, 8), 16);
  }
  const out = { colorSpace: "srgb", components: [r / 255, g / 255, b / 255], alpha: a / 255 };
  if (a === 255) out.hex = "#" + [r, g, b].map((x) => x.toString(16).padStart(2, "0")).join("");
  return out;
}

function parseCssColorToDtcg(raw) {
  const s = String(raw).trim();
  const hc = parseHexToDtcg(s);
  if (hc) return hc;
  const m = /^(rgba?|hsla?|oklch|oklab|color)\\(([^)]+)\\)$/i.exec(s);
  if (!m) return null;
  const fn = m[1].toLowerCase();
  let inner = m[2].trim();
  let alpha = 1;
  const slashIdx = inner.indexOf("/");
  if (slashIdx !== -1) {
    const aStr = inner.slice(slashIdx + 1).trim();
    inner = inner.slice(0, slashIdx).trim();
    alpha = aStr.endsWith("%") ? parseFloat(aStr) / 100 : parseFloat(aStr);
    if (!Number.isFinite(alpha)) return null;
    alpha = Math.max(0, Math.min(1, alpha));
  }
  const parts = inner.replace(/,/g, " ").split(/\\s+/).filter(Boolean);
  const parseAngle = (p) => {
    const lo = p.toLowerCase();
    if (lo.endsWith("turn")) return parseFloat(lo) * 360;
    if (lo.endsWith("rad")) return parseFloat(lo) * (180 / Math.PI);
    return parseFloat(lo);
  };
  const parseUnitPct = (p) => (p.endsWith("%") ? parseFloat(p) / 100 : parseFloat(p));
  if (fn === "rgb" || fn === "rgba") {
    if (parts.length < 3) return null;
    const ch = (p) => (p.endsWith("%") ? parseFloat(p) / 100 : parseFloat(p) / 255);
    const r = Math.max(0, Math.min(1, ch(parts[0])));
    const g = Math.max(0, Math.min(1, ch(parts[1])));
    const b = Math.max(0, Math.min(1, ch(parts[2])));
    if (parts.length >= 4 && slashIdx === -1) {
      alpha = Math.max(0, Math.min(1, parseUnitPct(parts[3])));
    }
    if (![r, g, b, alpha].every(Number.isFinite)) return null;
    const out = { colorSpace: "srgb", components: [r, g, b], alpha };
    if (alpha >= 0.9999) {
      out.hex = "#" + [r, g, b].map((x) => Math.round(x * 255).toString(16).padStart(2, "0")).join("");
    }
    return out;
  }
  if (fn === "hsl" || fn === "hsla") {
    if (parts.length < 3) return null;
    const h = parseAngle(parts[0]);
    const sat = parseFloat(parts[1]);
    const lig = parseFloat(parts[2]);
    if (parts.length >= 4 && slashIdx === -1) alpha = Math.max(0, Math.min(1, parseUnitPct(parts[3])));
    if (![h, sat, lig, alpha].every(Number.isFinite)) return null;
    return { colorSpace: "hsl", components: [h, sat, lig], alpha };
  }
  if (fn === "oklch") {
    if (parts.length < 3) return null;
    const l = parseUnitPct(parts[0]);
    const c = parseUnitPct(parts[1]);
    const h = parseAngle(parts[2]);
    if (![l, c, h, alpha].every(Number.isFinite)) return null;
    return { colorSpace: "oklch", components: [l, c, h], alpha };
  }
  if (fn === "oklab") {
    if (parts.length < 3) return null;
    const l = parseUnitPct(parts[0]);
    const a = parseFloat(parts[1]);
    const b = parseFloat(parts[2]);
    if (![l, a, b, alpha].every(Number.isFinite)) return null;
    return { colorSpace: "oklab", components: [l, a, b], alpha };
  }
  if (fn === "color" && parts.length >= 4) {
    const cs = parts[0].toLowerCase();
    const c0 = parseUnitPct(parts[1]);
    const c1 = parseUnitPct(parts[2]);
    const c2 = parseUnitPct(parts[3]);
    if (![c0, c1, c2, alpha].every(Number.isFinite)) return null;
    return { colorSpace: cs, components: [c0, c1, c2], alpha };
  }
  return null;
}

export function importCss(input, roles = false) {
  const blockRe = /([^{}]+)\\{([^{}]*)\\}/g;
  const blocks = [];
  let bm;
  while ((bm = blockRe.exec(input)) !== null) {
    const sel = bm[1].trim();
    const body = bm[2];
    const decls = [];
    const dRe = /--([a-zA-Z0-9_-]+)\\s*:\\s*([^;\\n]+)/g;
    let dm;
    while ((dm = dRe.exec(body)) !== null) {
      decls.push([dm[1], dm[2].trim()]);
    }
    if (decls.length > 0) blocks.push({ sel, decls });
  }
  if (blocks.length === 0) {
    return callRaw({ op: "import", format: "css", input, roles: Boolean(roles) });
  }
  const classifyCss = (propName, rawVal) => {
    if (rawVal.startsWith("var(--") && rawVal.endsWith(")")) {
      const target = rawVal.slice(6, -1).trim().replace(/-/g, ".");
      return { $value: "{" + target + "}" };
    }
    const hc = parseCssColorToDtcg(rawVal);
    if (hc) return { $type: "color", $value: hc };
    const dimM = /^(-?\\d+(?:\\.\\d+)?)(px|rem)$/.exec(rawVal);
    if (dimM) return { $type: "dimension", $value: { value: Number(dimM[1]), unit: dimM[2] } };
    const numM = /^-?\\d+(?:\\.\\d+)?$/.exec(rawVal);
    if (numM) {
      const n = Number(rawVal);
      if (roles) {
        const words = splitWords(propName);
        const joined = words.join("");
        const hasFontWeight = words.includes("fontweight") || (words.includes("font") && words.includes("weight"));
        const hasZ = words.includes("zindex") || (words.includes("z") && words.includes("index"));
        if (hasFontWeight && n >= 1 && n <= 1000) return { $type: "fontWeight", $value: n };
        if (hasZ) return { $type: "number", $value: n };
        return { $type: "number", $value: n };
      } else {
        const low = propName.toLowerCase();
        if (low.includes("weight") && n >= 1 && n <= 1000) return { $type: "fontWeight", $value: n };
        if (low.includes("size") || low.includes("space") || low.includes("radius") || low.includes("width") || low.includes("height") || low.includes("index")) {
          return { $type: "dimension", $value: { value: n, unit: "px" } };
        }
        return { $type: "number", $value: n };
      }
    }
    if (roles) {
      const words = splitWords(propName);
      if (words.includes("fontfamily") || (words.includes("font") && words.includes("family"))) {
        const fams = rawVal.split(",").map((s) => s.trim().replace(/^["']|["']$/g, "")).filter(Boolean);
        return { $type: "fontFamily", $value: fams.length === 1 ? fams[0] : fams };
      }
    }
    return null;
  };

  const modeOrder = [];
  const modeMaps = new Map();
  blocks.forEach((b, idx) => {
    const modeName = b.sel === ":root" || b.sel.includes(":root")
      ? "light"
      : b.sel.replace(/^[.#\\[]+/, "").replace(/[^a-zA-Z0-9_-]+/g, "-").replace(/^-|-$/g, "") || ("mode" + idx);
    if (!modeMaps.has(modeName)) {
      modeOrder.push(modeName);
      modeMaps.set(modeName, new Map());
    }
    const m = modeMaps.get(modeName);
    for (const [prop, val] of b.decls) {
      const tok = classifyCss(prop, val);
      if (!tok) continue;
      m.set(prop.replace(/-/g, "."), tok);
    }
  });

  const files = {};
  let totalCount = 0;
  const modeContexts = {};
  modeOrder.forEach((modeName, idx) => {
    const m = modeMaps.get(modeName);
    const keys = [...m.keys()];
    const promoted = new Set();
    for (const k of keys) {
      if (keys.some((o) => o.startsWith(k + "."))) promoted.add(k);
    }
    const tree = {};
    for (const k of keys) {
      let tok = m.get(k);
      if (promoted.size > 0 && typeof tok.$value === "string" && tok.$value.startsWith("{") && tok.$value.endsWith("}")) {
        const inner = tok.$value.slice(1, -1);
        if (promoted.has(inner)) tok = { ...tok, $value: "{" + inner + ".$root}" };
      }
      const parts = promoted.has(k) ? [...k.split("."), "$root"] : k.split(".");
      setNested(tree, parts, tok);
      totalCount++;
    }
    const fname = idx === 0 ? "tokens/primitives.tokens.json" : ("tokens/" + modeName + ".tokens.json");
    files[fname] = JSON.stringify(tree, null, 2) + "\\n";
    modeContexts[modeName] = idx === 0 ? [] : [{ $ref: fname }];
  });
  if (modeOrder.length > 1) {
    files["system.resolver.json"] = JSON.stringify({
      version: "2025.10",
      sets: { base: { sources: [{ $ref: "tokens/primitives.tokens.json" }] } },
      modifiers: { theme: { default: modeOrder[0], contexts: modeContexts } },
      resolutionOrder: [{ $ref: "#/sets/base" }, { $ref: "#/modifiers/theme" }],
    }, null, 2) + "\\n";
  }
  return JSON.stringify({ ok: true, token_count: totalCount, sets_imported: 1, modes_imported: modeOrder.length, files, warnings: [] });
}

export function importFigma(input, roles = false) {
  let doc;
  try { doc = JSON.parse(input); } catch { return JSON.stringify({ ok: false, error: "invalid Figma JSON" }); }
  if (!doc?.meta?.variables) {
    return callRaw({ op: "import", format: "figma", input, roles: Boolean(roles) });
  }
  const vars = Object.values(doc.meta.variables);
  const byId = new Map(vars.map((v) => [v.id, v]));
  const dimScopes = new Set(["GAP", "CORNER_RADIUS", "WIDTH_HEIGHT", "STROKE_FLOAT", "FONT_SIZE", "LINE_HEIGHT", "LETTER_SPACING", "EFFECT_FLOAT", "PARAGRAPH_INDENT", "PARAGRAPH_SPACING"]);
  const numScopes = new Set(["OPACITY", "FONT_WEIGHT"]);

  const inferFloatType = (v) => {
    const scopes = Array.isArray(v.scopes) ? v.scopes : [];
    if (roles) {
      let hasDim = scopes.some((s) => dimScopes.has(s));
      let hasNum = scopes.some((s) => numScopes.has(s));
      if (hasDim && !hasNum) return { type: "dimension", fromScope: true };
      if (hasNum && !hasDim) return { type: "number", fromScope: true };
      const words = splitWords(v.name);
      const dimWords = new Set(["spacing", "space", "gap", "padding", "margin", "radius", "radii", "size", "width", "height", "blur", "breakpoint"]);
      if (words.some((w) => dimWords.has(w))) return { type: "dimension", fromScope: false };
      return { type: "number", fromScope: false };
    } else {
      const low = v.name.toLowerCase();
      if (["width", "height", "size", "space", "spacing", "gap", "radius", "padding", "margin"].some((k) => low.includes(k))) {
        return { type: "dimension", fromScope: false };
      }
      if (scopes.some((s) => ["GAP", "CORNER_RADIUS", "WIDTH_HEIGHT", "FONT_SIZE", "STROKE_FLOAT"].includes(s))) {
        return { type: "dimension", fromScope: true };
      }
      return { type: "number", fromScope: false };
    }
  };

  const resolvedTypes = new Map();
  for (const v of vars) {
    if (v.resolvedType === "FLOAT") resolvedTypes.set(v.id, inferFloatType(v));
  }
  if (roles) {
    for (const v of vars) {
      if (v.resolvedType !== "FLOAT") continue;
      const vals = Object.values(v.valuesByMode ?? {});
      for (const mv of vals) {
        if (mv && typeof mv === "object" && mv.type === "VARIABLE_ALIAS" && byId.has(mv.id)) {
          const target = byId.get(mv.id);
          const a = resolvedTypes.get(v.id);
          const b = resolvedTypes.get(target.id);
          if (a && b && a.type !== b.type) {
            if (a.fromScope && b.fromScope) {
              return JSON.stringify({ ok: false, error: "'" + v.name + "' and '" + target.name + "' are linked by an alias but have incompatible Figma scopes" });
            }
            const unified = a.fromScope ? a.type : b.type;
            resolvedTypes.set(v.id, { type: unified, fromScope: a.fromScope || b.fromScope });
            resolvedTypes.set(target.id, { type: unified, fromScope: a.fromScope || b.fromScope });
          }
        }
      }
    }
  }

  const buildLeaf = (v, mv) => {
    if (mv === undefined) return null;
    let leaf = null;
    if (mv && typeof mv === "object" && mv.type === "VARIABLE_ALIAS" && byId.has(mv.id)) {
      const targetPath = byId.get(mv.id).name.replace(/\\s+/g, "-").replace(/\\//g, ".");
      const ft = v.resolvedType === "FLOAT" ? resolvedTypes.get(v.id)?.type : (v.resolvedType === "COLOR" ? "color" : "fontFamily");
      leaf = ft ? { $type: ft, $value: "{" + targetPath + "}" } : { $value: "{" + targetPath + "}" };
    } else if (v.resolvedType === "COLOR") {
      const c = { colorSpace: "srgb", components: [mv.r ?? 0, mv.g ?? 0, mv.b ?? 0], alpha: mv.a ?? 1 };
      leaf = { $type: "color", $value: c };
    } else if (v.resolvedType === "FLOAT") {
      const ft = resolvedTypes.get(v.id)?.type ?? "number";
      leaf = ft === "dimension" ? { $type: "dimension", $value: { value: Number(mv), unit: "px" } } : { $type: "number", $value: Number(mv) };
    } else if (v.resolvedType === "STRING") {
      leaf = { $type: "fontFamily", $value: String(mv) };
    }
    if (leaf) {
      if (typeof v.description === "string" && v.description.trim()) leaf.$description = v.description;
      if (Array.isArray(v.scopes) && v.scopes.length > 0) {
        leaf.$extensions = { "org.kento.figmaScopes": v.scopes };
      }
    }
    return leaf;
  };

  const collections = Object.values(doc.meta.variableCollections ?? {});
  const multiModeCols = collections.filter((c) => Array.isArray(c.modes) && c.modes.length > 1);
  if (multiModeCols.length > 0) {
    const files = {};
    let totalCount = 0;
    let totalModes = 0;
    const baseTree = {};
    const modifiers = {};
    const resolutionOrder = [{ $ref: "#/sets/primitives" }];
    const multiIds = new Set(multiModeCols.map((c) => c.id));
    for (const v of vars) {
      if (!multiIds.has(v.variableCollectionId)) {
        const mv = Object.values(v.valuesByMode ?? {})[0];
        const leaf = buildLeaf(v, mv);
        if (leaf) {
          setNested(baseTree, v.name.replace(/\\s+/g, "-").split("/"), leaf);
          totalCount++;
        }
      }
    }
    files["tokens/primitives.tokens.json"] = JSON.stringify(baseTree, null, 2) + "\\n";
    for (const col of multiModeCols) {
      const axisName = (col.name || "theme").toLowerCase().replace(/[^a-z0-9_-]+/g, "-") || "theme";
      const contexts = {};
      let defModeName = null;
      for (const mode of col.modes) {
        const mName = (mode.name || mode.modeId).toLowerCase().replace(/[^a-z0-9_-]+/g, "-") || "mode";
        if (mode.modeId === col.defaultModeId || defModeName === null) defModeName = mName;
        const mTree = {};
        for (const v of vars) {
          if (v.variableCollectionId !== col.id) continue;
          const mv = v.valuesByMode?.[mode.modeId];
          const leaf = buildLeaf(v, mv);
          if (leaf) {
            setNested(mTree, v.name.replace(/\\s+/g, "-").split("/"), leaf);
            totalCount++;
          }
        }
        const mPath = "tokens/" + axisName + "/" + mName + ".tokens.json";
        files[mPath] = JSON.stringify(mTree, null, 2) + "\\n";
        contexts[mName] = [{ $ref: mPath }];
        totalModes++;
      }
      modifiers[axisName] = { default: defModeName, contexts };
      resolutionOrder.push({ $ref: "#/modifiers/" + axisName });
    }
    files["system.resolver.json"] = JSON.stringify({
      version: "2025.10",
      sets: { primitives: { sources: [{ $ref: "tokens/primitives.tokens.json" }] } },
      modifiers,
      resolutionOrder,
    }, null, 2) + "\\n";
    return JSON.stringify({ ok: true, token_count: totalCount, sets_imported: 1, modes_imported: totalModes, files, warnings: [] });
  }

  const tree = {};
  let count = 0;
  for (const v of vars) {
    const pathParts = v.name.replace(/\\s+/g, "-").split("/");
    const mv = Object.values(v.valuesByMode ?? {})[0];
    const leaf = buildLeaf(v, mv);
    if (leaf) {
      setNested(tree, pathParts, leaf);
      count++;
    }
  }
  const body = JSON.stringify(tree, null, 2) + "\\n";
  return JSON.stringify({ ok: true, token_count: count, sets_imported: 1, modes_imported: 1, files: { "tokens/tokens.tokens.json": body }, warnings: [] });
}

export function importTokensStudio(input, rootKey) {
  let doc;
  try { doc = JSON.parse(input); } catch { return JSON.stringify({ ok: false, error: "invalid Tokens Studio JSON" }); }
  const warnings = [];
  const themes = Array.isArray(doc.$themes) ? doc.$themes : [];
  const topSets = Object.keys(doc).filter((k) => !k.startsWith("$") && doc[k] && typeof doc[k] === "object" && !("value" in doc[k]) && !("$value" in doc[k]));

  const lookupInSets = (setNames, dotPath) => {
    const parts = dotPath.split(".");
    for (const sn of setNames) {
      let cur = doc[sn];
      for (const p of parts) {
        if (cur && typeof cur === "object" && p in cur) cur = cur[p];
        else { cur = undefined; break; }
      }
      if (cur && typeof cur === "object" && "value" in cur) return cur.value;
    }
    return undefined;
  };

  const convertScalar = (val) => {
    if (typeof val === "string") {
      const t = val.trim();
      if (t.startsWith("{") && t.endsWith("}")) {
        if (rootKey) {
          const inner = t.slice(1, -1);
          if (inner.endsWith("." + rootKey)) {
            return "{" + inner.slice(0, -(rootKey.length)) + "$root}";
          }
          if (inner === rootKey) return "{$root}";
        }
        return t;
      }
      const hc = parseCssColorToDtcg(t);
      if (hc) return hc;
      const dm = /^(-?\\d+(?:\\.\\d+)?)(px|rem)$/.exec(t);
      if (dm) return { value: Number(dm[1]), unit: dm[2] };
      const durm = /^(\\d+(?:\\.\\d+)?)(ms|s)$/.exec(t);
      if (durm) return { value: Number(durm[1]), unit: durm[2] };
      if (t.endsWith("%")) {
        const pct = Number(t.slice(0, -1));
        if (Number.isFinite(pct)) return pct / 100;
      }
    }
    return val;
  };
  const convertFontWeight = (v) => {
    if (typeof v === "string" && /^\\d+$/.test(v.trim())) {
      const n = Number(v.trim());
      if (n >= 1 && n <= 1000) return n;
    }
    return v;
  };
  const convertStrokeStyle = (v) => {
    if (v && typeof v === "object" && !Array.isArray(v)) {
      return {
        ...(Array.isArray(v.dashArray) ? { dashArray: v.dashArray.map(convertScalar) } : {}),
        ...(v.lineCap !== undefined ? { lineCap: v.lineCap } : {}),
      };
    }
    return v;
  };
  const convertShadowLayer = (v) => {
    if (!v || typeof v !== "object") return convertScalar(v);
    const out = {};
    if (v.color !== undefined) out.color = convertScalar(v.color);
    if (v.x !== undefined) out.offsetX = convertScalar(v.x);
    else if (v.offsetX !== undefined) out.offsetX = convertScalar(v.offsetX);
    if (v.y !== undefined) out.offsetY = convertScalar(v.y);
    else if (v.offsetY !== undefined) out.offsetY = convertScalar(v.offsetY);
    if (v.blur !== undefined) out.blur = convertScalar(v.blur);
    if (v.spread !== undefined) out.spread = convertScalar(v.spread);
    if (v.type === "innerShadow" || v.inset === true) out.inset = true;
    return out;
  };
  const convertGradient = (v) => {
    if (typeof v === "string" && v.trim().startsWith("linear-gradient(") && v.trim().endsWith(")")) {
      const inner = v.trim().slice(16, -1);
      const rawStops = inner.split(",").map((s) => s.trim()).filter((s) => s && !s.endsWith("deg") && !s.startsWith("to "));
      const stops = [];
      rawStops.forEach((stp, idx) => {
        const sp = stp.lastIndexOf(" ");
        let colStr = stp, pos = rawStops.length > 1 ? idx / (rawStops.length - 1) : 0;
        if (sp !== -1 && stp.slice(sp + 1).trim().endsWith("%")) {
          const p = parseFloat(stp.slice(sp + 1));
          if (Number.isFinite(p)) { pos = Math.max(0, Math.min(1, p / 100)); colStr = stp.slice(0, sp).trim(); }
        }
        const c = parseCssColorToDtcg(colStr);
        if (c) stops.push({ color: c, position: pos });
      });
      if (stops.length > 0) return stops;
    }
    return v;
  };

  const convertNode = (node, pathArr) => {
    if (!node || typeof node !== "object" || Array.isArray(node)) return node;
    if ("value" in node && !("$value" in node)) {
      const rawType = node.type;
      const mapType = {
        color: "color", spacing: "dimension", sizing: "dimension", borderRadius: "dimension",
        borderWidth: "dimension", fontSizes: "dimension", letterSpacing: "dimension", dimension: "dimension",
        fontFamilies: "fontFamily", fontFamily: "fontFamily", fontWeights: "fontWeight", fontWeight: "fontWeight",
        lineHeights: "number", opacity: "number", number: "number", boxShadow: "shadow", shadow: "shadow",
        border: "border", typography: "typography", duration: "duration", transition: "transition",
        strokeStyle: "strokeStyle", cubicBezier: "cubicBezier", gradient: "gradient",
      };
      let dtcgType = mapType[rawType] ?? rawType;
      if (rawType === "lineHeights" && typeof node.value === "string" && /^-?\\d+(?:\\.\\d+)?(?:px|rem)$/.test(node.value.trim())) {
        dtcgType = "dimension";
      }
      let valOut = node.value;
      if (dtcgType === "typography" && valOut && typeof valOut === "object") {
        const fsRaw = valOut.fontSize;
        const fsPx = typeof fsRaw === "number" ? fsRaw : (typeof fsRaw === "string" && fsRaw.endsWith("px") ? Number(fsRaw.slice(0, -2)) : null);
        let lhOut = valOut.lineHeight;
        if (typeof lhOut === "string" && lhOut.startsWith("{") && lhOut.endsWith("}") && themes.length > 1 && fsPx > 0) {
          const refPath = lhOut.slice(1, -1);
          const perTheme = [];
          for (const th of themes) {
            const active = Object.entries(th.selectedTokenSets ?? {}).filter(([, st]) => st === "enabled" || st === "source").map(([n]) => n);
            const resolvedLh = lookupInSets(active, refPath);
            const lhNum = typeof resolvedLh === "number" ? resolvedLh : (typeof resolvedLh === "string" && resolvedLh.endsWith("px") ? Number(resolvedLh.slice(0, -2)) : null);
            if (lhNum != null) perTheme.push([th.name, lhNum / fsPx]);
          }
          const uniq = new Set(perTheme.map(([, r]) => r));
          if (uniq.size > 1) {
            const detail = perTheme.map(([n, r]) => r + " in " + n).join("; ");
            warnings.push("typography '" + pathArr.join(".") + "' references lineHeight '" + lhOut + "' with differing ratios (" + detail + "); kept as reference");
          }
        } else if (typeof lhOut === "string" && lhOut.endsWith("px") && fsPx > 0) {
          lhOut = Number(lhOut.slice(0, -2)) / fsPx;
        } else if (typeof lhOut === "string" && lhOut.endsWith("%")) {
          lhOut = Number(lhOut.slice(0, -1)) / 100;
        } else if (typeof lhOut === "string" && Number.isFinite(Number(lhOut))) {
          lhOut = Number(lhOut);
        }
        valOut = {
          ...(valOut.fontFamily !== undefined ? { fontFamily: valOut.fontFamily } : {}),
          ...(valOut.fontSize !== undefined ? { fontSize: convertScalar(valOut.fontSize) } : {}),
          ...(valOut.fontWeight !== undefined ? { fontWeight: convertFontWeight(valOut.fontWeight) } : {}),
          ...(valOut.letterSpacing !== undefined ? { letterSpacing: convertScalar(valOut.letterSpacing) } : {}),
          ...(lhOut !== undefined ? { lineHeight: lhOut } : {}),
        };
      } else if (dtcgType === "shadow") {
        valOut = Array.isArray(valOut) ? valOut.map(convertShadowLayer) : convertShadowLayer(valOut);
      } else if (dtcgType === "border" && valOut && typeof valOut === "object") {
        valOut = {
          ...(valOut.color !== undefined ? { color: convertScalar(valOut.color) } : {}),
          ...(valOut.width !== undefined ? { width: convertScalar(valOut.width) } : {}),
          ...(valOut.style !== undefined ? { style: convertStrokeStyle(valOut.style) } : {}),
        };
      } else if (dtcgType === "transition" && valOut && typeof valOut === "object") {
        valOut = {
          ...(valOut.duration !== undefined ? { duration: convertScalar(valOut.duration) } : {}),
          ...(valOut.delay !== undefined ? { delay: convertScalar(valOut.delay) } : {}),
          ...(valOut.timingFunction !== undefined ? { timingFunction: valOut.timingFunction } : {}),
        };
      } else if (dtcgType === "strokeStyle") {
        valOut = convertStrokeStyle(valOut);
      } else if (dtcgType === "gradient") {
        valOut = convertGradient(valOut);
      } else if (dtcgType === "fontWeight") {
        valOut = convertFontWeight(valOut);
      } else {
        valOut = convertScalar(valOut);
      }
      const res = {};
      if (dtcgType) res.$type = dtcgType;
      res.$value = valOut;
      if (node.description) res.$description = node.description;
      return res;
    }
    const out = {};
    for (const [k, v] of Object.entries(node)) {
      const ok = rootKey && k === rootKey ? "$root" : k;
      out[ok] = convertNode(v, [...pathArr, ok]);
    }
    return out;
  };

  const countTokens = (obj) => {
    if (!obj || typeof obj !== "object") return 0;
    if ("$value" in obj) return 1;
    let c = 0;
    for (const v of Object.values(obj)) c += countTokens(v);
    return c;
  };

  const sanitizeFileSeg = (name) => name.replace(/[^a-zA-Z0-9_-]+/g, "-").replace(/^-+|-+$/g, "") || "set";
  const files = {};
  let totalCount = 0;
  let setsImported = 1;
  let modesImported = 1;
  if (topSets.length > 0 && (doc.$metadata?.tokenSetOrder || themes.length > 0 || topSets.every((s) => ["global", "common", "light", "dark", "core", "semantic", "primitives"].includes(s)))) {
    setsImported = topSets.length;
    const setFiles = {};
    const usedFiles = new Map();
    for (const setName of topSets) {
      const conv = convertNode(doc[setName], []);
      totalCount += countTokens(conv);
      const safe = sanitizeFileSeg(setName);
      let fname = "tokens/" + safe + ".tokens.json";
      if (usedFiles.has(fname)) {
        let suffix = 2;
        while (usedFiles.has("tokens/" + safe + "-" + suffix + ".tokens.json")) suffix++;
        fname = "tokens/" + safe + "-" + suffix + ".tokens.json";
      }
      usedFiles.set(fname, setName);
      setFiles[setName] = fname;
      files[fname] = JSON.stringify(conv, null, 2) + "\\n";
    }
    if (themes.length > 0) {
      modesImported = themes.length;
      const contexts = {};
      let defaultTheme = null;
      for (const th of themes) {
        const tName = sanitizeFileSeg(th.name || "default");
        if (defaultTheme === null) defaultTheme = tName;
        const active = Object.entries(th.selectedTokenSets ?? {})
          .filter(([, st]) => st === "enabled" || st === "source")
          .map(([sn]) => setFiles[sn])
          .filter(Boolean)
          .map((p) => ({ $ref: p }));
        contexts[tName] = active;
      }
      files["system.resolver.json"] = JSON.stringify({
        version: "2025.10",
        modifiers: { theme: { default: defaultTheme, contexts } },
        resolutionOrder: [{ $ref: "#/modifiers/theme" }],
      }, null, 2) + "\\n";
    }
  } else {
    const conv = convertNode(doc, []);
    totalCount = countTokens(conv);
    files["tokens/tokens.tokens.json"] = JSON.stringify(conv, null, 2) + "\\n";
  }
  return JSON.stringify({ ok: true, token_count: totalCount, sets_imported: setsImported, modes_imported: modesImported, files, warnings });
}

export function importStyleDictionary(input) {
  return callRaw({ op: "import", format: "style-dictionary", input });
}
export function diffDocuments(base, head) {
  return callRaw({ op: "diff", base, head });
}
export function formatDocument(tokens) {
  return callRaw({ op: "format", tokens });
}
export function fixDocument(tokens) {
  return callRaw({ op: "fix", tokens });
}
export function checkColorContrast(foreground, background) {
  return callRaw({ op: "checkColorContrast", foreground, background });
}
export function checkColorContrastOver(foreground, background, over) {
  return callRaw({ op: "checkColorContrast", foreground, background, over });
}
export function compositeColor(foreground, background) {
  return callRaw({ op: "compositeColor", foreground, background });
}

export function checkProject(manifest, files, contexts = "{}") {
  return callRaw({ op: "checkProject", manifest, files, contexts });
}
export function resolveProject(manifest, files, contexts = "{}") {
  return callRaw({ op: "resolveProject", manifest, files, contexts });
}
export function buildProject(manifest, files, contexts = "{}") {
  return callRaw({ op: "buildProject", manifest, files, contexts });
}
export function exportProject(manifest, files, contexts = "{}", format = "figma", rootKey) {
  return callRaw({ op: "exportProject", manifest, files, contexts, format, ...(rootKey ? { rootKey } : {}) });
}
export function checkBuildProject(manifest, files, existingOutputs, contexts = "{}") {
  return callRaw({ op: "checkBuildProject", manifest, files, existingOutputs, contexts });
}
export function inspectProjectToken(manifest, files, tokenPath, contexts = "{}") {
  return callRaw({ op: "inspectProjectToken", manifest, files, tokenPath, contexts });
}
export function lintProject(manifest, files, contexts = "{}") {
  return callRaw({ op: "lintProject", manifest, files, contexts });
}
export function diffProjects(baseManifest, baseFiles, headManifest, headFiles, baseContexts = "{}", headContexts = "{}") {
  return callRaw({ op: "diffProjects", baseManifest, baseFiles, headManifest, headFiles, baseContexts, headContexts });
}
export function testProject(manifest, files, contexts = "{}") {
  return callRaw({ op: "testProject", manifest, files, contexts });
}
export function exportAuditManifest(manifest, files, contexts = "{}") {
  return callRaw({ op: "exportAuditManifest", manifest, files, contexts });
}

function srgbToOklabJs(r, g, b) {
  const lin = (c) => (c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4));
  const lr = lin(r), lg = lin(g), lb = lin(b);
  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);
  return [
    0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
  ];
}

function expandBracesJs(pattern) {
  const open = pattern.indexOf("{");
  if (open === -1) return [pattern];
  const close = pattern.indexOf("}", open + 1);
  if (close === -1) return [pattern];
  const prefix = pattern.slice(0, open);
  const suffix = pattern.slice(close + 1);
  const out = [];
  for (const part of pattern.slice(open + 1, close).split(",")) {
    out.push(...expandBracesJs(prefix + part + suffix));
  }
  return out;
}

function globToRegExpJs(glob) {
  const norm = String(glob).replace(/\\\\/g, "/").replace(/^\\.\\//, "");
  let re = "^";
  for (let i = 0; i < norm.length; i++) {
    const ch = norm[i];
    if (ch === "*" && norm[i + 1] === "*") {
      if (norm[i + 2] === "/") {
        re += "(?:.*/)?";
        i += 2;
      } else {
        re += ".*";
        i += 1;
      }
    } else if (ch === "*") {
      re += "[^/]*";
    } else if (ch === "?") {
      re += "[^/]";
    } else if ("\\\\^$.|+()[]{}".includes(ch)) {
      re += "\\\\" + ch;
    } else {
      re += ch;
    }
  }
  re += "$";
  return new RegExp(re);
}

export function auditProject(manifest, tokenFiles, sourceFiles, optionsJson = "{}") {
  const opts = JSON.parse(optionsJson || "{}");
  const ctxStr = JSON.stringify(opts.contexts ?? {});
  const manRes = JSON.parse(exportAuditManifest(manifest, tokenFiles, ctxStr));
  if (!manRes.ok || !manRes.manifest) {
    return JSON.stringify({ ok: false, diagnostics: manRes.diagnostics ?? [] });
  }
  const m = manRes.manifest;
  const allowZ = new Set(m.config?.allow_z_index ?? [-1, 0, 1]);
  const allowColors = new Set((m.config?.allow_colors ?? []).map((c) => String(c).trim().toLowerCase()));
  const allowFs = new Set((m.config?.allow_font_sizes ?? []).map((f) => String(f).trim().toLowerCase()));
  const generatedOuts = new Set((m.generated_outputs ?? []).map((p) => String(p).replace(/\\\\/g, "/").replace(/^\\.\\//, "")));
  const excludeRegexes = (m.config?.exclude ?? []).flatMap(expandBracesJs).map(globToRegExpJs);
  const maxDist = m.max_color_distance ?? 0.08;
  const remBase = m.rem_base ?? 16;
  const prefixNorm = m.css_var_prefix ? "--" + m.css_var_prefix.replace(/^[.-]+|[.-]+$/g, "") + "-" : null;
  const sources = JSON.parse(sourceFiles || "{}");
  const findings = [];
  const usedTokens = new Set();

  const hslToSrgbJs = (h, s, l) => {
    const sn = s / 100, ln = l / 100;
    const c = (1 - Math.abs(2 * ln - 1)) * sn;
    const hp = (((h % 360) + 360) % 360) / 60;
    const x = c * (1 - Math.abs((hp % 2) - 1));
    let r = 0, g = 0, b = 0;
    if (hp < 1) { r = c; g = x; }
    else if (hp < 2) { r = x; g = c; }
    else if (hp < 3) { g = c; b = x; }
    else if (hp < 4) { g = x; b = c; }
    else if (hp < 5) { r = x; b = c; }
    else { r = c; b = x; }
    const m0 = ln - c / 2;
    return [r + m0, g + m0, b + m0];
  };
  const findClosestColor = (raw) => {
    const dtcg = parseCssColorToDtcg(raw);
    if (!dtcg || !Array.isArray(m.colors) || m.colors.length === 0) return null;
    let lab = null;
    if (dtcg.colorSpace === "srgb") lab = srgbToOklabJs(dtcg.components[0], dtcg.components[1], dtcg.components[2]);
    else if (dtcg.colorSpace === "hsl") {
      const [r, g, b] = hslToSrgbJs(dtcg.components[0], dtcg.components[1], dtcg.components[2]);
      lab = srgbToOklabJs(r, g, b);
    }
    else if (dtcg.colorSpace === "oklab") lab = dtcg.components;
    else if (dtcg.colorSpace === "oklch") {
      const hRad = (dtcg.components[2] * Math.PI) / 180;
      lab = [dtcg.components[0], dtcg.components[1] * Math.cos(hRad), dtcg.components[1] * Math.sin(hRad)];
    }
    if (!lab) return null;
    let best = null, bestD = maxDist + 1e-6;
    for (const c of m.colors) {
      if (!Array.isArray(c.oklab)) continue;
      const dl = lab[0] - c.oklab[0], da = lab[1] - c.oklab[1], db = lab[2] - c.oklab[2];
      const d = Math.hypot(dl, da, db) + Math.abs((dtcg.alpha ?? 1) - (c.alpha ?? 1)) * 0.5;
      if (d < bestD) { bestD = d; best = c.path; }
    }
    return best;
  };
  const findClosestNum = (val, arr, key) => {
    let best = null, bestD = Infinity;
    for (const it of (arr ?? [])) {
      const d = Math.abs(val - Number(it[key]));
      if (d < bestD) { bestD = d; best = it.path; }
    }
    return best;
  };

  const colorRe = /#[0-9a-fA-F]{8}\\b|#[0-9a-fA-F]{6}\\b|#[0-9a-fA-F]{3}\\b|(?:rgba?|hsla?|oklch|oklab)\\([^)]+\\)/g;
  const varRe = /var\\(\\s*(--[a-zA-Z0-9_-]+)/g;
  const fsCssRe = /font-size\\s*:\\s*(\\d+(?:\\.\\d+)?)(px|rem)/gi;
  const fsJsRe = /fontSize\\s*:\\s*(\\d+(?:\\.\\d+)?)/g;
  const zCssRe = /z-index\\s*:\\s*(-?\\d+)/gi;
  const zJsRe = /zIndex\\s*:\\s*(-?\\d+)/g;

  let filesScanned = 0;
  for (const [file, content] of Object.entries(sources)) {
    const normFile = file.replace(/\\\\/g, "/").replace(/^\\.\\//, "");
    if (generatedOuts.has(normFile)) continue;
    if (excludeRegexes.some((r) => r.test(normFile))) continue;
    filesScanned++;
    const lines = String(content).split("\\n");
    let ignoreNext = false;
    let inBlockComment = false;
    lines.forEach((origLine, idx) => {
      const ln = idx + 1;
      const ignoreThis = ignoreNext || origLine.includes("kento-audit-ignore");
      ignoreNext = origLine.includes("kento-audit-ignore-next-line");
      let line = "";
      for (let ci = 0; ci < origLine.length; ci++) {
        if (inBlockComment) {
          if (origLine[ci] === "*" && origLine[ci + 1] === "/") { inBlockComment = false; ci++; }
        } else if (origLine[ci] === "/" && origLine[ci + 1] === "*") {
          inBlockComment = true; ci++;
        } else if (origLine[ci] === "/" && origLine[ci + 1] === "/" && (ci === 0 || origLine[ci - 1] !== ":")) {
          break;
        } else {
          line += origLine[ci];
        }
      }
      if (ignoreThis || !line.trim()) return;

      for (const hit of line.matchAll(varRe)) {
        const vn = hit[1];
        const entry = m.css_vars?.[vn];
        if (entry) {
          usedTokens.add(entry.path);
          if (entry.deprecated != null) {
            findings.push({ rule: "deprecated-css-var", file, line: ln, column: (hit.index ?? 0) + 1, raw_value: vn, suggestion: entry.path, fingerprint: file + ":" + ln + ":dep:" + vn });
          }
        } else if (prefixNorm && vn.startsWith(prefixNorm)) {
          findings.push({ rule: "unknown-css-var", file, line: ln, column: (hit.index ?? 0) + 1, raw_value: vn, suggestion: null, fingerprint: file + ":" + ln + ":var:" + vn });
        }
      }
      for (const hit of line.matchAll(colorRe)) {
        const raw = hit[0];
        if (allowColors.has(raw.toLowerCase())) continue;
        const sug = findClosestColor(raw);
        findings.push({ rule: "raw-color", file, line: ln, column: (hit.index ?? 0) + 1, raw_value: raw, suggestion: sug, fingerprint: file + ":" + ln + ":color:" + raw.toLowerCase() });
      }
      for (const hit of line.matchAll(fsCssRe)) {
        const raw = hit[1] + hit[2];
        if (allowFs.has(raw.toLowerCase())) continue;
        const px = hit[2].toLowerCase() === "rem" ? Number(hit[1]) * remBase : Number(hit[1]);
        findings.push({ rule: "raw-font-size", file, line: ln, column: (hit.index ?? 0) + 1, raw_value: raw, suggestion: findClosestNum(px, m.font_sizes, "px"), fingerprint: file + ":" + ln + ":fs:" + raw.toLowerCase() });
      }
      for (const hit of line.matchAll(fsJsRe)) {
        const raw = hit[1];
        if (allowFs.has(raw) || allowFs.has(raw + "px")) continue;
        findings.push({ rule: "raw-font-size", file, line: ln, column: (hit.index ?? 0) + 1, raw_value: raw, suggestion: findClosestNum(Number(raw), m.font_sizes, "px"), fingerprint: file + ":" + ln + ":fs:" + raw });
      }
      for (const hit of line.matchAll(zCssRe)) {
        const zv = Number(hit[1]);
        if (!allowZ.has(zv)) {
          findings.push({ rule: "raw-z-index", file, line: ln, column: (hit.index ?? 0) + 1, raw_value: hit[1], suggestion: findClosestNum(zv, m.z_indices, "value"), fingerprint: file + ":" + ln + ":z:" + hit[1] });
        }
      }
      for (const hit of line.matchAll(zJsRe)) {
        const zv = Number(hit[1]);
        if (!allowZ.has(zv)) {
          findings.push({ rule: "raw-z-index", file, line: ln, column: (hit.index ?? 0) + 1, raw_value: hit[1], suggestion: findClosestNum(zv, m.z_indices, "value"), fingerprint: file + ":" + ln + ":z:" + hit[1] });
        }
      }
    });
  }
  const baseSet = new Set(opts.baseline?.entries ?? []);
  const filtered = findings.filter((f) => !baseSet.has(f.fingerprint));
  const suppressed = findings.length - filtered.length;
  const unused_tokens = Object.keys(m.tokens ?? {}).filter((p) => !usedTokens.has(p)).sort();
  return JSON.stringify({
    ok: filtered.length === 0,
    report: { ok: filtered.length === 0, files_scanned: filesScanned, findings: filtered, suppressed_by_baseline: suppressed, unused_tokens },
    manifest: m,
    diagnostics: manRes.diagnostics ?? [],
  });
}

export function renderDiffMarkdown(baseLabel, headLabel, diffJson) {
  const d = typeof diffJson === "string" ? JSON.parse(diffJson) : diffJson;
  const bump = String(d?.suggested_bump ?? "none").toUpperCase();
  const s = d?.summary ?? {};
  return "### Kento Design Token Diff (" + baseLabel + " -> " + headLabel + ")\\n\\n- **Suggested bump:** " + bump + "\\n- **Summary:** +" + (s.added ?? 0) + " added, -" + (s.removed ?? 0) + " removed, ~" + (s.value_changed ?? s.modified ?? 0) + " changed\\n";
}

export function renderTestMarkdown(reportJson) {
  const r = typeof reportJson === "string" ? JSON.parse(reportJson) : reportJson;
  const cases = r?.cases ?? r?.results ?? [];
  const ok = r?.ok !== false && (r?.failed ?? 0) === 0;
  const badge = ok ? "✅ **PASSED**" : "❌ **FAILED**";
  const rows = cases.map((c) => "| " + (c.passed ? "PASS" : "FAIL") + " | " + (c.context ?? "default") + " | " + c.name + " | " + (c.detail ?? "") + " |").join("\\n");
  return "### Kento Token Assertions — " + badge + "\\n\\n- **Passed:** " + (r?.passed ?? 0) + "/" + (r?.total ?? cases.length) + "\\n\\n| Status | Context | Test | Detail |\\n| --- | --- | --- | --- |\\n" + rows + "\\n";
}

export function renderLintMarkdown(diagsJson) {
  const diags = typeof diagsJson === "string" ? JSON.parse(diagsJson) : diagsJson;
  if (!Array.isArray(diags) || diags.length === 0) {
    return "### Kento Lint Report\\n\\n- **Status:** CLEAN (0 findings)\\n";
  }
  const rows = diags.map((d) => "| " + d.severity + " | " + d.code + " | " + d.message + " |").join("\\n");
  return "### Kento Lint Report\\n\\n| Severity | Code | Message |\\n| --- | --- | --- |\\n" + rows + "\\n";
}

export function renderAuditText(reportJson) {
  const r = typeof reportJson === "string" ? JSON.parse(reportJson) : reportJson;
  const findings = r?.findings ?? [];
  const header = findings.length > 0 ? "Audit failed (" + findings.length + " findings)\\n" : "Audit passed (0 findings)\\n";
  return header + findings.map((f) => f.file + ":" + f.line + ": " + (f.rule ?? "audit") + " " + f.raw_value + (f.suggestion ? " -> use {" + f.suggestion + "}" : "")).join("\\n") + "\\n";
}

export function renderAuditMarkdown(reportJson) {
  const r = typeof reportJson === "string" ? JSON.parse(reportJson) : reportJson;
  const findings = r?.findings ?? [];
  const bt = String.fromCharCode(96);
  const rows = findings.map((f) => "| " + bt + f.file + bt + " | " + f.line + " | " + bt + f.raw_value + bt + " | " + (f.suggestion ? bt + "{" + f.suggestion + "}" + bt : "—") + " |").join("\\n");
  return "### Kento Codebase Token Audit\\n\\n- **Findings:** " + findings.length + "\\n\\n| File | Line | Value | Suggestion |\\n| --- | --- | --- | --- |\\n" + rows + "\\n";
}

export function renderAuditSarif(reportJson) {
  const r = typeof reportJson === "string" ? JSON.parse(reportJson) : reportJson;
  const findings = r?.findings ?? [];
  return JSON.stringify({
    $schema: "https://json.schemastore.org/sarif-2.1.0.json",
    version: "2.1.0",
    runs: [{
      tool: { driver: { name: "kento", version: "0.6.0-blood", rules: [{ id: "KENTO-AUDIT", shortDescription: { text: "Design token audit finding" } }] } },
      results: findings.map((f) => ({
        ruleId: f.rule ? "KENTO-" + f.rule.toUpperCase() : "KENTO-AUDIT",
        level: "warning",
        message: { text: "Audit finding " + f.raw_value + (f.suggestion ? "; use {" + f.suggestion + "}" : "") },
        locations: [{ physicalLocation: { artifactLocation: { uri: f.file }, region: { startLine: f.line } } }],
      })),
    }],
  }, null, 2);
}
`;

writeFileSync(glueOut, glueSource, "utf8");
const sizeKb = (statSync(wasmOut).size / 1024).toFixed(1);
console.log(`Pure-Blood WASM bundle ready at ${outDir} (kento_wasm_bg.wasm = ${sizeKb} KiB, 0 host imports)`);
