import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  auditDirectory,
  auditProject,
  buildProject,
  checkBuild,
  checkBuildProject,
  checkColorContrast,
  compileAndroidXml,
  compileCss,
  compileDocs,
  compileDtcgBundle,
  compileFlutter,
  compileKotlin,
  compileLit,
  compilePanda,
  compileReactNative,
  compileScss,
  compileStylex,
  compileSwift,
  compileTailwind,
  compileTailwindV3,
  compileTypeScript,
  compileUnoCss,
  compileVanillaExtract,
  compositeColor,
  diffDocuments,
  exportAuditManifest,
  exportFigma,
  exportTokensStudio,
  fixDocument,
  formatDocument,
  importCss,
  importFigma,
  importStyleDictionary,
  importTokensStudio,
  parseAndResolve,
  renderAuditMarkdown,
  renderAuditSarif,
  renderAuditText,
  renderDiffMarkdown,
  renderLintMarkdown,
  renderTestMarkdown,
  testProject,
} from "../src/node.mjs";
import { clearManifestCache, createKentoLintPlugin, kentoLintPlugin } from "../src/lint.mjs";

const __dirname = dirname(fileURLToPath(import.meta.url));
const pkgRoot = resolve(__dirname, "..");
const repoRoot = resolve(pkgRoot, "..", "..");
const exampleManifest = resolve(repoRoot, "examples/basic/kento.toml");
const cliBin = resolve(pkgRoot, "bin/kento.mjs");

test("browser/Figma single-file WASM API compiles CSS, TypeScript, React Native, diff, format, and contrast", () => {
  const v1 = {
    color: {
      $type: "color",
      brand: {
        $value: {
          colorSpace: "oklch",
          components: [0.623, 0.214, 259.815],
        },
      },
      cta: {
        $value: "{color.brand}",
      },
    },
    spacing: {
      $type: "dimension",
      md: { $value: { value: 16, unit: "px" } },
    },
  };

  const resolved = parseAndResolve(v1, { strict: true });
  assert.equal(resolved.ok, true);
  assert.equal(resolved.tokens["color.cta"].value.colorSpace, "oklch");

  const css = compileCss(v1, { preserveReferences: true });
  assert.equal(css.ok, true);
  assert.match(css.output, /--color-cta: var\(--color-brand\);/);

  const ts = compileTypeScript(v1);
  assert.equal(ts.ok, true);
  assert.match(ts.output, /export const tokens = \{/);

  const rn = compileReactNative(v1);
  assert.equal(rn.ok, true);
  assert.match(rn.output, /StyleSheet\.create/);
  assert.match(rn.output, /"spacing\.md": 16/);
  assert.ok(!rn.output.includes("oklch("));

  const tw = compileTailwind(v1);
  assert.equal(tw.ok, true);
  assert.match(tw.output, /@theme \{/);
  assert.match(tw.output, /--color-cta: var\(--color-brand\);/);

  const swift = compileSwift(v1);
  assert.equal(swift.ok, true);
  assert.match(swift.output, /import SwiftUI/);
  assert.match(swift.output, /public static let spacingMd: CGFloat = 16\.0/);

  const kotlin = compileKotlin(v1);
  assert.equal(kotlin.ok, true);
  assert.match(kotlin.output, /object KentoTokens/);
  assert.match(kotlin.output, /val spacingMd: Dp = 16\.dp/);

  const docs = compileDocs(v1);
  assert.equal(docs.ok, true);
  assert.match(docs.output, /<!doctype html>/);
  assert.match(docs.output, /color\.cta/);

  const v2 = {
    color: {
      $type: "color",
      cta: {
        $value: {
          colorSpace: "srgb",
          components: [0.145, 0.388, 0.922],
          hex: "#2563EB",
        },
      },
    },
  };
  const diff = diffDocuments(v1, v2);
  assert.equal(diff.suggested_bump, "major");
  assert.equal(diff.summary.removed, 2);

  const formatted = formatDocument(JSON.stringify(v1));
  assert.equal(formatted.ok, true);
  assert.ok(formatted.formatted.endsWith("\n"));

  const fixed = fixDocument({
    color: {
      black: {
        $type: "color",
        $value: { colorSpace: "srgb", components: [0, 0, 0], alpha: 1, hex: "#000" },
      },
    },
  });
  assert.equal(fixed.ok, true);
  assert.equal(fixed.changed, true);
  assert.equal(fixed.changes.length, 1);
  assert.match(fixed.formatted, /"#000000"/);

  const contrast = checkColorContrast(
    { colorSpace: "srgb", components: [1, 1, 1] },
    { colorSpace: "srgb", components: [0.145, 0.388, 0.922] },
  );
  assert.equal(contrast.ok, true);
  assert.equal(contrast.aa_normal, true);
  assert.ok(contrast.ratio > 5.0);

  // Alpha-composited tonal fill over white surface (#1111111a over #ffffff -> #e7e7e7)
  const composited = compositeColor(
    { colorSpace: "srgb", components: [17 / 255, 17 / 255, 17 / 255], alpha: 26 / 255 },
    { colorSpace: "srgb", components: [1, 1, 1] },
  );
  assert.equal(composited.ok, true);
  assert.equal(composited.css, "#e7e7e7");

  const tonalContrast = checkColorContrast(
    { colorSpace: "srgb", components: [17 / 255, 17 / 255, 17 / 255] },
    { colorSpace: "srgb", components: [17 / 255, 17 / 255, 17 / 255], alpha: 26 / 255 },
    { colorSpace: "srgb", components: [1, 1, 1] },
  );
  assert.equal(tonalContrast.ok, true);
  assert.equal(tonalContrast.aa_normal, true);
  assert.ok(tonalContrast.ratio > 14.0);

  const faintContrast = checkColorContrast(
    { colorSpace: "srgb", components: [0, 0, 0], alpha: 0.1 },
    { colorSpace: "srgb", components: [1, 1, 1] },
  );
  assert.equal(faintContrast.ok, true);
  assert.equal(faintContrast.aa_normal, false);
  assert.ok(faintContrast.ratio < 1.5);

  const figma = exportFigma(v1, { preserveReferences: true });
  assert.equal(figma.ok, true);
  assert.match(figma.output, /VARIABLE_ALIAS/);

  assert.match(compileFlutter(v1).output, /abstract final class KentoTokens/);
  assert.match(compileScss(v1, { preserveReferences: true }).output, /\$kento-tokens:/);
  assert.match(compileAndroidXml(v1).output, /<resources>/);
  assert.match(compileTailwindV3(v1).output, /export const kentoPreset/);
  assert.match(compileStylex(v1).output, /stylex\.defineVars/);
  assert.match(compileVanillaExtract(v1).output, /createThemeContract/);
  const tsExport = exportTokensStudio(v1, { preserveReferences: true });
  assert.equal(tsExport.ok, true);
  assert.match(tsExport.output, /"tokenSetOrder"/);

  const importedFigma = importFigma(figma.output);
  assert.equal(importedFigma.ok, true);
  assert.ok(importedFigma.token_count >= 3);

  const importedTs = importTokensStudio({
    global: {
      color: { brand: { value: "#2563eb", type: "color" } },
      spacing: { md: { value: "16px", type: "spacing" } },
    },
  });
  assert.equal(importedTs.ok, true);
  assert.equal(importedTs.token_count, 2);

  const diffMd = renderDiffMarkdown("v1", "v2", diff);
  assert.match(diffMd, /### Kento Design Token Diff/);
  assert.match(diffMd, /MAJOR/);

  const lintMd = renderLintMarkdown([]);
  assert.match(lintMd, /CLEAN/);
});

test("multi-file virtual buildProject produces CSS, TypeScript, React Native StyleSheet, and JSON", () => {
  const manifestToml = readFileSync(exampleManifest, "utf8");
  const baseDir = dirname(exampleManifest);
  const files = {
    "system.resolver.json": readFileSync(
      join(baseDir, "system.resolver.json"),
      "utf8",
    ),
    "tokens/primitives.tokens.json": readFileSync(
      join(baseDir, "tokens/primitives.tokens.json"),
      "utf8",
    ),
    "tokens/semantic.tokens.json": readFileSync(
      join(baseDir, "tokens/semantic.tokens.json"),
      "utf8",
    ),
    "tokens/themes/light.tokens.json": readFileSync(
      join(baseDir, "tokens/themes/light.tokens.json"),
      "utf8",
    ),
    "tokens/themes/dark.tokens.json": readFileSync(
      join(baseDir, "tokens/themes/dark.tokens.json"),
      "utf8",
    ),
  };

  const built = buildProject(manifestToml, files);
  assert.equal(built.ok, true, JSON.stringify(built.diagnostics));
  assert.equal(built.files.length, 4);

  const css = built.files.find((f) => f.path.endsWith("tokens.css"));
  assert.ok(css.contents.includes('[data-theme="dark"]'));

  const rn = built.files.find((f) =>
    f.path.endsWith("react-native/tokens.ts"),
  );
  assert.ok(rn.contents.includes("export function createStyles("));

  const testRes = testProject(manifestToml, files);
  assert.equal(testRes.ok, true);
  assert.equal(testRes.report.failed, 0);
  assert.ok(testRes.report.passed >= 10);

  const testMd = renderTestMarkdown(testRes.report);
  assert.match(testMd, /PASSED/);
  assert.match(testMd, /theme=dark/);
});

test("npx kento CLI runs check, inspect, diff, lint, format --check, and init + build end-to-end", () => {
  const checkOut = execFileSync(
    process.execPath,
    [cliBin, "check", "--manifest", exampleManifest, "--format", "json"],
    { encoding: "utf8" },
  );
  const checkJson = JSON.parse(checkOut);
  assert.equal(checkJson.ok, true);
  assert.equal(checkJson.token_count, 19);

  const diffOut = execFileSync(
    process.execPath,
    [
      cliBin,
      "diff",
      exampleManifest,
      exampleManifest,
      "--base-context",
      "theme=light",
      "--head-context",
      "theme=dark",
      "--format",
      "json",
    ],
    { encoding: "utf8" },
  );
  const diffJson = JSON.parse(diffOut);
  assert.equal(diffJson.suggested_bump, "patch");
  assert.equal(diffJson.summary.modified, 2);

  const fmtOut = execFileSync(
    process.execPath,
    [cliBin, "format", "--manifest", exampleManifest, "--check"],
    { encoding: "utf8" },
  );
  assert.match(fmtOut, /properly formatted/);

  const testMdOut = execFileSync(
    process.execPath,
    [cliBin, "test", "--manifest", exampleManifest, "--format", "markdown"],
    { encoding: "utf8" },
  );
  assert.match(testMdOut, /### Kento Token Assertions — ✅ \*\*PASSED\*\*/);

  const figmaExportOut = execFileSync(
    process.execPath,
    [cliBin, "export", "figma", "--manifest", exampleManifest],
    { encoding: "utf8" },
  );
  assert.match(figmaExportOut, /variableCollections/);

  const tsExportOut = execFileSync(
    process.execPath,
    [cliBin, "export", "tokens-studio", "--manifest", exampleManifest],
    { encoding: "utf8" },
  );
  assert.match(tsExportOut, /tokenSetOrder/);

  // Test `kento init` + `kento build` inside an isolated temp directory.
  const tmpDir = mkdtempSync(join(tmpdir(), "kento-npm-cli-"));
  try {
    execFileSync(process.execPath, [cliBin, "init", "--name", "demo-app"], {
      cwd: tmpDir,
      encoding: "utf8",
    });
    const buildOut = execFileSync(process.execPath, [cliBin, "build"], {
      cwd: tmpDir,
      encoding: "utf8",
    });
    assert.match(buildOut, /Build successful/);
    assert.ok(existsSync(join(tmpDir, "dist/css/tokens.css")));
    assert.ok(existsSync(join(tmpDir, "dist/typescript/tokens.ts")));
    assert.ok(existsSync(join(tmpDir, "dist/react-native/tokens.ts")));
  } finally {
    rmSync(tmpDir, { recursive: true, force: true });
  }

  // Zero-config: `kento check` and `kento build` work with NO `kento.toml` at all.
  const zeroDir = mkdtempSync(join(tmpdir(), "kento-zero-config-"));
  try {
    mkdirSync(join(zeroDir, "tokens"), { recursive: true });
    writeFileSync(
      join(zeroDir, "tokens/brand.tokens.json"),
      JSON.stringify({
        color: {
          $type: "color",
          brand: {
            $value: { colorSpace: "srgb", components: [0.145, 0.388, 0.922], hex: "#2563EB" },
          },
        },
      }),
    );
    const zCheck = execFileSync(process.execPath, [cliBin, "check", "--format", "json"], {
      cwd: zeroDir,
      encoding: "utf8",
    });
    assert.equal(JSON.parse(zCheck).ok, true);

    const zBuild = execFileSync(process.execPath, [cliBin, "build"], {
      cwd: zeroDir,
      encoding: "utf8",
    });
    assert.match(zBuild, /Build successful/);
    assert.ok(existsSync(join(zeroDir, "dist/css/tokens.css")));
    assert.ok(existsSync(join(zeroDir, "dist/typescript/tokens.ts")));
    assert.ok(existsSync(join(zeroDir, "dist/json/tokens.resolved.json")));
  } finally {
    rmSync(zeroDir, { recursive: true, force: true });
  }
});

test("v0.3 WASM importers (CSS, Style Dictionary) and targets (Lit, DTCG bundle, Panda, UnoCSS)", () => {
  const importedCss = importCss(
    ":root { --color-brand: #0968f6; --spacing-md: 16px; }\n.dark { --color-brand: #4d93fc; }",
  );
  assert.equal(importedCss.ok, true);
  assert.equal(importedCss.modes_imported, 2);
  assert.ok(importedCss.files["system.resolver.json"]);

  const importedSd = importStyleDictionary({
    color: { primary: { value: "#e8453c", type: "color" } },
    spacing: { md: { value: "16px", type: "spacing" } },
  });
  assert.equal(importedSd.ok, true);
  assert.equal(importedSd.token_count, 2);

  const sampleDoc = importedSd.files["tokens/primitives.tokens.json"];
  const lit = compileLit(sampleDoc);
  assert.equal(lit.ok, true);
  assert.match(lit.output, /new CSSStyleSheet\(\)/);

  const bundle = compileDtcgBundle(sampleDoc);
  assert.equal(bundle.ok, true);
  assert.equal(parseAndResolve(bundle.output, { strict: true }).ok, true);

  const panda = compilePanda(sampleDoc);
  assert.equal(panda.ok, true);
  assert.match(panda.output, /kentoPandaPreset/);

  const uno = compileUnoCss(sampleDoc);
  assert.equal(uno.ok, true);
  assert.match(uno.output, /presetKento/);
});

test("multi-axis Redwood project: TS/RN/CSS codegen, checkBuild, audit, CLI, and @tamesystems/kento/lint", () => {
  const manifestToml = `[project]
name = "rondo-redwood"
spec = "2025.10"
resolver = "system.resolver.json"

[targets.css]
plugin = "css"
output = "dist/css/tokens.css"
prefix = "rw"
preserve_references = false
contexts = true

[targets.css.mode_selectors]
"theme=dark" = ".rw-dark"
"density=hmi" = "[data-density=\\"hmi\\"]"

[targets.typescript]
plugin = "typescript"
output = "dist/ts/tokens.ts"
prefix = "rw"
contexts = true
css_vars = true

[targets.react_native]
plugin = "react-native"
output = "dist/rn/tokens.ts"
contexts = true
rem_base = 16.0

[validation]
strict = true

[tests]
all_contexts = true

[[tests.contrast]]
name = "primary text AA"
foreground = "color.text.primary"
background = "color.surface.canvas"
min_ratio = 4.5

[[tests.contrast]]
name = "primary text AAA high-contrast"
foreground = "color.text.primary"
background = "color.surface.canvas"
min_ratio = 7.0
contexts = ["theme=high-contrast"]

[audit]
include = ["src/**/*.{ts,tsx,js,jsx,css,scss}"]
allow_z_index = [-1, 0, 1]
`;

  const files = {
    "system.resolver.json": JSON.stringify({
      version: "2025.10",
      sets: {
        base: { sources: [{ $ref: "tokens/base.tokens.json" }] },
      },
      modifiers: {
        theme: {
          default: "light",
          contexts: {
            light: [{ $ref: "tokens/light.tokens.json" }],
            dark: [{ $ref: "tokens/dark.tokens.json" }],
            "high-contrast": [{ $ref: "tokens/hc.tokens.json" }],
          },
        },
        density: {
          default: "desktop",
          contexts: {
            desktop: [{ $ref: "tokens/desktop.tokens.json" }],
            hmi: [{ $ref: "tokens/hmi.tokens.json" }],
          },
        },
      },
      resolutionOrder: [
        { $ref: "#/sets/base" },
        { $ref: "#/modifiers/theme" },
        { $ref: "#/modifiers/density" },
      ],
    }),
    "tokens/base.tokens.json": JSON.stringify({
      color: {
        $type: "color",
        brand: {
          primary: {
            $value: { colorSpace: "srgb", components: [0.145, 0.388, 0.922], hex: "#2563eb" },
          },
        },
        legacy: {
          accent: {
            $deprecated: "Use color.brand.primary",
            $value: { colorSpace: "srgb", components: [0.145, 0.388, 0.922], hex: "#2563eb" },
          },
        },
        focus: {
          ring: { $value: "{color.brand.primary}" },
        },
      },
      font: {
        size: {
          $type: "dimension",
          sm: { $value: { value: 0.875, unit: "rem" } },
          base: { $value: { value: 1, unit: "rem" } },
        },
      },
      zIndex: {
        $type: "number",
        modal: { $value: 500 },
      },
      shadow: {
        $type: "shadow",
        card: {
          $value: [
            {
              color: { colorSpace: "srgb", components: [0, 0, 0], alpha: 0.2 },
              offsetX: { value: 0, unit: "px" },
              offsetY: { value: 4, unit: "px" },
              blur: { value: 10, unit: "px" },
              spread: { value: 0, unit: "px" },
            },
          ],
        },
      },
    }),
    "tokens/light.tokens.json": JSON.stringify({
      color: {
        $type: "color",
        surface: {
          canvas: { $value: { colorSpace: "srgb", components: [1, 1, 1], hex: "#ffffff" } },
        },
        text: {
          primary: { $value: { colorSpace: "srgb", components: [0.067, 0.094, 0.153], hex: "#111827" } },
        },
      },
    }),
    "tokens/dark.tokens.json": JSON.stringify({
      color: {
        $type: "color",
        surface: {
          canvas: { $value: { colorSpace: "srgb", components: [0.05, 0.06, 0.1], hex: "#0d0f1a" } },
        },
        text: {
          primary: { $value: { colorSpace: "srgb", components: [1, 1, 1], hex: "#ffffff" } },
        },
      },
    }),
    "tokens/hc.tokens.json": JSON.stringify({
      color: {
        $type: "color",
        surface: {
          canvas: { $value: { colorSpace: "srgb", components: [1, 1, 1], hex: "#ffffff" } },
        },
        text: {
          primary: { $value: { colorSpace: "srgb", components: [0, 0, 0], hex: "#000000" } },
        },
      },
    }),
    "tokens/desktop.tokens.json": JSON.stringify({
      control: {
        $type: "dimension",
        touchTarget: { $value: { value: 36, unit: "px" } },
      },
    }),
    "tokens/hmi.tokens.json": JSON.stringify({
      control: {
        $type: "dimension",
        touchTarget: { $value: { value: 56, unit: "px" } },
      },
      color: {
        $type: "color",
        focus: { ring: { $value: "{color.text.primary}" } },
      },
    }),
  };

  // 1. Multi-axis WASM buildProject
  const built = buildProject(manifestToml, files);
  assert.equal(built.ok, true, JSON.stringify(built.diagnostics));
  const css = built.files.find((f) => f.path.endsWith("tokens.css")).contents;
  const ts = built.files.find((f) => f.path.endsWith("ts/tokens.ts")).contents;
  const rn = built.files.find((f) => f.path.endsWith("rn/tokens.ts")).contents;

  assert.match(css, /\.rw-dark \{/);
  assert.match(css, /\[data-density="hmi"\] \{/);
  assert.match(css, /\.rw-dark\[data-density="hmi"\] \{/);
  assert.match(ts, /export const invariantTokens = \{/);
  assert.match(ts, /export const axes = \{/);
  assert.match(ts, /"color\.brand\.primary": "var\(--rw-color-brand-primary\)"/);
  assert.match(ts, /export function resolveTokens\(/);
  assert.match(ts, /export function contextAttributes\(/);
  assert.match(rn, /"font\.size\.sm": 14,/);
  assert.match(rn, /"zIndex\.modal": 500,/);
  assert.match(rn, /elevation: 5/);
  assert.match(rn, /export function resolveTokens\(/);

  // 2. Multi-axis WASM testProject (3 themes × 2 densities = 6 contexts + AAA high-contrast)
  const testRes = testProject(manifestToml, files);
  assert.equal(testRes.ok, true, JSON.stringify(testRes.report));
  assert.equal(
    testRes.report.cases.filter((c) => c.kind === "resolution").length,
    6,
  );

  // 3. Virtual checkBuildProject
  const existingEmpty = {};
  const driftMissing = checkBuildProject(manifestToml, files, existingEmpty);
  assert.equal(driftMissing.ok, false);
  assert.equal(driftMissing.report.missing, 3);

  const existingAll = Object.fromEntries(built.files.map((f) => [f.path, f.contents]));
  const driftClean = checkBuildProject(manifestToml, files, existingAll);
  assert.equal(driftClean.ok, true);
  assert.equal(driftClean.report.up_to_date, 3);

  // 4. Virtual auditProject + reporters
  const sourceFiles = {
    "src/Widget.tsx": `
      const c = "#2564ec";
      const badVar = "var(--rw-color-brand-primry)";
      const depVar = "var(--rw-color-legacy-accent)";
      export const style = { fontSize: 15, zIndex: 500 };
    `,
  };
  const auditRes = auditProject(manifestToml, files, sourceFiles, { reportUnused: true });
  assert.equal(auditRes.ok, false);
  assert.equal(auditRes.report.findings.length, 5);
  assert.match(renderAuditText(auditRes.report), /Audit failed/);
  assert.match(renderAuditMarkdown(auditRes.report), /Kento Codebase Token Audit/);
  const sarif = JSON.parse(renderAuditSarif(auditRes.report));
  assert.equal(sarif.version, "2.1.0");
  assert.equal(sarif.runs[0].results.length, 5);

  // 5. `@tamesystems/kento/lint` zero-dependency Oxlint / ESLint plugin backed by AuditManifest
  const manifestRes = exportAuditManifest(manifestToml, files);
  assert.equal(manifestRes.ok, true);
  const plugin = createKentoLintPlugin({ manifest: manifestRes.manifest });
  assert.ok(plugin.configs.recommended.rules["kento/no-raw-color"]);

  const reports = [];
  const makeContext = (filename = "src/Button.tsx") => ({
    filename,
    cwd: process.cwd(),
    options: [],
    sourceCode: { text: "export const x = 1;" },
    report(entry) {
      reports.push(entry);
    },
  });

  // Test `no-raw-color`
  const colorVisitor = plugin.rules["no-raw-color"].create(makeContext());
  colorVisitor.Literal({ type: "Literal", value: "#2564ec" });
  colorVisitor.Literal({ type: "Literal", value: "https://example.com#abcdef" }); // ignored URL
  assert.equal(reports.length, 1);
  assert.match(reports[0].message, /color\.brand\.primary/);

  // Test `no-raw-font-size`
  reports.length = 0;
  const fsVisitor = plugin.rules["no-raw-font-size"].create(makeContext());
  fsVisitor.Property({
    type: "Property",
    computed: false,
    key: { type: "Identifier", name: "fontSize" },
    value: { type: "Literal", value: 15 },
  });
  assert.equal(reports.length, 1);
  assert.match(reports[0].message, /font\.size\./);

  // Test `no-raw-z-index`
  reports.length = 0;
  const zVisitor = plugin.rules["no-raw-z-index"].create(makeContext());
  zVisitor.Property({
    type: "Property",
    computed: false,
    key: { type: "Identifier", name: "zIndex" },
    value: { type: "Literal", value: 500 },
  });
  zVisitor.Property({
    type: "Property",
    computed: false,
    key: { type: "Identifier", name: "zIndex" },
    value: { type: "Literal", value: 1 }, // allowlisted
  });
  assert.equal(reports.length, 1);
  assert.match(reports[0].message, /zIndex\.modal/);

  // Test `no-invalid-css-var`
  reports.length = 0;
  const varVisitor = plugin.rules["no-invalid-css-var"].create(makeContext());
  varVisitor.Literal({ type: "Literal", value: "var(--rw-color-brand-primry)" });
  varVisitor.Literal({ type: "Literal", value: "var(--rw-color-legacy-accent)" });
  varVisitor.Literal({ type: "Literal", value: "var(--rw-color-brand-primary)" }); // valid
  assert.equal(reports.length, 2);
  assert.match(reports[0].message, /--rw-color-brand-primary/);
  assert.match(reports[1].message, /deprecated/);

  // Generated and test files are skipped by the lint plugin
  assert.deepEqual(
    plugin.rules["no-raw-color"].create(makeContext("src/Button.test.tsx")),
    {},
  );
  assert.deepEqual(
    plugin.rules["no-raw-color"].create(makeContext("dist/ts/tokens.ts")),
    {},
  );

  // Test JSXAttribute, TemplateElement, UnaryExpression, and functional CSS colors in lint plugin
  reports.length = 0;
  colorVisitor.TemplateElement({
    type: "TemplateElement",
    value: { cooked: "background: oklch(0.55 0.22 260); color: rgba(37, 99, 235, 1);" },
  });
  assert.equal(reports.length, 2);

  reports.length = 0;
  fsVisitor.JSXAttribute({
    type: "JSXAttribute",
    name: { name: "fontSize" },
    value: {
      type: "JSXExpressionContainer",
      expression: { type: "Literal", value: 15 },
    },
  });
  fsVisitor.JSXAttribute({
    type: "JSXAttribute",
    name: { name: "fontSize" },
    value: { type: "Literal", value: "0.9375rem" },
  });
  assert.equal(reports.length, 2);

  reports.length = 0;
  zVisitor.Property({
    type: "Property",
    computed: false,
    key: { type: "Identifier", name: "zIndex" },
    value: {
      type: "UnaryExpression",
      operator: "-",
      argument: { type: "Literal", value: 10 },
    },
  });
  zVisitor.Property({
    type: "Property",
    computed: false,
    key: { type: "Identifier", name: "zIndex" },
    value: {
      type: "UnaryExpression",
      operator: "-",
      argument: { type: "Literal", value: 1 }, // allowlisted -1
    },
  });
  assert.equal(reports.length, 1);

  reports.length = 0;
  varVisitor.TemplateElement({
    type: "TemplateElement",
    value: { cooked: "border-color: var(--rw-color-brand-primry);" },
  });
  assert.equal(reports.length, 1);

  // 6. Filesystem Node API (`checkBuild`, `auditDirectory`) + `npx kento` CLI (`build --check`, `audit`) + runtime TS execution + lint plugin auto-discovery
  const tmpDir = mkdtempSync(join(tmpdir(), "kento-v04-node-"));
  try {
    mkdirSync(join(tmpDir, "tokens"), { recursive: true });
    mkdirSync(join(tmpDir, "src"), { recursive: true });
    writeFileSync(join(tmpDir, "kento.toml"), manifestToml);
    for (const [rel, body] of Object.entries(files)) {
      writeFileSync(join(tmpDir, rel), body);
    }
    writeFileSync(join(tmpDir, "src/App.tsx"), 'export const c = "#2564ec";\n');

    // `checkBuild` before build -> missing, does not write files!
    const preCheck = checkBuild({ cwd: tmpDir });
    assert.equal(preCheck.ok, false);
    assert.equal(preCheck.missing, 3);
    assert.equal(existsSync(join(tmpDir, "dist/css/tokens.css")), false);

    // `kento build` -> `kento build --check` passes!
    execFileSync(process.execPath, [cliBin, "build"], { cwd: tmpDir, encoding: "utf8" });
    const postCheck = checkBuild({ cwd: tmpDir });
    assert.equal(postCheck.ok, true);
    assert.equal(postCheck.up_to_date, 3);

    // Execute generated multi-axis TypeScript directly in Node (type-stripping) to verify runtime behavior!
    const runtimeOut = execFileSync(
      process.execPath,
      [
        "--input-type=module",
        "-e",
        `import { resolveTokens, contextAttributes, cssVar, invariantTokens } from ${JSON.stringify(join(tmpDir, "dist/ts/tokens.ts"))};
         const darkHmi = resolveTokens({ theme: "dark", density: "hmi" });
         const hcHmi = resolveTokens({ theme: "high-contrast", density: "hmi" });
         console.log(JSON.stringify({
           darkHmiRing: darkHmi["color.focus.ring"],
           hcHmiRing: hcHmi["color.focus.ring"],
           hmiTarget: darkHmi["control.touchTarget"],
           brandVar: cssVar("color.brand.primary"),
           attrs: contextAttributes({ theme: "dark", density: "hmi" }),
           hasInvariant: "zIndex.modal" in invariantTokens,
         }));`,
      ],
      { encoding: "utf8" },
    );
    const runtimeJson = JSON.parse(runtimeOut);
    assert.equal(runtimeJson.darkHmiRing, "#ffffff");
    assert.equal(runtimeJson.hcHmiRing, "#000000");
    assert.equal(runtimeJson.hmiTarget, "56px");
    assert.equal(runtimeJson.brandVar, "var(--rw-color-brand-primary)");
    assert.deepEqual(runtimeJson.attrs, {
      "data-theme": "dark",
      "data-density": "hmi",
    });
    assert.equal(runtimeJson.hasInvariant, true);

    // Verify default `kentoLintPlugin` auto-discovers `kento.toml` from disk with zero config!
    clearManifestCache();
    const autoReports = [];
    const autoVisitor = kentoLintPlugin.rules["no-raw-color"].create({
      filename: join(tmpDir, "src/App.tsx"),
      cwd: tmpDir,
      options: [],
      sourceCode: { text: 'export const c = "#2564ec";\n' },
      report(entry) {
        autoReports.push(entry);
      },
    });
    autoVisitor.Literal({ type: "Literal", value: "#2564ec" });
    assert.equal(autoReports.length, 1);
    assert.match(autoReports[0].message, /color\.brand\.primary/);

    // Verify `manifestPath` loading from a pre-exported JSON manifest file!
    const manifestJsonPath = join(tmpDir, "audit-manifest.json");
    writeFileSync(manifestJsonPath, JSON.stringify(manifestRes.manifest));
    const pathPlugin = createKentoLintPlugin({ manifestPath: manifestJsonPath });
    const pathReports = [];
    const pathVisitor = pathPlugin.rules["no-raw-z-index"].create({
      filename: join(tmpDir, "src/App.tsx"),
      cwd: tmpDir,
      options: [],
      sourceCode: { text: "export const s = { zIndex: 500 };" },
      report(entry) {
        pathReports.push(entry);
      },
    });
    pathVisitor.Property({
      type: "Property",
      computed: false,
      key: { type: "Identifier", name: "zIndex" },
      value: { type: "Literal", value: 500 },
    });
    assert.equal(pathReports.length, 1);
    assert.match(pathReports[0].message, /zIndex\.modal/);

    const cliCheckOk = execFileSync(
      process.execPath,
      [cliBin, "build", "--check", "--format", "json"],
      { cwd: tmpDir, encoding: "utf8" },
    );
    assert.equal(JSON.parse(cliCheckOk).ok, true);

    // Mutate generated output -> `kento build --check` exits non-zero without overwriting!
    writeFileSync(join(tmpDir, "dist/css/tokens.css"), "/* stale */\n");
    assert.throws(() => {
      execFileSync(process.execPath, [cliBin, "build", "--check"], {
        cwd: tmpDir,
        encoding: "utf8",
      });
    });
    assert.equal(readFileSync(join(tmpDir, "dist/css/tokens.css"), "utf8"), "/* stale */\n");

    // `auditDirectory` + `kento audit --write-baseline` + `--baseline` ratchet!
    const dirAudit = auditDirectory({ cwd: tmpDir });
    assert.equal(dirAudit.ok, false);
    assert.equal(dirAudit.report.findings.length, 1);

    execFileSync(
      process.execPath,
      [cliBin, "audit", "--write-baseline", "kento-baseline.json"],
      { cwd: tmpDir, encoding: "utf8" },
    );
    const cliAuditPass = execFileSync(
      process.execPath,
      [cliBin, "audit", "--baseline", "kento-baseline.json", "--format", "json"],
      { cwd: tmpDir, encoding: "utf8" },
    );
    const parsedPass = JSON.parse(cliAuditPass);
    assert.equal(parsedPass.ok, true);
    assert.equal(parsedPass.suppressed_by_baseline, 1);
  } finally {
    rmSync(tmpDir, { recursive: true, force: true });
  }
});
