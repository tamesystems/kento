import {
  closeSync,
  constants,
  existsSync,
  fstatSync,
  ftruncateSync,
  lstatSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  realpathSync,
  statSync,
  unlinkSync,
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
      } else if (entry.endsWith(".json") && st.isFile()) {
        // Regular files only: reading a FIFO named `*.json` would block forever.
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
 * Writes build outputs (`{ path, contents }`, paths relative to `baseDir`) to disk.
 *
 * Two paths can name one file through symlinks, case folding, Unicode normalization or hard
 * links, and only the filesystem knows. Before any contents are written, every missing output
 * is created empty and exclusively, every existing one must be a regular file and is opened
 * without truncating, and the device/inode pairs of the open descriptors are compared: a
 * repeat throws. Contents are written through those descriptors. When the write is refused, a
 * placeholder is removed only if this call created it, it is still empty and its path still
 * names it; any other is left and named in the error. Created directories stay.
 *
 * @param {string} baseDir
 * @param {{ path: string, contents: string }[]} files
 * @returns {string[]} the absolute paths written
 */
function resolvePreservingSymlinks(baseDir, relPath) {
  let cur = resolve(baseDir);
  const segs = String(relPath).replace(/\\/g, "/").split("/");
  if (segs[0] === "") {
    cur = "/";
    segs.shift();
  }
  for (const seg of segs) {
    if (!seg || seg === ".") continue;
    if (seg === "..") {
      try {
        cur = realpathSync(cur);
      } catch (err) {
        if (err && err.code !== "ENOENT") throw err;
        // non-existent prefix; keep lexical path
      }
      cur = dirname(cur);
    } else {
      cur = resolve(cur, seg);
    }
  }
  return cur;
}

export function writeOutputs(baseDir, files) {
  const identity = (st) => `${st.dev}:${st.ino}`;
  const outputs = [];
  let written = 0;
  try {
    const seen = new Map();
    const collisions = [];
    for (const file of files) {
      const path = resolvePreservingSymlinks(baseDir, file.path);
      mkdirSync(dirname(path), { recursive: true });
      let existing = null;
      try {
        existing = statSync(path);
      } catch (err) {
        if (err.code !== "ENOENT") throw err;
      }
      let fd;
      if (existing) {
        // Checked before opening: opening a FIFO blocks.
        if (!existing.isFile()) {
          throw new Error(`output '${path}' exists and is not a regular file`);
        }
        fd = openSync(path, constants.O_WRONLY); // no O_TRUNC; write access only
      } else {
        try {
          fd = openSync(path, "wx");
        } catch (err) {
          if (err.code !== "EEXIST") throw err;
          throw new Error(
            `output '${path}' is a dangling symbolic link, or appeared while the outputs were being checked; it was left untouched`,
          );
        }
      }
      const output = { path, fd, created: !existing, contents: file.contents };
      outputs.push(output);
      output.id = identity(fstatSync(fd, { bigint: true }));
      const first = seen.get(output.id);
      if (first === undefined) {
        seen.set(output.id, path);
      } else {
        collisions.push(
          first === path
            ? `output file '${path}' is written twice`
            : `output files '${first}' and '${path}' are one file on disk`,
        );
      }
    }
    if (collisions.length) {
      throw new Error(
        `${collisions.length} output collision(s); no files were written:\n` +
          collisions.map((c) => `  - ${c}; the second write would replace the first.`).join("\n"),
      );
    }
    for (const output of outputs) {
      ftruncateSync(output.fd, 0);
      writeFileSync(output.fd, output.contents);
      written += 1;
    }
    return outputs.map((o) => o.path);
  } catch (err) {
    for (const output of outputs.slice(written)) {
      if (!output.created) continue;
      let why = null;
      try {
        const ours =
          output.id !== undefined &&
          (() => {
            // Inspect the entry itself: a symlink that replaced the placeholder is never ours.
            const entry = lstatSync(output.path, { bigint: true });
            return entry.isFile() && identity(entry) === output.id;
          })() &&
          fstatSync(output.fd).size === 0;
        if (ours) unlinkSync(output.path);
        else why = "it changed after it was created";
      } catch (cleanupErr) {
        why = cleanupErr.message;
      }
      if (why) err.message += `\nnote: the placeholder '${output.path}' was left in place: ${why}`;
    }
    throw err;
  } finally {
    for (const output of outputs) {
      try {
        closeSync(output.fd);
      } catch {
        // Nothing more can be done for a descriptor that will not close.
      }
    }
  }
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

  // Read-only, like the native `build --check`: an existing output must be a regular file
  // (reading a FIFO would block), and two outputs that already exist must not be one file on
  // disk (case folding, links), which a later `build` would refuse to write.
  const existingOutputs = {};
  const seen = new Map();
  const problems = [];
  for (const file of built.files) {
    const absOut = resolvePreservingSymlinks(baseDir, file.path);
    let st;
    try {
      st = statSync(absOut, { bigint: true });
    } catch {
      continue;
    }
    if (!st.isFile()) {
      problems.push(`output '${file.path}' exists and is not a regular file; it was not read`);
      continue;
    }
    const id = `${st.dev}:${st.ino}`;
    const first = seen.get(id);
    if (first !== undefined && first !== file.path) {
      problems.push(
        `output files '${first}' and '${file.path}' are one file on disk; the second write would replace the first`,
      );
    } else {
      seen.set(id, file.path);
    }
    existingOutputs[file.path] = readFileSync(absOut, "utf8");
  }
  if (problems.length) {
    return {
      ok: false,
      checked: 0,
      up_to_date: 0,
      stale: 0,
      missing: 0,
      files: [],
      diagnostics: [
        ...(built.diagnostics ?? []),
        ...problems.map((message) => ({
          severity: "error",
          code: "InvalidResolver",
          message,
          token_path: null,
          source: null,
        })),
      ],
    };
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
