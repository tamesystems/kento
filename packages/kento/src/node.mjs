import {
  closeSync,
  constants,
  existsSync,
  fchmodSync,
  fstatSync,
  lstatSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  realpathSync,
  renameSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, posix, relative, resolve, sep } from "node:path";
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
function hasTerminalDirSyntax(p) {
  return !p || p === "." || p === ".." || p.endsWith("/") || p.endsWith("/.") || p.endsWith("/..");
}

function resolvePreservingSymlinks(baseDir, relPath) {
  const norm = String(relPath).replace(/\\/g, "/");
  if (hasTerminalDirSyntax(norm)) {
    const err = new Error(`ENOTDIR: output path '${relPath}' names a directory`);
    err.code = "ENOTDIR";
    throw err;
  }
  let cur = resolve(baseDir);
  const segs = norm.split("/");
  if (segs[0] === "") {
    cur = "/";
    segs.shift();
  }
  for (const seg of segs) {
    if (!seg || seg === ".") continue;
    if (seg === "..") {
      // Fail closed on ENOENT, ELOOP, ENOTDIR, and EACCES when traversing `..`
      statSync(cur);
      cur = realpathSync.native(cur);
      const st = statSync(cur);
      if (!st.isDirectory()) {
        const err = new Error(`ENOTDIR: not a directory, traverse '${cur}'`);
        err.code = "ENOTDIR";
        throw err;
      }
      // Verify directory search (+x) permission by asking the kernel to stat `cur/..` literally.
      statSync(`${cur}/..`);
      cur = dirname(cur);
    } else {
      cur = resolve(cur, seg);
    }
  }
  // If the final path is an existing symlink (e.g. `out/link -> ../real/a`), resolve it to its
  // real destination so transactional rename updates the target without destroying the symlink.
  let lst = null;
  try {
    lst = lstatSync(cur);
  } catch (err) {
    if (err && err.code !== "ENOENT") throw err;
  }
  if (lst && lst.isSymbolicLink()) {
    const rawTarget = readlinkSync(cur);
    if (hasTerminalDirSyntax(rawTarget.replace(/\\/g, "/"))) {
      const err = new Error(`ENOTDIR: output symlink '${relPath}' targets directory path '${rawTarget}'`);
      err.code = "ENOTDIR";
      throw err;
    }
    try {
      // Validate the full symlink chain through kernel stat(2) first (macOS realpath(3) can ignore trailing '/' on chained symlinks)
      statSync(cur);
      cur = realpathSync.native(cur);
    } catch (err) {
      if (err && err.code === "ENOENT") {
        throw new Error(
          `output '${cur}' is a dangling symbolic link; it was left untouched`,
        );
      }
      throw err;
    }
  }
  return cur;
}

function findFreeSiblingPath(targetPath, prefix, idx) {
  const dir = dirname(targetPath);
  const name = basename(targetPath);
  for (let attempt = 0; attempt < 64; attempt++) {
    const cand = resolve(
      dir,
      attempt === 0 ? `${prefix}-${idx}-${name}` : `${prefix}-${idx}-${attempt}-${name}`,
    );
    try {
      lstatSync(cand);
    } catch (err) {
      if (err && err.code === "ENOENT") return cand;
    }
  }
  return null;
}

export function writeOutputs(baseDir, files) {
  const identity = (st) => `${st.dev}:${st.ino}`;
  const outputs = [];
  const tmpPaths = [];
  const movedOriginals = [];
  const committedNew = [];
  let committed = false;
  try {
    const seen = new Map();
    const collisions = [];
    // Phase 0/1: Resolve paths fail-closed, validate existing files (O_WRONLY without O_TRUNC + reversible rename
    // check), reserve new files with O_CREAT|O_EXCL, and verify unique (dev, ino) identities across all outputs.
    const resolvedItems = [];
    for (let i = 0; i < files.length; i++) {
      const file = files[i];
      const path = resolvePreservingSymlinks(baseDir, file.path);
      let existing = null;
      try {
        existing = statSync(path, { bigint: true });
      } catch (err) {
        if (err.code !== "ENOENT") throw err;
      }
      if (existing) {
        if (!existing.isFile()) {
          throw new Error(`output '${path}' exists and is not a regular file`);
        }
        const fd = openSync(path, constants.O_WRONLY); // no O_TRUNC; write access only
        const st = fstatSync(fd, { bigint: true });
        closeSync(fd);
        const origMode = Number(st.mode) & 0o777;
        const id = identity(st);
        const first = seen.get(id);
        if (first === undefined) {
          seen.set(id, path);
        } else {
          collisions.push(
            first === path
              ? `output file '${path}' is written twice`
              : `output files '${first}' and '${path}' are one file on disk`,
          );
        }
        resolvedItems.push({ path, contents: file.contents, existing: true, id, origMode });
      } else {
        resolvedItems.push({ path, contents: file.contents, existing: false, id: null, origMode: null });
      }
    }
    if (collisions.length) {
      throw new Error(
        `${collisions.length} output collision(s); no files were written:\n` +
          collisions.map((c) => `  - ${c}; the second write would replace the first.`).join("\n"),
      );
    }

    // Verify existing files can be replaced cleanly BEFORE creating any placeholders or staging files.
    for (let i = 0; i < resolvedItems.length; i++) {
      const item = resolvedItems[i];
      if (!item.existing) continue;
      const testBak = findFreeSiblingPath(item.path, ".kento-bak", i);
      if (!testBak) {
        throw new Error(`failed to allocate backup path for '${item.path}'; no files were written`);
      }
      renameSync(item.path, testBak);
      renameSync(testBak, item.path);
    }

    // Reserve new placeholders exclusively (catches case-insensitive / symlink collisions among new files).
    for (const item of resolvedItems) {
      if (item.existing) {
        outputs.push({ path: item.path, created: false, id: item.id, origMode: item.origMode, contents: item.contents });
        continue;
      }
      mkdirSync(dirname(item.path), { recursive: true });
      let fd;
      try {
        fd = openSync(item.path, "wx");
      } catch (err) {
        if (err.code !== "EEXIST") throw err;
        // Could be a case-folded alias to an already-seen file!
        let st;
        try {
          st = statSync(item.path, { bigint: true });
        } catch {
          throw new Error(
            `output '${item.path}' is a dangling symbolic link, or appeared while the outputs were being checked; it was left untouched`,
          );
        }
        const first = seen.get(identity(st));
        if (first !== undefined) {
          throw new Error(
            `1 output collision(s); no files were written:\n  - output files '${first}' and '${item.path}' are one file on disk; the second write would replace the first.`,
          );
        }
        throw new Error(
          `output '${item.path}' appeared while the outputs were being checked; it was left untouched`,
        );
      }
      const id = identity(fstatSync(fd, { bigint: true }));
      closeSync(fd);
      const output = { path: item.path, created: true, id, origMode: null, contents: item.contents };
      outputs.push(output);
      const first = seen.get(id);
      if (first === undefined) {
        seen.set(id, item.path);
      } else {
        collisions.push(
          first === item.path
            ? `output file '${item.path}' is written twice`
            : `output files '${first}' and '${item.path}' are one file on disk`,
        );
      }
    }
    if (collisions.length) {
      throw new Error(
        `${collisions.length} output collision(s); no files were written:\n` +
          collisions.map((c) => `  - ${c}; the second write would replace the first.`).join("\n"),
      );
    }

    // Phase 2: Write ALL complete contents to collision-free O_CREAT|O_EXCL sibling staging files
    // so mid-build write errors (e.g. RLIMIT_FSIZE / EFBIG / ENOSPC) never touch any destination!
    for (let i = 0; i < outputs.length; i++) {
      const output = outputs[i];
      const dir = dirname(output.path);
      const name = basename(output.path);
      let tmpFd = -1;
      let tmpPath = null;
      for (let attempt = 0; attempt < 64; attempt++) {
        const cand = resolve(
          dir,
          attempt === 0 ? `.kento-stage-${i}-${name}` : `.kento-stage-${i}-${attempt}-${name}`,
        );
        try {
          tmpFd = openSync(cand, "wx", output.origMode !== null ? (output.origMode | 0o200) : 0o666);
          tmpPath = cand;
          break;
        } catch (err) {
          if (err && err.code === "EEXIST") continue;
          throw err;
        }
      }
      if (tmpPath === null) {
        throw new Error(`failed to allocate staging file for '${output.path}'; no destination files were modified`);
      }
      tmpPaths.push(tmpPath);
      try {
        if (output.origMode !== null) {
          fchmodSync(tmpFd, output.origMode | 0o200);
        }
        writeFileSync(tmpFd, output.contents);
        if (output.origMode !== null) {
          fchmodSync(tmpFd, output.origMode);
        }
      } finally {
        closeSync(tmpFd);
      }
    }

    // Phase 3A: Move pre-existing destinations aside to collision-free sibling backups.
    for (let i = 0; i < outputs.length; i++) {
      const output = outputs[i];
      if (output.created) continue;
      const bakPath = findFreeSiblingPath(output.path, ".kento-bak", i);
      if (!bakPath) {
        throw new Error(`failed to allocate backup path for '${output.path}'`);
      }
      renameSync(output.path, bakPath);
      movedOriginals.push({ bakPath, origPath: output.path });
    }

    // Phase 3B: Atomically rename staged files into place.
    for (let i = 0; i < outputs.length; i++) {
      renameSync(tmpPaths[i], outputs[i].path);
      committedNew.push(outputs[i].path);
    }
    committed = true;

    // Phase 3C: Remove backup files after full commit.
    for (const { bakPath } of movedOriginals) {
      try {
        unlinkSync(bakPath);
      } catch {
        // best-effort backup cleanup after successful commit
      }
    }
    return outputs.map((o) => o.path);
  } catch (err) {
    if (!committed) {
      for (let i = committedNew.length - 1; i >= 0; i--) {
        try {
          unlinkSync(committedNew[i]);
        } catch (cleanupErr) {
          err.message += `\nnote: could not remove committed file '${committedNew[i]}': ${cleanupErr.message}`;
        }
      }
      for (let i = movedOriginals.length - 1; i >= 0; i--) {
        const { bakPath, origPath } = movedOriginals[i];
        try {
          renameSync(bakPath, origPath);
        } catch (restoreErr) {
          err.message += `\nnote: could not restore '${origPath}' from '${bakPath}': ${restoreErr.message}`;
        }
      }
      for (let i = tmpPaths.length - 1; i >= 0; i--) {
        try {
          unlinkSync(tmpPaths[i]);
        } catch (cleanupErr) {
          if (cleanupErr && cleanupErr.code !== "ENOENT") {
            err.message += `\nnote: could not remove staging file '${tmpPaths[i]}': ${cleanupErr.message}`;
          }
        }
      }
      for (const output of outputs) {
        if (!output.created) continue;
        let why = null;
        try {
          const entry = lstatSync(output.path, { bigint: true });
          const ours = entry.isFile() && identity(entry) === output.id && entry.size === 0n;
          if (ours) unlinkSync(output.path);
          else why = "it changed after it was created";
        } catch (cleanupErr) {
          if (cleanupErr && cleanupErr.code !== "ENOENT") why = cleanupErr.message;
        }
        if (why) err.message += `\nnote: the placeholder '${output.path}' was left in place: ${why}`;
      }
    }
    throw err;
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
    let absOut;
    try {
      absOut = resolvePreservingSymlinks(baseDir, file.path);
    } catch (err) {
      problems.push(`output '${file.path}' could not be resolved: ${err.message}`);
      continue;
    }
    let st;
    try {
      st = statSync(absOut, { bigint: true });
    } catch (err) {
      if (err && err.code !== "ENOENT") {
        problems.push(`output '${file.path}' could not be accessed: ${err.message}`);
      }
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
