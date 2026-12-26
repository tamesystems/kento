#!/usr/bin/env node
import {
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, relative, resolve } from "node:path";
import {
  auditDirectory,
  buildProject,
  exportProject,
  checkBuild,
  checkProject,
  diffProjects,
  fixDocument,
  formatDocument,
  importCss,
  importFigma,
  importStyleDictionary,
  importTokensStudio,
  inspectProjectToken,
  lintProject,
  loadProjectFromDisk,
  renderAuditMarkdown,
  renderAuditSarif,
  renderAuditText,
  renderDiffMarkdown,
  renderLintMarkdown,
  renderTestMarkdown,
  resolveProject,
  testProject,
  writeOutputs,
} from "../src/node.mjs";

const USAGE = `kento (WASM CLI) — The specification-first design token toolchain (DTCG 2025.10)

Usage:
  kento init [--name <name>]
  kento check [--manifest <kento.toml>] [-c key=value ...] [--format text|json]
  kento resolve [--manifest <kento.toml>] [-c key=value ...] [-o <file>]
  kento build [--manifest <kento.toml>] [-c key=value ...] [--check] [--format text|json]
  kento audit [--manifest <kento.toml>] [-c key=value ...] [--include <glob> ...] [--exclude <glob> ...] [--unused] [--baseline <file>] [--write-baseline <file>] [--format text|json|sarif|markdown]
  kento inspect <token> [--manifest <kento.toml>] [-c key=value ...] [--format text|json]
  kento diff <base> <head> [-c key=value ...] [--base-context k=v] [--head-context k=v] [--fail-on-breaking] [--format text|json|markdown]
  kento lint [--manifest <kento.toml>] [-c key=value ...] [--deny-warnings] [--format text|json|markdown]
  kento test [--manifest <kento.toml>] [-c key=value ...] [--format text|json|markdown]
  kento import <figma|tokens-studio|css|style-dictionary> <input|-> [--out <dir>]
  kento import <figma|css> <input|-> [--out <dir>] --roles   (classify by words and Figma scopes)
  kento export <figma|tokens-studio> [--manifest <kento.toml>] [-c key=value ...] [-o <file>]
  kento export tokens-studio ... --root-key <NAME>           (write $root tokens as the child key NAME)
  kento import tokens-studio <input|-> ... --root-key <NAME> (read that key back as $root)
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
    unused: false,
    roles: false,
    rootKey: null,
    include: [],
    exclude: [],
    baseline: null,
    writeBaseline: null,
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
    } else if (arg === "--unused") {
      flags.unused = true;
    } else if (arg === "--roles") {
      flags.roles = true;
    } else if (arg === "--root-key") {
      // As the native CLI: the name has to be there, and a flag is not a name.
      const name = argv[++i];
      if (name === undefined || name.startsWith("-")) {
        console.error(
          "error: a value is required for '--root-key <NAME>' but none was supplied",
        );
        process.exit(2);
      }
      flags.rootKey = name;
    } else if (arg === "--include") {
      flags.include.push(argv[++i]);
    } else if (arg === "--exclude") {
      flags.exclude.push(argv[++i]);
    } else if (arg === "--baseline") {
      flags.baseline = argv[++i];
    } else if (arg === "--write-baseline") {
      flags.writeBaseline = argv[++i];
    } else if (arg.startsWith("-") && arg !== "-") {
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

function loadVirtualProject(manifestPath) {
  return loadProjectFromDisk(manifestPath);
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
    } else if (flags.format === "markdown" || flags.format === "md") {
      const badge = report.ok ? "PASS" : "FAIL";
      console.log(`### Kento Validation (${badge})\n\n- **Tokens:** ${report.resolved_count}\n- **Errors:** ${report.errors}\n- **Warnings:** ${report.warnings}`);
      if ((report.diagnostics ?? []).length > 0) {
        console.log("\n| Severity | Code | Message |\n| --- | --- | --- |");
        for (const d of report.diagnostics) console.log(`| ${d.severity} | ${d.code} | ${d.message} |`);
      }
    } else {
      for (const d of report.diagnostics ?? []) console.error(formatDiagnostic(d));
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
    if (flags.check) {
      const report = checkBuild({ manifest: flags.manifest ?? undefined, contexts });
      for (const d of report.diagnostics ?? []) console.error(formatDiagnostic(d));
      if (flags.format === "json") {
        console.log(JSON.stringify(report, null, 2));
      } else {
        for (const f of report.files) {
          if (f.status === "up_to_date") {
            console.log(`  [OK]      ${f.path}`);
          } else if (f.status === "stale") {
            console.error(`  [STALE]   ${f.path}`);
          } else {
            console.error(`  [MISSING] ${f.path}`);
          }
        }
        if (report.ok) {
          console.log(`Build check passed · ${report.up_to_date} file(s) up to date`);
        } else {
          console.error(
            `Build check failed · ${report.stale} stale · ${report.missing} missing · run 'kento build' to regenerate`,
          );
        }
      }
      process.exit(report.ok ? 0 : 1);
    }

    const { manifestToml, files, baseDir } = loadVirtualProject(flags.manifest);
    const res = buildProject(manifestToml, files, contexts);
    for (const d of res.diagnostics ?? []) console.error(formatDiagnostic(d));
    if (!res.ok) {
      if (res.error && !(res.diagnostics ?? []).length) console.error(`error: ${res.error}`);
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
    let outPaths;
    try {
      outPaths = writeOutputs(baseDir, res.files);
    } catch (err) {
      console.error(`error: ${err.message}`);
      process.exit(1);
    }
    for (const outPath of outPaths) {
      console.log(`Generated ${relative(process.cwd(), outPath)}`);
    }
    console.log("Build successful · 0 errors");
    return;
  }

  if (command === "audit") {
    const res = auditDirectory({
      manifest: flags.manifest ?? undefined,
      contexts,
      include: flags.include,
      exclude: flags.exclude,
      reportUnused: flags.unused,
      baseline: flags.baseline ?? undefined,
      writeBaseline: flags.writeBaseline ?? undefined,
    });
    if (!res.report) {
      for (const d of res.diagnostics ?? []) console.error(formatDiagnostic(d));
      console.error(`error: ${res.error ?? "audit failed"}`);
      process.exit(1);
    }
    if (res.baselineWritten) {
      console.log(
        `Wrote audit baseline (${res.baselineCount} entries) to ${res.baselineWritten}`,
      );
      return;
    }
    if (flags.format === "json") {
      console.log(JSON.stringify(res.report, null, 2));
    } else if (flags.format === "sarif") {
      console.log(renderAuditSarif(res.report));
    } else if (flags.format === "markdown") {
      process.stdout.write(renderAuditMarkdown(res.report));
    } else {
      process.stdout.write(renderAuditText(res.report));
    }
    process.exit(res.ok ? 0 : 1);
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
      throw new Error(
        "Usage: kento import <figma|tokens-studio|css|style-dictionary> <input|-> [--out <dir>] [--roles]\n" +
          "  <input> is a JSON file (a CSS file for `css`), or `-` for stdin.\n" +
          "  --roles is for `figma` and `css` only; --root-key <NAME> is for `tokens-studio` only.",
      );
    }
    if (flags.roles && (source === "tokens-studio" || source === "style-dictionary")) {
      console.error(
        `error: --roles applies to \`css\` and \`figma\` imports only, not \`${source}\``,
      );
      process.exit(1);
    }
    if (flags.rootKey !== null && source !== "tokens-studio") {
      console.error("error: --root-key applies to `tokens-studio` only");
      process.exit(1);
    }
    const importOptions = { roles: flags.roles };
    const raw =
      inputPath === "-"
        ? readFileSync(0, "utf8")
        : readFileSync(resolve(inputPath), "utf8");
    const imported =
      source === "figma"
        ? importFigma(raw, importOptions)
        : source === "tokens-studio"
          ? importTokensStudio(raw, { rootKey: flags.rootKey ?? undefined })
          : source === "css"
            ? importCss(raw, importOptions)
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
    for (const warning of imported.warnings ?? []) {
      console.error(`warning: ${warning}`);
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
        "Usage: kento export <figma|tokens-studio> [--manifest <kento.toml>] [-o <file>] [--root-key <NAME>]",
      );
    }
    const { manifestToml, files } = loadVirtualProject(flags.manifest);
    const resolved = resolveProject(manifestToml, files, contexts);
    if (!resolved.ok) {
      for (const d of resolved.diagnostics) console.error(formatDiagnostic(d));
      process.exit(1);
    }
    const label = target === "figma" ? "Figma Variables" : "Tokens Studio";
    // The export is one target of its own. The project's configured targets are replaced
    // after the manifest is parsed, so none of them runs, fails the export, or is mistaken
    // for it; the document is the one file the export target writes.
    if (flags.rootKey !== null && target !== "tokens-studio") {
      console.error("error: --root-key applies to `tokens-studio` only");
      process.exit(1);
    }
    const built = exportProject(manifestToml, files, target, contexts, {
      rootKey: flags.rootKey ?? undefined,
    });
    const exportedFile =
      built.files.length === 1 && /^(\.\/)?__kento_export\.json$/.test(built.files[0].path)
        ? built.files[0]
        : undefined;
    if (!built.ok || !exportedFile) {
      // The export is checked like a build (two tokens that would overwrite each other in
      // the exported document, a context that does not resolve). A document that leaves
      // tokens or contexts out is not an export: report why and fail.
      // The export target is internal: there is no `[targets.*]` table to add an `exclude` to.
      const internalHint = /, or add (?:one|it) to `exclude` under \[targets\.__kento_export\] in kento\.toml/g;
      for (const d of built.diagnostics ?? []) {
        console.error(formatDiagnostic(d).replace(internalHint, ""));
      }
      console.error(`error: failed to export ${label}; nothing was written`);
      process.exit(1);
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

  if (command === "format" || command === "fix") {
    const isFix = command === "fix";
    const { files, baseDir } = loadVirtualProject(flags.manifest);
    let changed = 0;
    const entries = Object.entries(files).sort(([a], [b]) => a.localeCompare(b));
    for (const [rel, raw] of entries) {
      const res = isFix ? fixDocument(raw) : formatDocument(raw);
      if (!res.ok) {
        console.error(`error: failed to ${command} '${rel}': ${res.error}`);
        process.exit(1);
      }
      if (raw !== res.formatted) {
        changed += 1;
        const abs = resolve(baseDir, rel);
        if (flags.check) {
          console.log(`Would ${command} ${rel}`);
        } else {
          writeFileSync(abs, res.formatted);
          console.log(`${isFix ? "Fixed" : "Formatted"} ${rel}`);
        }
      }
    }
    if (flags.check) {
      if (changed > 0) {
        console.error(`${changed} file(s) need ${isFix ? "fixing" : "formatting"}`);
        process.exit(1);
      }
      console.log(`All ${entries.length} file(s) properly formatted`);
    } else {
      console.log(`Checked ${entries.length} file(s) · ${changed} ${isFix ? "fixed" : "formatted"}`);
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
