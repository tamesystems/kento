import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  buildProject,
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
  exportFigma,
  exportTokensStudio,
  fixDocument,
  formatDocument,
  importCss,
  importFigma,
  importStyleDictionary,
  importTokensStudio,
  parseAndResolve,
  renderDiffMarkdown,
  renderLintMarkdown,
  renderTestMarkdown,
  testProject,
} from "../src/node.mjs";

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
