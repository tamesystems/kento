#!/usr/bin/env node
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, posix, relative, resolve, sep } from "node:path";
import {
  buildProject,
  checkProject,
  diffProjects,
  exportFigma,
  exportTokensStudio,
  formatDocument,
  importCss,
  importFigma,
  importStyleDictionary,
  importTokensStudio,
  inspectProjectToken,
  lintProject,
  renderDiffMarkdown,
  renderLintMarkdown,
  renderTestMarkdown,
  resolveProject,
  testProject,
} from "../src/node.mjs";

const USAGE = `kento (WASM CLI) — The specification-first design token toolchain (DTCG 2025.10)

Usage:
  kento init [--name <name>]
  kento check [--manifest <kento.toml>] [-c key=value ...] [--format text|json]
  kento resolve [--manifest <kento.toml>] [-c key=value ...] [-o <file>]
  kento build [--manifest <kento.toml>] [-c key=value ...]
  kento inspect <token> [--manifest <kento.toml>] [-c key=value ...] [--format text|json]
  kento diff <base> <head> [-c key=value ...] [--base-context k=v] [--head-context k=v] [--fail-on-breaking] [--format text|json|markdown]
  kento lint [--manifest <kento.toml>] [-c key=value ...] [--deny-warnings] [--format text|json|markdown]
  kento test [--manifest <kento.toml>] [-c key=value ...] [--format text|json|markdown]
  kento import <figma|tokens-studio> <input.json> [--out <dir>]
  kento export <figma|tokens-studio> [--manifest <kento.toml>] [-c key=value ...] [-o <file>]
  kento format [--manifest <kento.toml>] [--check]
`;

function parseArgs(argv) {
  const positionals = [];
  const flags = {
    manifest: null,
    format: "text",
    name: "design-system",
    output: null,
    check: false,
    denyWarnings: false,
    failOnBreaking: false,
    contexts: [],
    baseContexts: [],
    headContexts: [],
    help: false,
    version: false,
  };

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "-h" || arg === "--help") {
      flags.help = true;
    } else if (arg === "-V" || arg === "--version") {
      flags.version = true;
    } else if (arg === "-m" || arg === "--manifest") {
      flags.manifest = argv[++i];
    } else if (arg === "-f" || arg === "--format") {
      flags.format = argv[++i];
    } else if (arg === "-o" || arg === "--output" || arg === "--out") {
      flags.output = argv[++i];
    } else if (arg === "--name") {
      flags.name = argv[++i];
    } else if (arg === "-c" || arg === "--context") {
      flags.contexts.push(argv[++i]);
    } else if (arg === "--base-context") {
      flags.baseContexts.push(argv[++i]);
    } else if (arg === "--head-context") {
      flags.headContexts.push(argv[++i]);
    } else if (arg === "--check") {
      flags.check = true;
    } else if (arg === "--deny-warnings") {
      flags.denyWarnings = true;
    } else if (arg === "--fail-on-breaking") {
      flags.failOnBreaking = true;
    } else if (arg.startsWith("-")) {
      throw new Error(`Unknown option '${arg}'`);
    } else {
      positionals.push(arg);
    }
  }

  return { positionals, flags };
}

function parseContextPairs(pairs) {
  const map = {};
  for (const pair of pairs) {
    const idx = pair.indexOf("=");
    if (idx <= 0 || idx === pair.length - 1) {
      throw new Error(`Invalid context '${pair}'; expected 'key=value'`);
    }
    map[pair.slice(0, idx).trim()] = pair.slice(idx + 1).trim();
  }
  return map;
}

/** Recursively collects `.json` files under `baseDir` (ignoring `dist` & `node_modules`). */
function collectJsonFiles(baseDir) {
  const files = {};
  const skip = new Set(["dist", "node_modules", ".git", "target"]);

  function walk(dir) {
    for (const entry of readdirSync(dir)) {
      if (skip.has(entry)) continue;
      const full = resolve(dir, entry);
      const st = statSync(full);
      if (st.isDirectory()) {
        walk(full);
      } else if (entry.endsWith(".json")) {
        const rel = relative(baseDir, full).split(sep).join(posix.sep);
        files[rel] = readFileSync(full, "utf8");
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

function discoverVirtualProject(baseDir) {
  const defaultManifest = resolve(baseDir, "kento.toml");
  if (existsSync(defaultManifest)) {
    const manifestToml = readFileSync(defaultManifest, "utf8");
    const files = collectJsonFiles(baseDir);
    return { manifestToml, files, baseDir };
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
    (k) => k.endsWith(".tokens.json") || k === "tokens.json" || k.endsWith("/tokens.json"),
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

function loadVirtualProject(manifestPath) {
  if (!manifestPath) {
    return discoverVirtualProject(process.cwd());
  }

  const absManifest = resolve(manifestPath);
  if (!existsSync(absManifest)) {
    throw new Error(`Manifest file not found: '${manifestPath}'`);
  }

  if (statSync(absManifest).isDirectory()) {
    return discoverVirtualProject(absManifest);
  }

  const baseDir = dirname(absManifest);

  if (absManifest.endsWith(".toml")) {
    const manifestToml = readFileSync(absManifest, "utf8");
    const files = collectJsonFiles(baseDir);
    return { manifestToml, files, baseDir };
  }

  if (absManifest.endsWith(".resolver.json")) {
    const rel = relative(baseDir, absManifest).split(sep).join(posix.sep);
    const projectName = baseDir.split(sep).filter(Boolean).pop() ?? "design-system";
    const manifestToml = buildDefaultManifestToml(projectName, rel, []);
    const files = collectJsonFiles(baseDir);
    return { manifestToml, files, baseDir };
  }

  const rel = relative(baseDir, absManifest).split(sep).join(posix.sep);
  const projectName = baseDir.split(sep).filter(Boolean).pop() ?? "design-system";
  const manifestToml = buildDefaultManifestToml(projectName, null, [rel]);
  const files = { [rel]: readFileSync(absManifest, "utf8") };
  return { manifestToml, files, baseDir };
}

function formatDiagnostic(d) {
  const tok = d.token_path ? ` (token: ${d.token_path})` : "";
  const src = d.source ? ` [${d.source}]` : "";
  return `${d.severity}[${d.code}]: ${d.message}${tok}${src}`;
}

function cmdInit(name) {
  if (existsSync("kento.toml")) {
    console.error("error: kento.toml already exists in this directory");
    process.exit(1);
  }
  mkdirSync("tokens", { recursive: true });
  writeFileSync(
    "kento.toml",
    `[project]
name = "${name}"
spec = "2025.10"
resolver = "system.resolver.json"

[targets.css]
plugin = "css"
output = "dist/css/tokens.css"
preserve_references = true
contexts = true

[targets.typescript]
plugin = "typescript"
output = "dist/typescript/tokens.ts"

[targets.react_native]
plugin = "react-native"
output = "dist/react-native/tokens.ts"
contexts = true

[validation]
strict = true
`,
  );
  writeFileSync(
    "system.resolver.json",
    JSON.stringify(
      {
        version: "2025.10",
        sets: {
          primitives: {
            sources: [{ $ref: "tokens/primitives.tokens.json" }],
          },
        },
        resolutionOrder: [{ $ref: "#/sets/primitives" }],
      },
      null,
      2,
    ) + "\n",
  );
  writeFileSync(
    "tokens/primitives.tokens.json",
    JSON.stringify(
      {
        color: {
          $type: "color",
          brand: {
            primary: {
              $description: "Primary brand accent color",
              $value: {
                colorSpace: "srgb",
                components: [0.145, 0.388, 0.922],
                hex: "#2563EB",
              },
            },
          },
        },
      },
      null,
      2,
    ) + "\n",
  );
  console.log(`Initialized Kento project '${name}'.`);
}

function main() {
  const { positionals, flags } = parseArgs(process.argv.slice(2));
  const [command, ...rest] = positionals;

  if (flags.version) {
    const pkgPath = resolve(dirname(fileURLToPath(import.meta.url)), "../package.json");
    const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
    console.log(`kento ${pkg.version} (wasm)`);
    process.exit(0);
  }

  if (!command || flags.help) {
    console.log(USAGE);
    process.exit(0);
  }

  if (command === "init") {
    cmdInit(flags.name);
    return;
  }

  const contexts = parseContextPairs(flags.contexts);

  if (command === "check") {
    const { manifestToml, files } = loadVirtualProject(flags.manifest);
    const report = checkProject(manifestToml, files, contexts);
    if (flags.format === "json") {
      console.log(JSON.stringify(report, null, 2));
    } else {
      for (const d of report.diagnostics) console.error(formatDiagnostic(d));
      console.log(`Loaded ${report.loaded_files} token document(s)`);
      const ctxEntries = Object.entries(report.active_contexts);
      if (ctxEntries.length) {
        console.log(
          `Contexts: ${ctxEntries.map(([k, v]) => `${k}=${v}`).join(", ")}`,
        );
      }
      console.log(`Validated ${report.token_count} token(s)`);
      console.log(`Resolved ${report.resolved_count} token(s)`);
      console.log(
        report.ok
          ? `Check passed · 0 errors · ${report.warnings} warning(s)`
          : `Check failed · ${report.errors} error(s) · ${report.warnings} warning(s)`,
      );
    }
    process.exit(report.ok ? 0 : 1);
  }

  if (command === "resolve") {
    const { manifestToml, files } = loadVirtualProject(flags.manifest);
    const res = resolveProject(manifestToml, files, contexts);
    if (!res.ok) {
      for (const d of res.diagnostics) console.error(formatDiagnostic(d));
      process.exit(1);
    }
    const payload = JSON.stringify(
      {
        spec: res.spec,
        active_contexts: res.active_contexts,
        tokens: res.tokens,
      },
      null,
      2,
    );
    if (flags.output) {
      mkdirSync(dirname(resolve(flags.output)), { recursive: true });
      writeFileSync(flags.output, `${payload}\n`);
      console.log(`Wrote resolved tokens to ${flags.output}`);
    } else {
      console.log(payload);
    }
    return;
  }

  if (command === "build") {
    const { manifestToml, files, baseDir } = loadVirtualProject(flags.manifest);
    const res = buildProject(manifestToml, files, contexts);
    for (const d of res.diagnostics) console.error(formatDiagnostic(d));
    if (!res.ok) {
      console.error("Build aborted due to validation errors.");
      process.exit(1);
    }
    console.log(`Loaded ${res.loaded_files} token document(s)`);
    const ctxEntries = Object.entries(res.active_contexts);
    if (ctxEntries.length) {
      console.log(
        `Contexts: ${ctxEntries.map(([k, v]) => `${k}=${v}`).join(", ")}`,
      );
    }
    console.log(`Validated ${res.token_count} token(s)`);
    for (const file of res.files) {
      const outPath = resolve(baseDir, file.path);
      mkdirSync(dirname(outPath), { recursive: true });
      writeFileSync(outPath, file.contents);
      console.log(`Generated ${relative(process.cwd(), outPath)}`);
    }
    console.log("Build successful · 0 errors");
    return;
  }

  if (command === "inspect") {
    const tokenPath = rest[0];
    if (!tokenPath) throw new Error("Missing required <token> path argument");
    const { manifestToml, files } = loadVirtualProject(flags.manifest);
    const res = inspectProjectToken(manifestToml, files, tokenPath, contexts);
    if (!res.ok) {
      console.error(`error: ${res.error}`);
      process.exit(1);
    }
    if (flags.format === "json") {
      console.log(JSON.stringify(res, null, 2));
    } else {
      console.log(res.path);
      if (res.resolved?.token_type) {
        console.log(`  type:       ${res.resolved.token_type}`);
      }
      if (res.resolved) {
        console.log(`  resolved:   ${JSON.stringify(res.resolved.value)}`);
        if (res.resolved.alias_chain?.length) {
          console.log(`  aliases:    ${res.resolved.alias_chain.join(" -> ")}`);
        }
      }
      console.log(`  dependents: ${res.transitive_dependents.length}`);
      for (const dep of res.transitive_dependents) console.log(`    - ${dep}`);
    }
    return;
  }

  if (command === "diff") {
    const [baseArg, headArg] = rest;
    if (!baseArg || !headArg) {
      throw new Error("Usage: kento diff <base> <head>");
    }
    const baseProj = loadVirtualProject(baseArg);
    const headProj = loadVirtualProject(headArg);
    const baseContexts = {
      ...contexts,
      ...parseContextPairs(flags.baseContexts),
    };
    const headContexts = {
      ...contexts,
      ...parseContextPairs(flags.headContexts),
    };
    const res = diffProjects(
      { ...baseProj, contexts: baseContexts },
      { ...headProj, contexts: headContexts },
    );
    if (!res.ok || !res.diff) {
      for (const d of res.diagnostics) console.error(formatDiagnostic(d));
      process.exit(1);
    }
    if (flags.format === "json") {
      console.log(JSON.stringify(res.diff, null, 2));
    } else if (flags.format === "markdown") {
      process.stdout.write(renderDiffMarkdown(baseArg, headArg, res.diff));
    } else {
      const s = res.diff.summary;
      console.log(`Design system diff: ${baseArg} -> ${headArg}`);
      console.log(
        `  Breaking: ${s.breaking} · Added: ${s.added} · Modified: ${s.modified} · Removed: ${s.removed} · Deprecated: ${s.deprecated}`,
      );
      for (const c of res.diff.changes) {
        console.log(`  [${c.severity.toUpperCase()}] ${c.path} (${c.kind.type})`);
      }
      console.log(`Suggested release bump: ${res.diff.suggested_bump}`);
    }
    if (flags.failOnBreaking && res.diff.summary.breaking > 0) {
      process.exit(1);
    }
    return;
  }

  if (command === "lint") {
    const { manifestToml, files } = loadVirtualProject(flags.manifest);
    const res = lintProject(manifestToml, files, contexts);
    if (flags.format === "json") {
      console.log(JSON.stringify(res.diagnostics, null, 2));
    } else if (flags.format === "markdown") {
      process.stdout.write(renderLintMarkdown(res.diagnostics));
    } else {
      for (const d of res.diagnostics) console.log(formatDiagnostic(d));
      console.log(
        `Lint complete · ${res.errors} error(s) · ${res.warnings} warning(s) · ${res.infos} info(s)`,
      );
    }
    if (res.errors > 0 || (flags.denyWarnings && res.warnings > 0)) {
      process.exit(1);
    }
    return;
  }

  if (command === "test") {
    const { manifestToml, files } = loadVirtualProject(flags.manifest);
    const res = testProject(manifestToml, files, contexts);
    if (!res.report) {
      console.error(`error: ${res.error ?? "test execution failed"}`);
      process.exit(1);
    }
    if (flags.format === "json") {
      console.log(JSON.stringify(res.report, null, 2));
    } else if (flags.format === "markdown") {
      process.stdout.write(renderTestMarkdown(res.report));
    } else {
      for (const c of res.report.cases) {
        console.log(
          `  [${c.passed ? "PASS" : "FAIL"}] ${c.name} — ${c.message}`,
        );
      }
      console.log(
        `Test summary · ${res.report.passed} passed · ${res.report.failed} failed`,
      );
    }
    process.exit(res.ok ? 0 : 1);
  }

  if (command === "import") {
    const [source, inputPath] = rest;
    if (!source || !inputPath) {
      throw new Error("Usage: kento import <figma|tokens-studio> <input.json> [--out <dir>]");
    }
    const raw =
      inputPath === "-"
        ? readFileSync(0, "utf8")
        : readFileSync(resolve(inputPath), "utf8");
    const imported =
      source === "figma"
        ? importFigma(raw)
        : source === "tokens-studio"
          ? importTokensStudio(raw)
          : source === "css"
            ? importCss(raw)
            : source === "style-dictionary"
              ? importStyleDictionary(raw)
              : (() => {
                  throw new Error(
                    `Unsupported import source '${source}' (expected 'figma', 'tokens-studio', 'css', or 'style-dictionary')`,
                  );
                })();
    if (!imported.ok) {
      console.error(`error: ${imported.error}`);
      process.exit(1);
    }
    const outDir = resolve(flags.output ?? ".");
    for (const [rel, contents] of Object.entries(imported.files)) {
      const dest = resolve(outDir, rel);
      mkdirSync(dirname(dest), { recursive: true });
      writeFileSync(dest, contents);
    }
    console.log(
      `Imported ${imported.token_count} token(s) across ${imported.sets_imported} set(s) / ${imported.modes_imported} mode(s) into ${outDir}`,
    );
    return;
  }

  if (command === "export") {
    const [target] = rest;
    if (target !== "figma" && target !== "tokens-studio") {
      throw new Error(
        "Usage: kento export <figma|tokens-studio> [--manifest <kento.toml>] [-o <file>]",
      );
    }
    const { manifestToml, files } = loadVirtualProject(flags.manifest);
    const resolved = resolveProject(manifestToml, files, contexts);
    if (!resolved.ok) {
      for (const d of resolved.diagnostics) console.error(formatDiagnostic(d));
      process.exit(1);
    }
    const outFile = target === "figma" ? "figma-variables.json" : "tokens-studio.json";
    const label = target === "figma" ? "Figma Variables" : "Tokens Studio";
    const exportManifest = `${manifestToml}\n[targets.__kento_export]\nplugin = "${target}"\noutput = "${outFile}"\ncontexts = true\npreserve_references = true\n`;
    const built = buildProject(exportManifest, files, contexts);
    const exportedFile = built.files.find((f) => f.path.endsWith(outFile));
    if (!built.ok || !exportedFile) {
      const fallback =
        target === "figma"
          ? exportFigma(JSON.stringify(resolved.tokens), { preserveReferences: false })
          : exportTokensStudio(JSON.stringify(resolved.tokens), { preserveReferences: false });
      if (!fallback.ok) {
        console.error(`error: failed to export ${label}`);
        process.exit(1);
      }
      if (flags.output) {
        mkdirSync(dirname(resolve(flags.output)), { recursive: true });
        writeFileSync(flags.output, fallback.output);
      } else {
        process.stdout.write(fallback.output);
      }
      return;
    }
    if (flags.output) {
      mkdirSync(dirname(resolve(flags.output)), { recursive: true });
      writeFileSync(flags.output, exportedFile.contents);
      console.log(`Exported ${label} -> ${flags.output}`);
    } else {
      process.stdout.write(exportedFile.contents);
    }
    return;
  }

  if (command === "format") {
    const { files, baseDir } = loadVirtualProject(flags.manifest);
    let changed = 0;
    const entries = Object.entries(files).sort(([a], [b]) => a.localeCompare(b));
    for (const [rel, raw] of entries) {
      const res = formatDocument(raw);
      if (!res.ok) {
        console.error(`error: failed to format '${rel}': ${res.error}`);
        process.exit(1);
      }
      if (raw !== res.formatted) {
        changed += 1;
        const abs = resolve(baseDir, rel);
        if (flags.check) {
          console.log(`Would format ${rel}`);
        } else {
          writeFileSync(abs, res.formatted);
          console.log(`Formatted ${rel}`);
        }
      }
    }
    if (flags.check) {
      if (changed > 0) {
        console.error(`${changed} file(s) need formatting`);
        process.exit(1);
      }
      console.log(`All ${entries.length} file(s) properly formatted`);
    } else {
      console.log(`Checked ${entries.length} file(s) · ${changed} formatted`);
    }
    return;
  }

  throw new Error(`Unknown command '${command}'`);
}

try {
  main();
} catch (err) {
  console.error(`error: ${err instanceof Error ? err.message : String(err)}`);
  process.exit(1);
}
