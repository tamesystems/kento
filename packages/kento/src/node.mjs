import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, posix, relative, resolve, sep } from "node:path";
import {
  auditProject,
  buildProject,
  checkBuildProject,
  exportAuditManifest,
  initFromBytes,
} from "./index.mjs";

const wasmUrl = new URL("../dist/wasm/kento_wasm_bg.wasm", import.meta.url);
initFromBytes(readFileSync(wasmUrl));

export * from "./index.mjs";

const SKIP_DIRS = new Set([
  "dist",
  "node_modules",
  ".git",
  "target",
  "build",
  ".next",
  ".turbo",
  "coverage",
]);

function normalizeRel(baseDir, absPath) {
  return relative(baseDir, absPath).split(sep).join(posix.sep);
}

/** Recursively collects `.json` files under `baseDir` (ignoring `dist`, `node_modules`, `.git`, `target`). */
export function collectJsonFiles(baseDir) {
  const files = {};
  function walk(dir) {
    for (const entry of readdirSync(dir)) {
      if (SKIP_DIRS.has(entry) || entry.startsWith(".")) continue;
      const full = resolve(dir, entry);
      let st;
      try {
        st = statSync(full);
      } catch {
        continue;
      }
      if (st.isDirectory()) {
        walk(full);
      } else if (entry.endsWith(".json")) {
        files[normalizeRel(baseDir, full)] = readFileSync(full, "utf8");
      }
    }
  }
  walk(baseDir);
  return files;
}

function buildDefaultManifestToml(projectName, resolverRel, sourcesRel) {
  const sourceLine = resolverRel
    ? `resolver = ${JSON.stringify(resolverRel)}`
    : `sources = [${sourcesRel.map((s) => JSON.stringify(s)).join(", ")}]`;
  return `[project]
name = ${JSON.stringify(projectName)}
spec = "2025.10"
${sourceLine}

[targets.css]
plugin = "css"
output = "dist/css/tokens.css"
preserve_references = true
contexts = true

[targets.typescript]
plugin = "typescript"
output = "dist/typescript/tokens.ts"

[targets.json]
plugin = "json"
output = "dist/json/tokens.resolved.json"

[validation]
strict = true
`;
}

function discoverProjectOnDisk(baseDir) {
  const defaultManifest = resolve(baseDir, "kento.toml");
  if (existsSync(defaultManifest)) {
    return {
      manifestToml: readFileSync(defaultManifest, "utf8"),
      files: collectJsonFiles(baseDir),
      baseDir,
    };
  }

  const files = collectJsonFiles(baseDir);
  const allKeys = Object.keys(files).sort();
  const preferredResolvers = [
    "system.resolver.json",
    "tokens.resolver.json",
    "design-system.resolver.json",
    "tokens/system.resolver.json",
    "tokens/tokens.resolver.json",
  ];
  const resolverRel =
    preferredResolvers.find((p) => Object.hasOwn(files, p)) ??
    allKeys.find(
      (k) =>
        k.endsWith(".resolver.json") &&
        (!k.includes("/") || k.startsWith("tokens/")),
    );

  const projectName = baseDir.split(sep).filter(Boolean).pop() ?? "design-system";

  if (resolverRel) {
    return {
      manifestToml: buildDefaultManifestToml(projectName, resolverRel, []),
      files,
      baseDir,
    };
  }

  const tokenSources = allKeys.filter(
    (k) =>
      k.endsWith(".tokens.json") ||
      k === "tokens.json" ||
      k.endsWith("/tokens.json"),
  );
  if (tokenSources.length > 0) {
    return {
      manifestToml: buildDefaultManifestToml(projectName, null, tokenSources),
      files,
      baseDir,
    };
  }

  throw new Error(
    `no kento.toml, *.resolver.json, or *.tokens.json found in '${baseDir}'; run 'kento init' or pass '--manifest <path>'`,
  );
}

/**
 * Loads a Kento project from disk (`kento.toml`, directory, `.resolver.json`, or `.tokens.json`),
 * auto-discovering in `process.cwd()` when `manifestPath` is omitted.
 *
 * @param {string | null | undefined} [manifestPath]
 */
export function loadProjectFromDisk(manifestPath) {
  if (!manifestPath) {
    return discoverProjectOnDisk(process.cwd());
  }

  const absManifest = resolve(manifestPath);
  if (!existsSync(absManifest)) {
    throw new Error(`Manifest file not found: '${manifestPath}'`);
  }

  if (statSync(absManifest).isDirectory()) {
    return discoverProjectOnDisk(absManifest);
  }

  const baseDir = dirname(absManifest);

  if (absManifest.endsWith(".toml")) {
    return {
      manifestToml: readFileSync(absManifest, "utf8"),
      files: collectJsonFiles(baseDir),
      baseDir,
    };
  }

  if (absManifest.endsWith(".resolver.json")) {
    const rel = normalizeRel(baseDir, absManifest);
    const projectName = baseDir.split(sep).filter(Boolean).pop() ?? "design-system";
    return {
      manifestToml: buildDefaultManifestToml(projectName, rel, []),
      files: collectJsonFiles(baseDir),
      baseDir,
    };
  }

  const rel = normalizeRel(baseDir, absManifest);
  const projectName = baseDir.split(sep).filter(Boolean).pop() ?? "design-system";
  return {
    manifestToml: buildDefaultManifestToml(projectName, null, [rel]),
    files: { [rel]: readFileSync(absManifest, "utf8") },
    baseDir,
  };
}

/**
 * Built-in CI drift gate (`checkBuild`): compares what `kento build` would emit against
 * existing files on disk without mutating them.
 *
 * Accepts either:
 * - `checkBuild(manifestPath?, { contexts? })`
 * - `checkBuild({ manifest?, cwd?, contexts? })`
 *
 * @param {string | { manifest?: string, cwd?: string, contexts?: Record<string, string> }} [manifestOrOptions]
 * @param {{ contexts?: Record<string, string> }} [maybeOptions]
 */
export function checkBuild(manifestOrOptions, maybeOptions) {
  let manifestPath = null;
  let contexts = {};
  if (typeof manifestOrOptions === "string") {
    manifestPath = manifestOrOptions;
    contexts = maybeOptions?.contexts ?? {};
  } else if (manifestOrOptions && typeof manifestOrOptions === "object") {
    manifestPath = manifestOrOptions.manifest ?? manifestOrOptions.cwd ?? null;
    contexts = manifestOrOptions.contexts ?? {};
  }

  const { manifestToml, files, baseDir } = loadProjectFromDisk(manifestPath);
  const built = buildProject(manifestToml, files, contexts);
  if (!built.ok) {
    return {
      ok: false,
      checked: 0,
      up_to_date: 0,
      stale: 0,
      missing: 0,
      files: [],
      diagnostics: built.diagnostics,
    };
  }

  const existingOutputs = {};
  for (const file of built.files) {
    const absOut = resolve(baseDir, file.path);
    if (existsSync(absOut)) {
      existingOutputs[file.path] = readFileSync(absOut, "utf8");
    }
  }

  const res = checkBuildProject(manifestToml, files, existingOutputs, contexts);
  if (!res.report) {
    return {
      ok: false,
      checked: 0,
      up_to_date: 0,
      stale: 0,
      missing: 0,
      files: [],
      diagnostics: res.diagnostics,
    };
  }
  return {
    ...res.report,
    diagnostics: res.diagnostics,
  };
}

/**
 * Loads and returns the resolved `AuditManifest` for a project on disk.
 *
 * @param {string | null | undefined} [manifestPath]
 * @param {Record<string, string>} [contexts]
 */
export function loadAuditManifest(manifestPath, contexts = {}) {
  const { manifestToml, files, baseDir } = loadProjectFromDisk(manifestPath);
  const res = exportAuditManifest(manifestToml, files, contexts);
  if (!res.ok || !res.manifest) {
    throw new Error(res.error ?? "Failed to build Kento audit manifest");
  }
  return { manifest: res.manifest, baseDir, manifestToml, files };
}

function expandBraces(pattern) {
  const open = pattern.indexOf("{");
  if (open === -1) return [pattern];
  const close = pattern.indexOf("}", open + 1);
  if (close === -1) return [pattern];
  const prefix = pattern.slice(0, open);
  const suffix = pattern.slice(close + 1);
  const out = [];
  for (const part of pattern.slice(open + 1, close).split(",")) {
    out.push(...expandBraces(`${prefix}${part}${suffix}`));
  }
  return out;
}

function globToRegExp(glob) {
  const norm = glob.replace(/^\.\//, "").replace(/\\/g, "/");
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
    } else if ("\\^$.|+()[]{}".includes(ch)) {
      re += `\\${ch}`;
    } else {
      re += ch;
    }
  }
  re += "$";
  return new RegExp(re);
}

function collectSourceFiles(baseDir, includeGlobs) {
  const regexes = includeGlobs.flatMap(expandBraces).map(globToRegExp);
  const sources = {};

  function walk(dir) {
    for (const entry of readdirSync(dir)) {
      if (SKIP_DIRS.has(entry) || entry.startsWith(".")) continue;
      const full = resolve(dir, entry);
      let st;
      try {
        st = statSync(full);
      } catch {
        continue;
      }
      if (st.isDirectory()) {
        walk(full);
      } else {
        const rel = normalizeRel(baseDir, full);
        if (regexes.length === 0 || regexes.some((r) => r.test(rel))) {
          sources[rel] = readFileSync(full, "utf8");
        }
      }
    }
  }

  walk(baseDir);
  return sources;
}

/**
 * Audits application source files on disk against a Kento project's resolved token graph.
 *
 * @param {{ manifest?: string, cwd?: string, contexts?: Record<string, string>, include?: string[], reportUnused?: boolean, baseline?: string | { version: number, entries: string[] }, writeBaseline?: string }} [options]
 */
export function auditDirectory(options = {}) {
  const manifestPath = options.manifest ?? options.cwd ?? null;
  const contexts = options.contexts ?? {};
  const { manifest, baseDir, manifestToml, files } = loadAuditManifest(
    manifestPath,
    contexts,
  );

  const includeGlobs =
    options.include && options.include.length > 0
      ? options.include
      : manifest.config.include;
  const sourceFiles = collectSourceFiles(baseDir, includeGlobs);

  let baselineObj = null;
  if (!options.writeBaseline) {
    if (options.baseline && typeof options.baseline === "object") {
      baselineObj = options.baseline;
    } else {
      const baselineFile =
        typeof options.baseline === "string"
          ? resolve(options.baseline)
          : manifest.config.baseline
            ? resolve(baseDir, manifest.config.baseline)
            : null;
      if (baselineFile && existsSync(baselineFile)) {
        baselineObj = JSON.parse(readFileSync(baselineFile, "utf8"));
      } else if (typeof options.baseline === "string") {
        throw new Error(`Audit baseline not found: '${options.baseline}'`);
      }
    }
  }

  const res = auditProject(manifestToml, files, sourceFiles, {
    contexts,
    reportUnused: Boolean(options.reportUnused),
    baseline: baselineObj,
  });

  if (options.writeBaseline && res.report) {
    const dest = resolve(options.writeBaseline);
    mkdirSync(dirname(dest), { recursive: true });
    const baselineDoc = {
      version: 1,
      entries: [...new Set(res.report.findings.map((f) => f.fingerprint))].sort(),
    };
    writeFileSync(dest, `${JSON.stringify(baselineDoc, null, 2)}\n`);
    return { ...res, baselineWritten: dest, baselineCount: baselineDoc.entries.length };
  }

  return res;
}
