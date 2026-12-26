import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import {
  existsSync,
  linkSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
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
  exportProject,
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
  assert.deepEqual(importedTs.warnings, []);

  // One typography shared by two themes that need different multiples of its font size:
  // not converted, nothing generated, and said so.
  const sharedBody = {
    type: "typography",
    value: { fontFamily: "Inter", fontSize: "16px", fontWeight: "400", lineHeight: "{lh}" },
  };
  const disagreeing = importTokensStudio({
    $themes: [
      { name: "light", selectedTokenSets: { light: "enabled", common: "enabled" } },
      { name: "dark", selectedTokenSets: { dark: "enabled", common: "enabled" } },
    ],
    common: { body: sharedBody },
    light: { lh: { type: "lineHeights", value: 24 } },
    dark: { lh: { type: "lineHeights", value: 20 } },
  });
  assert.equal(disagreeing.ok, true, disagreeing.error);
  assert.equal(disagreeing.warnings.length, 1);
  assert.match(disagreeing.warnings[0], /typography 'body'.*1\.5 in light; 1\.25 in dark/);
  assert.deepEqual(Object.keys(JSON.parse(disagreeing.files["tokens/common.tokens.json"])), ["body"]);
  assert.equal(
    JSON.parse(disagreeing.files["tokens/common.tokens.json"]).body.$value.lineHeight,
    "{lh}",
  );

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

  // The example has `color.blue.$root` beside `color.blue.500`, and a Tokens Studio token
  // cannot also be a group: the plain export fails, and says what to do about it.
  const tsExportArgs = [cliBin, "export", "tokens-studio", "--manifest", exampleManifest];
  const tsExportFailed = spawnSync(process.execPath, tsExportArgs, { encoding: "utf8" });
  assert.notEqual(tsExportFailed.status, 0, tsExportFailed.stdout);
  assert.equal(tsExportFailed.stdout, "");
  assert.match(
    tsExportFailed.stderr,
    /'color\.blue\.\$root' and 'color\.blue\.\d+' collide at nested key 'color\.blue'/,
  );
  assert.match(tsExportFailed.stderr, /--root-key DEFAULT/);
  assert.doesNotMatch(tsExportFailed.stderr, /__kento_export\]/);

  // With a root key the `$root` token is written as a child of its group, and importing
  // with the same key gives the project's tokens back.
  const rootKeyDir = mkdtempSync(join(tmpdir(), "kento-npm-root-key-"));
  try {
    const tsExportOut = execFileSync(process.execPath, [...tsExportArgs, "--root-key", "DEFAULT"], {
      encoding: "utf8",
    });
    assert.match(tsExportOut, /tokenSetOrder/);
    const studio = JSON.parse(tsExportOut);
    const [defaultSet] = studio.$metadata.tokenSetOrder;
    assert.deepEqual(Object.keys(studio[defaultSet].color.blue).sort(), ["500", "600", "DEFAULT"]);
    assert.doesNotMatch(tsExportOut, /\$root/);

    const studioFile = join(rootKeyDir, "studio.json");
    writeFileSync(studioFile, tsExportOut);
    const backDir = join(rootKeyDir, "back");
    execFileSync(
      process.execPath,
      [cliBin, "import", "tokens-studio", studioFile, "--root-key", "DEFAULT", "--out", backDir],
      { encoding: "utf8" },
    );
    const back = JSON.parse(
      readFileSync(join(backDir, "tokens", `${defaultSet}.tokens.json`), "utf8"),
    );
    assert.deepEqual(Object.keys(back.color.blue).filter((k) => !k.startsWith("$") || k === "$root").sort(), [
      "$root",
      "500",
      "600",
    ]);
    for (const key of ["$root", "500", "600"]) {
      assert.ok("$value" in back.color.blue[key], `color.blue.${key}`);
    }
    assert.doesNotMatch(JSON.stringify(back), /DEFAULT/);

    // The same through the API; without the key the import keeps the name it finds.
    // (The text, not the parsed object: JSON.stringify writes `0.0` as `0`.)
    const viaApi = importTokensStudio(tsExportOut, { rootKey: "DEFAULT" });
    assert.equal(viaApi.ok, true, viaApi.error);
    assert.equal(
      viaApi.files[`tokens/${defaultSet}.tokens.json`],
      readFileSync(join(backDir, "tokens", `${defaultSet}.tokens.json`), "utf8"),
    );
    const unkeyed = importTokensStudio(studio);
    assert.equal(unkeyed.ok, true, unkeyed.error);
    assert.ok("DEFAULT" in JSON.parse(unkeyed.files[`tokens/${defaultSet}.tokens.json`]).color.blue);

    // The key needs a name, and a flag is not one: refused before anything is read or
    // written, as the native CLI refuses it.
    const missingDir = join(rootKeyDir, "missing");
    for (const args of [
        [...tsExportArgs, "--root-key"],
        [...tsExportArgs, "--root-key", "-o", join(rootKeyDir, "missing.json")],
        [cliBin, "import", "tokens-studio", studioFile, "--out", missingDir, "--root-key"],
        [cliBin, "import", "tokens-studio", studioFile, "--root-key", "--out", missingDir],
        [cliBin, "import", "tokens-studio", join(rootKeyDir, "no-such-file.json"), "--root-key"],
    ]) {
      const refused = spawnSync(process.execPath, args, { encoding: "utf8" });
      assert.equal(refused.status, 2, args.join(" ") + refused.stderr);
      assert.equal(refused.stdout, "");
      assert.match(refused.stderr, /a value is required for '--root-key <NAME>'/);
    }
    assert.equal(existsSync(missingDir), false);
    assert.equal(existsSync(join(rootKeyDir, "missing.json")), false);

    // The single-file export takes the key too.
    const oneFile = { a: { $type: "number", $root: { $value: 1 }, b: { $value: "{a.$root}" } } };
    const oneFilePlain = exportTokensStudio(oneFile);
    assert.equal(oneFilePlain.ok, false);
    assert.match(JSON.stringify(oneFilePlain.diagnostics), /--root-key DEFAULT/);
    const oneFileKeyed = exportTokensStudio(oneFile, { rootKey: "DEFAULT" });
    assert.equal(oneFileKeyed.ok, true, JSON.stringify(oneFileKeyed.diagnostics));
    const oneFileDoc = JSON.parse(oneFileKeyed.output);
    assert.equal(oneFileDoc.global.a.DEFAULT.value, 1);
    assert.equal(oneFileDoc.global.a.b.value, "{a.DEFAULT}");
    assert.equal(exportTokensStudio(oneFile, { rootKey: "type" }).ok, false);

    // A name the format keeps for itself, and a format with no use for the key.
    for (const args of [
      [...tsExportArgs, "--root-key", "value"],
      [cliBin, "export", "figma", "--manifest", exampleManifest, "--root-key", "DEFAULT"],
      [cliBin, "import", "figma", studioFile, "--root-key", "DEFAULT", "--out", backDir],
    ]) {
      const refused = spawnSync(process.execPath, args, { encoding: "utf8" });
      assert.notEqual(refused.status, 0, args.join(" "));
      assert.match(refused.stderr, /root[ -]key/, args.join(" "));
    }
  } finally {
    rmSync(rootKeyDir, { recursive: true, force: true });
  }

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
  assert.match(ts, /return a !== undefined && ctx\[a\] === v;/);
  assert.match(ts, /export function contextAttributes\(/);
  assert.match(rn, /"font\.size\.sm": 14,/);
  assert.match(rn, /"zIndex\.modal": 500,/);
  assert.match(rn, /shadowColor: "#000000",.*shadowOpacity: 0\.2, elevation: 5/);
  assert.match(rn, /export function resolveTokens\(/);
  assert.match(rn, /return a !== undefined && ctx\[a\] === v;/);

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

test("kento build refuses outputs that are one file on disk, before writing contents", () => {
  const root = mkdtempSync(join(tmpdir(), "kento-npm-identity-"));
  const project = (name, first, second) => {
    const dir = join(root, name);
    mkdirSync(dir, { recursive: true });
    writeFileSync(
      join(dir, "base.tokens.json"),
      JSON.stringify({ a: { $type: "number", $value: 1 } }),
    );
    writeFileSync(
      join(dir, "system.resolver.json"),
      JSON.stringify({
        version: "2025.10",
        name: "identity",
        sets: { base: { sources: [{ $ref: "base.tokens.json" }] } },
        resolutionOrder: [{ $ref: "#/sets/base" }],
      }),
    );
    writeFileSync(
      join(dir, "kento.toml"),
      `[project]\nname = "identity"\nresolver = "system.resolver.json"\n` +
        `\n[targets.css]\nplugin = "css"\noutput = "${first}"\n` +
        `\n[targets.tailwind]\nplugin = "tailwind"\noutput = "${second}"\n`,
    );
    return dir;
  };
  const build = (dir) =>
    spawnSync(process.execPath, [cliBin, "build"], { cwd: dir, encoding: "utf8" });
  const refused = (res) => {
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stderr, /no files were written/);
    assert.doesNotMatch(res.stdout, /Generated/);
  };

  try {
    // Codex's `nodeparent`: `<project>/out -> ../out`, so `out/a` and `../out/a` are one file.
    // The virtual build keeps them apart; the filesystem does not.
    const parent = project("nodeparent", "out/a", "../out/a");
    mkdirSync(join(root, "out"));
    symlinkSync("../out", join(parent, "out"));
    refused(build(parent));
    assert.deepEqual(readdirSync(join(root, "out")), [], "placeholder left behind");

    // `out/a` and `out/A`: whatever this volume does with a real pair of files.
    const probe = join(root, "probe");
    mkdirSync(probe);
    writeFileSync(join(probe, "a"), "lower");
    writeFileSync(join(probe, "A"), "upper");
    const foldsCase = readdirSync(probe).length === 1;
    const cased = project("nodecase", "out/a", "out/A");
    const res = build(cased);
    if (foldsCase) {
      refused(res);
      assert.deepEqual(readdirSync(join(cased, "out")), []);
    } else {
      assert.equal(res.status, 0, res.stderr);
      assert.equal(readdirSync(join(cased, "out")).length, 2);
    }

    // Existing hard links: refused, and the hand-written contents survive.
    const hard = project("nodehard", "out/a", "out/b");
    mkdirSync(join(hard, "out"));
    writeFileSync(join(hard, "out/a"), "by hand");
    linkSync(join(hard, "out/a"), join(hard, "out/b"));
    refused(build(hard));
    assert.equal(readFileSync(join(hard, "out/a"), "utf8"), "by hand");

    // A directory in the way is refused without leaving the first output's placeholder.
    const special = project("nodespecial", "out/a", "out/taken");
    mkdirSync(join(special, "out/taken"), { recursive: true });
    const blocked = build(special);
    assert.equal(blocked.status, 1);
    assert.match(blocked.stderr, /not a regular file/);
    assert.ok(!existsSync(join(special, "out/a")));

    // Distinct outputs are written, replacing existing contents in full.
    const fine = project("nodefine", "out/a", "out/b");
    mkdirSync(join(fine, "out"));
    writeFileSync(join(fine, "out/a"), "x".repeat(10_000));
    const ok = build(fine);
    assert.equal(ok.status, 0, ok.stderr);
    assert.match(readFileSync(join(fine, "out/a"), "utf8"), /^(?!x)[^]*--a/);
    assert.match(readFileSync(join(fine, "out/b"), "utf8"), /--/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("build and build --check never read special files, and --check sees outputs that are one file", () => {
  const root = mkdtempSync(join(tmpdir(), "kento-npm-special-"));
  const project = (name) => {
    const dir = join(root, name);
    mkdirSync(dir, { recursive: true });
    writeFileSync(
      join(dir, "base.tokens.json"),
      JSON.stringify({ a: { $type: "number", $value: 1 } }),
    );
    writeFileSync(
      join(dir, "system.resolver.json"),
      JSON.stringify({
        version: "2025.10",
        name: "special",
        sets: { base: { sources: [{ $ref: "base.tokens.json" }] } },
        resolutionOrder: [{ $ref: "#/sets/base" }],
      }),
    );
    writeFileSync(
      join(dir, "kento.toml"),
      `[project]\nname = "special"\nresolver = "system.resolver.json"\n` +
        `\n[targets.one]\nplugin = "css"\noutput = "out/a"\n` +
        `\n[targets.two]\nplugin = "css"\noutput = "out/b"\n`,
    );
    return dir;
  };
  // A hang is the bug: every command gets a deadline.
  const run = (dir, ...args) =>
    spawnSync(process.execPath, [cliBin, ...args], { cwd: dir, encoding: "utf8", timeout: 20_000 });
  const finished = (res) => {
    assert.equal(res.error, undefined, `timed out: ${res.error}`);
    return res;
  };
  const fifo = (path) => {
    if (process.platform === "win32") return false;
    return spawnSync("mkfifo", [path]).status === 0;
  };

  try {
    // A FIFO named like a token source is skipped by discovery instead of being read.
    const discovery = project("discovery");
    mkdirSync(join(discovery, "stray"));
    if (fifo(join(discovery, "stray/pipe.json"))) {
      const built = finished(run(discovery, "build"));
      assert.equal(built.status, 0, built.stderr);
      assert.match(readFileSync(join(discovery, "out/a"), "utf8"), /--a: 1/);
    }

    // A FIFO where an output belongs: `--check` reports it without opening it.
    const output = project("output");
    assert.equal(finished(run(output, "build")).status, 0);
    assert.equal(finished(run(output, "build", "--check")).status, 0);
    rmSync(join(output, "out/b"));
    if (fifo(join(output, "out/b"))) {
      const checked = finished(run(output, "build", "--check"));
      assert.equal(checked.status, 1, checked.stdout + checked.stderr);
      assert.match(checked.stderr, /out\/b' exists and is not a regular file/);
      const api = checkBuild({ cwd: output });
      assert.equal(api.ok, false);
    }

    // Two existing outputs that are one file (here a hard link; `out/a` + `out/A` on a
    // case-folding volume is the same thing): the bytes match, so only identity can tell.
    const alias = project("alias");
    assert.equal(finished(run(alias, "build")).status, 0);
    assert.equal(checkBuild({ cwd: alias }).ok, true);
    rmSync(join(alias, "out/b"));
    linkSync(join(alias, "out/a"), join(alias, "out/b"));
    const before = readFileSync(join(alias, "out/a"), "utf8");
    const report = checkBuild({ cwd: alias });
    assert.equal(report.ok, false);
    assert.match(
      report.diagnostics.map((d) => d.message).join("\n"),
      /'out\/a' and 'out\/b' are one file on disk/,
    );
    const cli = finished(run(alias, "build", "--check"));
    assert.equal(cli.status, 1);
    assert.match(cli.stderr, /are one file on disk/);
    // Read-only: nothing changed, and the build agrees that it would refuse.
    assert.equal(readFileSync(join(alias, "out/a"), "utf8"), before);
    assert.deepEqual(readdirSync(join(alias, "out")).sort(), ["a", "b"]);
    assert.equal(finished(run(alias, "build")).status, 1);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("kento export fails, and writes nothing, when the export would lose tokens", () => {
  const root = mkdtempSync(join(tmpdir(), "kento-npm-export-"));
  const number = (value) => ({ $type: "number", $value: value });
  const project = (name, base, dark, extraToml = "") => {
    const dir = join(root, name);
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "base.tokens.json"), JSON.stringify(base));
    writeFileSync(join(dir, "dark.tokens.json"), JSON.stringify(dark));
    writeFileSync(
      join(dir, "system.resolver.json"),
      JSON.stringify({
        version: "2025.10",
        name,
        sets: { base: { sources: [{ $ref: "base.tokens.json" }] } },
        modifiers: {
          theme: { default: "light", contexts: { light: [], dark: [{ $ref: "dark.tokens.json" }] } },
        },
        resolutionOrder: [{ $ref: "#/sets/base" }, { $ref: "#/modifiers/theme" }],
      }),
    );
    writeFileSync(
      join(dir, "kento.toml"),
      `[project]\nname = "${name}"\nresolver = "system.resolver.json"\n\n[validation]\nstrict = false\n${extraToml}`,
    );
    return dir;
  };
  const cliBin = resolve(dirname(fileURLToPath(import.meta.url)), "../bin/kento.mjs");
  const run = (cwd, ...args) =>
    spawnSync(process.execPath, [cliBin, ...args], { cwd, encoding: "utf8", timeout: 20_000 });
  try {
    // The default context is empty; only `dark` has the token that is also a group. The old
    // command printed the collision, exported the (empty) default context alone and exited 0.
    const lossy = project("lossy", {}, { a: { $root: number(1), child: number(2) } });
    for (const args of [["-o", "out/studio.json"], []]) {
      const failed = run(lossy, "export", "tokens-studio", ...args);
      assert.equal(failed.status, 1, failed.stdout + failed.stderr);
      assert.match(failed.stderr, /'a\.\$root' and 'a\.child' collide at nested key 'a'/);
      assert.match(failed.stderr, /failed to export Tokens Studio; nothing was written/);
      assert.equal(failed.stdout, "");
      assert.equal(existsSync(join(lossy, "out")), false);
    }

    // Figma: `a/b` and `a.b` are one variable name.
    const figma = project("figma", { "a/b": number(1), a: { b: number(2) } }, {});
    const failed = run(figma, "export", "figma", "-o", "out/figma.json");
    assert.equal(failed.status, 1, failed.stdout + failed.stderr);
    assert.match(failed.stderr, /failed to export Figma Variables; nothing was written/);
    assert.equal(existsSync(join(figma, "out")), false);

    // A valid project exports every context, and a broken configured target is not in the way:
    // the export is its own target (these two CSS targets are one output file).
    const twoCss =
      '\n[targets.one]\nplugin = "css"\noutput = "out/t.css"\n\n[targets.two]\nplugin = "css"\noutput = "out/t.css"\n';
    const fine = project("fine", { a: number(1) }, { a: number(2) }, twoCss);
    assert.equal(run(fine, "build").status, 1);
    const exported = run(fine, "export", "tokens-studio");
    assert.equal(exported.status, 0, exported.stderr);
    const doc = JSON.parse(exported.stdout);
    assert.deepEqual(doc.$metadata.tokenSetOrder, ["light", "dark"]);
    assert.equal(doc.light.a.value, 1);
    assert.equal(doc.dark.a.value, 2);

    // The configured targets are replaced after the manifest is parsed, however their
    // tables are spelled. A quoted table used to survive, and its CSS file, whose name ends
    // like the export's, was printed as the Figma document.
    const quoted =
      '\n["targets"."0"]\nplugin = "css"\noutput = "custom-figma-variables.json"\n' +
      '\n[targets.gone]\nplugin = "no-such-plugin"\noutput = "out/gone.txt"\n';
    const shadowed = project("quoted", { a: number(1) }, { a: number(2) }, quoted);
    const figmaOut = run(shadowed, "export", "figma");
    assert.equal(figmaOut.status, 0, figmaOut.stderr);
    assert.ok(JSON.parse(figmaOut.stdout).meta.variableCollections, figmaOut.stdout.slice(0, 200));
    assert.doesNotMatch(figmaOut.stdout, /:root|--a/);
    const studioOut = run(shadowed, "export", "tokens-studio", "-o", "out/studio.json");
    assert.equal(studioOut.status, 0, studioOut.stderr);
    assert.deepEqual(readdirSync(join(shadowed, "out")), ["studio.json"]);
    assert.equal(JSON.parse(readFileSync(join(shadowed, "out/studio.json"), "utf8")).dark.a.value, 2);

    // The library entry point returns the document as its only file.
    const viaApi = exportProject(
      readFileSync(join(shadowed, "kento.toml"), "utf8"),
      {
        "system.resolver.json": readFileSync(join(shadowed, "system.resolver.json"), "utf8"),
        "base.tokens.json": readFileSync(join(shadowed, "base.tokens.json"), "utf8"),
        "dark.tokens.json": readFileSync(join(shadowed, "dark.tokens.json"), "utf8"),
      },
      "figma",
    );
    assert.equal(viaApi.ok, true, JSON.stringify(viaApi.diagnostics));
    assert.deepEqual(
      viaApi.files.map((f) => f.path),
      ["__kento_export.json"],
    );
    assert.equal(exportProject("", {}, "css").ok, false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("import reads names as words only with roles, in the API and the CLI", () => {
  const typesOf = (imported) => {
    assert.equal(imported.ok, true, imported.error);
    const types = {};
    const walk = (node, path) => {
      if (node && typeof node === "object" && "$value" in node) {
        types[path.join(".")] = node.$type;
      } else if (node && typeof node === "object") {
        for (const [key, child] of Object.entries(node)) walk(child, [...path, key]);
      }
    };
    for (const [file, body] of Object.entries(imported.files)) {
      if (file.endsWith(".tokens.json")) walk(JSON.parse(body), []);
    }
    return types;
  };

  const css =
    ':root {\n  --lightweight-panel: 400;\n  --font-weight-bold: 700;\n  --zIndex-modal: 0;\n' +
    '  --fontFamily-base: "Inter", sans-serif;\n}\n';
  const atHead = {
    "lightweight.panel": "fontWeight",
    "font.weight.bold": "fontWeight",
    "zIndex.modal": "dimension",
  };
  assert.deepEqual(typesOf(importCss(css)), atHead);
  assert.deepEqual(typesOf(importCss(css, {})), atHead);
  assert.deepEqual(typesOf(importCss(css, { roles: false })), atHead);
  assert.deepEqual(typesOf(importCss(css, { roles: true })), {
    "lightweight.panel": "number",
    "font.weight.bold": "fontWeight",
    "zIndex.modal": "number",
    "fontFamily.base": "fontFamily",
  });
  // Without the option the files are the same bytes, not just the same types.
  assert.deepEqual(importCss(css, { roles: false }), importCss(css));

  const variable = (name, scopes) => ({
    id: name,
    name,
    variableCollectionId: "c",
    resolvedType: "FLOAT",
    valuesByMode: { m: 8 },
    scopes,
  });
  const figma = {
    meta: {
      variableCollections: {
        c: {
          id: "c",
          name: "Tokens",
          defaultModeId: "m",
          modes: [{ modeId: "m", name: "Default" }],
          variableIds: ["bandwidth", "soft", "gap"],
        },
      },
      variables: {
        bandwidth: variable("bandwidth", []),
        soft: variable("soft", ["EFFECT_FLOAT"]),
        gap: variable("gap", []),
      },
    },
  };
  assert.deepEqual(typesOf(importFigma(figma)), {
    bandwidth: "dimension",
    soft: "number",
    gap: "dimension",
  });
  assert.deepEqual(typesOf(importFigma(figma, { roles: true })), {
    bandwidth: "number",
    soft: "dimension",
    gap: "dimension",
  });
  assert.deepEqual(importFigma(figma, { roles: false }), importFigma(figma));

  // Variables linked by an alias get one type, and scopes that cannot share one fail.
  const linked = (baseScopes, aliasScopes) => ({
    meta: {
      variableCollections: figma.meta.variableCollections,
      variables: {
        base: variable("base", baseScopes),
        blur: {
          ...variable("blur", aliasScopes),
          valuesByMode: { m: { type: "VARIABLE_ALIAS", id: "base" } },
        },
      },
    },
  });
  assert.deepEqual(typesOf(importFigma(linked([], ["EFFECT_FLOAT"]))), {
    base: "number",
    blur: "number",
  });
  assert.deepEqual(typesOf(importFigma(linked([], ["EFFECT_FLOAT"]), { roles: true })), {
    base: "dimension",
    blur: "dimension",
  });
  const conflict = importFigma(linked(["OPACITY"], ["GAP"]), { roles: true });
  assert.equal(conflict.ok, false);
  assert.match(conflict.error, /'blur' and 'base' are linked by an alias/);
  assert.equal(importFigma(linked(["OPACITY"], ["GAP"])).ok, true);

  const root = mkdtempSync(join(tmpdir(), "kento-npm-import-roles-"));
  try {
    writeFileSync(join(root, "in.css"), css);
    const read = (dir) =>
      JSON.parse(readFileSync(join(root, dir, "tokens", "primitives.tokens.json"), "utf8"));
    execFileSync(process.execPath, [cliBin, "import", "css", "in.css", "--out", "plain"], {
      cwd: root,
    });
    execFileSync(process.execPath, [cliBin, "import", "css", "in.css", "--out", "roles", "--roles"], {
      cwd: root,
    });
    assert.equal(read("plain").lightweight.panel.$type, "fontWeight");
    assert.equal(read("roles").lightweight.panel.$type, "number");
    assert.equal(read("roles").fontFamily.base.$type, "fontFamily");

    writeFileSync(join(root, "in.json"), "{}");
    for (const source of ["tokens-studio", "style-dictionary"]) {
      const refused = spawnSync(
        process.execPath,
        [cliBin, "import", source, "in.json", "--out", "refused", "--roles"],
        { cwd: root, encoding: "utf8" },
      );
      assert.equal(refused.status, 1, source);
      assert.match(refused.stderr, /--roles applies to `css` and `figma` imports only/);
      assert.equal(existsSync(join(root, "refused")), false);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("[audit].exclude excludes matching files in auditProject, auditDirectory, kento audit CLI, and lint plugin", () => {
  const manifestToml = `[project]
name = "exclude-test"
spec = "2025.10"
sources = ["tokens/base.tokens.json"]

[targets.css]
plugin = "css"
output = "dist/css/tokens.css"

[audit]
include = ["**/*.{ts,tsx,css}"]
exclude = ["**/*.test.ts", "**/*.test.tsx", "**/testing.ts", "**/testing.tsx"]
`;

  const tokenFiles = {
    "tokens/base.tokens.json": JSON.stringify({
      color: {
        $type: "color",
        brand: {
          primary: {
            $value: { colorSpace: "srgb", components: [0.145, 0.388, 0.922], hex: "#2563eb" },
          },
        },
      },
    }),
  };

  // 1. Virtual `auditProject` enforces `[audit].exclude` directly
  const virtualSources = {
    "src/App.tsx": 'export const color = "#2564ec";\n',
    "src/my-testing.ts": 'export const color = "#2564ec";\n',
    "src/App.test.ts": 'export const color = "#ff0000";\n',
    "src/Button.test.tsx": 'export const color = "#00ff00";\n',
    "testing.ts": 'export const color = "#123456";\n',
    "src/helpers/testing.ts": 'export const color = "#654321";\n',
    "src/helpers/testing.tsx": 'export const color = "#abcdef";\n',
  };

  const virtualRes = auditProject(manifestToml, tokenFiles, virtualSources);
  assert.equal(virtualRes.ok, false);
  assert.equal(virtualRes.report.files_scanned, 2);
  assert.deepEqual(
    virtualRes.report.findings.map((f) => f.file).sort(),
    ["src/App.tsx", "src/my-testing.ts"],
  );

  // When only excluded files have violations, `auditProject` passes cleanly
  const excludedOnlyRes = auditProject(manifestToml, tokenFiles, {
    "src/App.test.ts": 'export const color = "#ff0000";\n',
    "src/Button.test.tsx": 'export const color = "#00ff00";\n',
    "src/helpers/testing.ts": 'export const color = "#654321";\n',
    "testing.tsx": 'export const color = "#abcdef";\n',
    "src/Clean.tsx": 'export const color = "var(--color-brand-primary)";\n',
  });
  assert.equal(excludedOnlyRes.ok, true);
  assert.equal(excludedOnlyRes.report.files_scanned, 1);
  assert.equal(excludedOnlyRes.report.findings.length, 0);

  // 2. `@tamesystems/kento/lint` respects `manifest.config.exclude` (beyond hardcoded `.test.`)
  const manifestRes = exportAuditManifest(manifestToml, tokenFiles);
  assert.equal(manifestRes.ok, true);
  const plugin = createKentoLintPlugin({ manifest: manifestRes.manifest });
  const makeContext = (filename) => ({
    filename,
    cwd: process.cwd(),
    options: [],
    sourceCode: { text: 'export const c = "#2564ec";' },
    report() {},
  });
  assert.deepEqual(plugin.rules["no-raw-color"].create(makeContext("src/helpers/testing.ts")), {});
  assert.deepEqual(plugin.rules["no-raw-color"].create(makeContext("testing.tsx")), {});
  assert.ok("Literal" in plugin.rules["no-raw-color"].create(makeContext("src/my-testing.ts")));

  // 3. Disk `auditDirectory` and `kento audit` CLI enforce `[audit].exclude` and `--exclude`
  const root = mkdtempSync(join(tmpdir(), "kento-audit-exclude-"));
  try {
    mkdirSync(join(root, "tokens"), { recursive: true });
    mkdirSync(join(root, "src/helpers"), { recursive: true });
    writeFileSync(join(root, "kento.toml"), manifestToml);
    writeFileSync(join(root, "tokens/base.tokens.json"), tokenFiles["tokens/base.tokens.json"]);
    for (const [rel, body] of Object.entries(virtualSources)) {
      writeFileSync(join(root, rel), body);
    }

    const dirRes = auditDirectory({ cwd: root });
    assert.equal(dirRes.ok, false);
    assert.equal(dirRes.report.files_scanned, 2);
    assert.deepEqual(
      dirRes.report.findings.map((f) => f.file).sort(),
      ["src/App.tsx", "src/my-testing.ts"],
    );

    // Extra `exclude` option combines with `kento.toml` `[audit].exclude`
    const extraExcluded = auditDirectory({ cwd: root, exclude: ["src/my-testing.ts"] });
    assert.equal(extraExcluded.ok, false);
    assert.equal(extraExcluded.report.files_scanned, 1);
    assert.deepEqual(
      extraExcluded.report.findings.map((f) => f.file),
      ["src/App.tsx"],
    );

    // CLI `kento audit --format json` reports only non-excluded files
    const cliFail = spawnSync(
      process.execPath,
      [cliBin, "audit", "--format", "json"],
      { cwd: root, encoding: "utf8" },
    );
    assert.equal(cliFail.status, 1, cliFail.stderr);
    const cliReport = JSON.parse(cliFail.stdout);
    assert.equal(cliReport.files_scanned, 2);
    assert.deepEqual(
      cliReport.findings.map((f) => f.file).sort(),
      ["src/App.tsx", "src/my-testing.ts"],
    );

    // CLI `--exclude` suppresses remaining violations and exits 0
    const cliPass = spawnSync(
      process.execPath,
      [cliBin, "audit", "--exclude", "src/App.tsx", "--exclude", "src/my-testing.ts", "--format", "json"],
      { cwd: root, encoding: "utf8" },
    );
    assert.equal(cliPass.status, 0, cliPass.stderr);
    const cliPassReport = JSON.parse(cliPass.stdout);
    assert.equal(cliPassReport.ok, true);
    assert.equal(cliPassReport.files_scanned, 0);
    assert.equal(cliPassReport.findings.length, 0);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
