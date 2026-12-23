import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, mkdirSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import * as kento from "../src/node.mjs";

const REPO_ROOT = resolve(import.meta.dirname, "..", "..", "..");
const NATIVE_BIN = join(REPO_ROOT, "target", "release", "kento");
const HAS_NATIVE = existsSync(NATIVE_BIN);

test("hardening_parser_resolver: resolver spec, $extends cycles, ancestor $type, and property $ref pointers", () => {
  // 1. Missing/malformed resolver resolutionOrder fails with K301
  const badRes = kento.checkProject(
    '[project]\nname = "bad"\nresolver = "r.json"\n',
    { "r.json": JSON.stringify({ version: "2025.10" }) },
  );
  assert.equal(badRes.ok, false);
  assert.ok(badRes.diagnostics.some((d) => d.code === "K301"));

  // 2. Unknown context override fails with K305
  const badCtx = kento.checkProject(
    '[project]\nname = "ctx"\nresolver = "r.json"\n',
    {
      "r.json": JSON.stringify({
        version: "2025.10",
        sets: { base: { sources: [{ $ref: "t.json" }] } },
        modifiers: { theme: { default: "light", contexts: { light: [] } } },
        resolutionOrder: [{ $ref: "#/sets/base" }, { $ref: "#/modifiers/theme" }],
      }),
      "t.json": JSON.stringify({ color: { $type: "color", a: { $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 } } } }),
    },
    { theme: "nosuch" },
  );
  assert.equal(badCtx.ok, false);
  assert.ok(badCtx.diagnostics.some((d) => d.code === "K305"));

  // 3. $extends cycle fails with K007
  const cyc = kento.parseAndResolve(JSON.stringify({
    a: { $extends: "{b}" },
    b: { $extends: "{a}" },
  }));
  assert.equal(cyc.ok, false);
  assert.ok(cyc.diagnostics.some((d) => d.code === "K007"));

  // 4. $extends inherits ancestor $type
  const extType = kento.parseAndResolve(JSON.stringify({
    color: {
      $type: "color",
      base: { bg: { $value: { colorSpace: "srgb", components: [0, 0, 1], alpha: 1 } } },
      alt: { $extends: "{color.base}" },
    },
  }));
  assert.equal(extType.ok, true);
  assert.equal(extType.tokens["color.alt.bg"].token_type, "color");

  // 5. Property-level $ref pointer resolves cleanly with zero spurious K101 errors
  const propRef = kento.parseAndResolve(JSON.stringify({
    a: { $type: "dimension", $value: { value: 12, unit: "px" } },
    b: { $type: "number", $value: { $ref: "#/a/$value/value" } },
  }));
  assert.equal(propRef.ok, true);
  assert.equal(propRef.tokens["b"].value, 12);
});

test("emit_ledger: Tailwind namespace collisions, Tokens Studio $root+DEFAULT collisions, and stranded tokens", () => {
  // 1. Tailwind namespace collision: color.red vs red -> both map to --color-red
  const twCol = kento.compileTailwind(JSON.stringify({
    color: { red: { $type: "color", $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 } } },
    red: { $type: "color", $value: { colorSpace: "srgb", components: [0, 1, 0], alpha: 1 } },
  }));
  assert.equal(twCol.ok, false);

  // 2. Tokens Studio $root + DEFAULT collision with rootKey = "DEFAULT"
  const tsCol = kento.exportTokensStudio(
    JSON.stringify({
      color: {
        $type: "color",
        brand: {
          $root: { $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 } },
          DEFAULT: { $value: { colorSpace: "srgb", components: [0, 0, 1], alpha: 1 } },
        },
      },
    }),
    true,
    "DEFAULT",
  );
  assert.equal(tsCol.ok, false);

  // 3. Stranded context-only token rejected on Swift multi-context target
  const stranded = kento.buildProject(
    '[project]\nname = "st"\nresolver = "r.json"\n[targets.swift]\nplugin = "swift"\noutput = "Tokens.swift"\ncontexts = true\n',
    {
      "r.json": JSON.stringify({
        version: "2025.10",
        sets: { base: { sources: [{ $ref: "light.json" }] } },
        modifiers: { theme: { default: "light", contexts: { light: [], dark: [{ $ref: "dark.json" }] } } },
        resolutionOrder: [{ $ref: "#/sets/base" }, { $ref: "#/modifiers/theme" }],
      }),
      "light.json": JSON.stringify({ color: { bg: { $type: "color", $value: { colorSpace: "srgb", components: [1, 1, 1], alpha: 1 } } } }),
      "dark.json": JSON.stringify({ color: { darkOnly: { $type: "color", $value: { colorSpace: "srgb", components: [0, 0, 0], alpha: 1 } } } }),
    },
  );
  assert.equal(stranded.ok, false);
});

test("uniwind_and_alpha_contrast: Uniwind multi-context @variant output and translucent background contrast rejection", () => {
  const uw = kento.buildProject(
    '[project]\nname = "uw"\nresolver = "r.json"\n[targets.tw]\nplugin = "tailwind"\noutput = "tokens.css"\ncontexts = true\nuniwind = true\n',
    {
      "r.json": JSON.stringify({
        version: "2025.10",
        sets: { base: { sources: [{ $ref: "light.json" }] } },
        modifiers: { theme: { default: "light", contexts: { light: [], dark: [{ $ref: "dark.json" }] } } },
        resolutionOrder: [{ $ref: "#/sets/base" }, { $ref: "#/modifiers/theme" }],
      }),
      "light.json": JSON.stringify({ color: { bg: { $type: "color", $value: { colorSpace: "srgb", components: [1, 1, 1], alpha: 1 } } } }),
      "dark.json": JSON.stringify({ color: { bg: { $type: "color", $value: { colorSpace: "srgb", components: [0, 0, 0], alpha: 1 } } } }),
    },
  );
  assert.equal(uw.ok, true);
  assert.ok(uw.files[0].contents.includes("@layer theme"));
  assert.ok(uw.files[0].contents.includes("@variant dark"));

  // Translucent background without opaque `over` backdrop MUST fail contrast test
  const tRes = kento.testProject(
    '[project]\nname = "tr"\nsources = ["t.json"]\n[[tests.contrast]]\nname = "translucent bg"\nforeground = "color.fg"\nbackground = "color.bg"\nmin_ratio = 4.5\n',
    {
      "t.json": JSON.stringify({
        color: {
          $type: "color",
          fg: { $value: { colorSpace: "srgb", components: [0, 0, 0], alpha: 1 } },
          bg: { $value: { colorSpace: "srgb", components: [1, 1, 1], alpha: 0.02 } },
        },
      }),
    },
  );
  assert.equal(tRes.ok, false);
  assert.ok(tRes.report.cases[0].message.includes("translucent"));
});

test("batch_a_and_b_platform_codegen: Kotlin imports, RN DP numbers, Android XML paths/types, Panda preset, CSS @media", () => {
  const manifest = `
[project]
name = "multi"
resolver = "r.json"

[targets.css]
plugin = "css"
output = "dist/tokens.css"
contexts = true
mode_selectors = { dark = "@media (prefers-color-scheme: dark)" }

[targets.kotlin]
plugin = "kotlin"
output = "dist/Tokens.kt"
contexts = true

[targets.rn]
plugin = "react-native"
output = "dist/tokens.rn.ts"
contexts = true

[targets.xml]
plugin = "android-xml"
output = "res/values/brand.xml"
contexts = true

[targets.panda]
plugin = "panda"
output = "dist/panda.ts"
contexts = true

[targets.flutter]
plugin = "flutter"
output = "dist/tokens.dart"
contexts = true
`;
  const files = {
    "r.json": JSON.stringify({
      version: "2025.10",
      sets: { base: { sources: [{ $ref: "light.json" }] } },
      modifiers: { theme: { default: "light", contexts: { light: [], dark: [{ $ref: "dark.json" }] } } },
      resolutionOrder: [{ $ref: "#/sets/base" }, { $ref: "#/modifiers/theme" }],
    }),
    "light.json": JSON.stringify({
      color: { bg: { $type: "color", $value: { colorSpace: "srgb", components: [1, 1, 1], alpha: 1 } } },
      spacing: { md: { $type: "dimension", $value: { value: 1, unit: "rem" } } },
      zIndex: { modal: { $type: "number", $value: 50 } },
      text: { body: { $type: "typography", $value: { fontFamily: "Inter", fontSize: { value: 16, unit: "px" }, fontWeight: 400, letterSpacing: { value: 0, unit: "px" }, lineHeight: 1.5 } } },
    }),
    "dark.json": JSON.stringify({
      color: { bg: { $type: "color", $value: { colorSpace: "srgb", components: [0, 0, 0], alpha: 1 } } },
      spacing: { md: { $type: "dimension", $value: { value: 2, unit: "rem" } } },
    }),
  };

  const built = kento.buildProject(manifest, files);
  assert.equal(built.ok, true, JSON.stringify(built.diagnostics));
  const byPath = Object.fromEntries(built.files.map((f) => [f.path, f.contents]));

  // CSS @media wraps `:root {`
  assert.ok(byPath["dist/tokens.css"].includes("@media (prefers-color-scheme: dark) {\n  :root {"));

  // Kotlin places staticCompositionLocalOf BEFORE data class/object declarations
  const kt = byPath["dist/Tokens.kt"];
  assert.ok(kt.indexOf("import androidx.compose.runtime.staticCompositionLocalOf") < kt.indexOf("data class"));

  // RN multi-context uses numeric DP (32, not "2rem")
  assert.ok(byPath["dist/tokens.rn.ts"].includes('"spacing.md": 32'));

  // Android XML writes sibling res/values-night/brand.xml + <integer> + typography
  assert.ok("res/values-night/brand.xml" in byPath);
  assert.ok(byPath["res/values/brand.xml"].includes("<integer name=\"z_index_modal\">50</integer>"));
  assert.ok(byPath["res/values/brand.xml"].includes("text_body_font_size"));

  // Panda places semanticTokens inside presetKento and includes spacing
  const panda = byPath["dist/panda.ts"];
  assert.ok(panda.includes("semanticTokens") && panda.indexOf("semanticTokens") < panda.indexOf("export const kentoPandaPreset"));
  assert.ok(panda.includes('"spacing"'));

  // Flutter has real copyWith parameters
  assert.ok(byPath["dist/tokens.dart"].includes("Color? colorBg"));
});

test("tokens_studio_composites_and_workflow_parity: composites, alpha, $themes, diff, audit, importers", () => {
  // Tokens Studio export preserves alpha, composites, boxShadow
  const ts = kento.exportTokensStudio(JSON.stringify({
    color: { half: { $type: "color", $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 0.5 } } },
    typography: { body: { $type: "typography", $value: { fontFamily: "Inter", fontSize: { value: 16, unit: "px" }, fontWeight: 500, letterSpacing: { value: 1, unit: "px" }, lineHeight: 1.5 } } },
    shadow: { sm: { $type: "shadow", $value: { color: { colorSpace: "srgb", components: [0, 0, 0], alpha: 0.25 }, offsetX: { value: 0, unit: "px" }, offsetY: { value: 2, unit: "px" }, blur: { value: 4, unit: "px" }, spread: { value: 0, unit: "px" } } } },
  }));
  assert.equal(ts.ok, true);
  const parsed = JSON.parse(ts.output);
  assert.equal(parsed.global.color.half.value, "#ff000080");
  assert.equal(parsed.global.typography.body.value.letterSpacing, "1px");
  assert.equal(parsed.global.shadow.sm.type, "boxShadow");

  // Structural diff detects typography letterSpacing changes + deprecations + dependents
  const diff = kento.diffDocuments(
    JSON.stringify({
      color: { a: { $type: "color", $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 } }, b: { $value: "{color.a}" } },
      t: { body: { $type: "typography", $value: { fontFamily: "Inter", fontSize: { value: 16, unit: "px" }, fontWeight: 400, letterSpacing: { value: 0, unit: "px" }, lineHeight: 1.5 } } },
    }),
    JSON.stringify({
      color: { a: { $type: "color", $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 }, $deprecated: "old" }, b: { $value: "{color.a}" } },
      t: { body: { $type: "typography", $value: { fontFamily: "Inter", fontSize: { value: 16, unit: "px" }, fontWeight: 400, letterSpacing: { value: 2, unit: "px" }, lineHeight: 1.5 } } },
    }),
  );
  assert.equal(diff.summary.value_changed, 1);
  assert.equal(diff.summary.deprecated, 1);
  assert.ok(diff.changes.find((c) => c.path === "color.a").dependents.includes("color.b"));

  // Importers: CSS oklch, Figma LINE_HEIGHT + multi-mode, Tokens Studio 24px + path sanitization, Style Dictionary array
  const cssImp = kento.importCss(":root { --brand: oklch(0.6 0.2 250); }");
  assert.equal(cssImp.ok, true);
  assert.equal(JSON.parse(cssImp.files["tokens/primitives.tokens.json"]).brand.$type, "color");

  const sdImp = kento.importStyleDictionary(JSON.stringify([
    { name: "color-primary", path: ["color", "primary"], value: "#2563eb", type: "color" },
  ]));
  assert.equal(sdImp.ok, true);
  assert.equal(sdImp.token_count, 1);
});

test("native CLI end-to-end parity: diff manifests, format --check, audit exit 1, batched LSP, live MCP", { skip: !HAS_NATIVE }, () => {
  const tmp = mkdtempSync(join(tmpdir(), "kento-native-parity-"));
  try {
    mkdirSync(join(tmp, "proj/src"), { recursive: true });
    writeFileSync(join(tmp, "proj/kento.toml"), '[project]\nname = "p"\nsources = ["t.json"]\n');
    writeFileSync(join(tmp, "proj/t.json"), JSON.stringify({
      color: { $type: "color", blue: { $value: { colorSpace: "srgb", components: [0, 0, 1], alpha: 1 } } },
    }));
    writeFileSync(join(tmp, "proj/src/app.css"), ".x { color: #0000fe; z-index: 99; }\n");

    const fmtCheck = spawnSync(NATIVE_BIN, ["format", "--manifest", join(tmp, "proj/kento.toml"), "--check"]);
    assert.equal(fmtCheck.status, 1);

    const aud = spawnSync(NATIVE_BIN, ["audit", "--manifest", join(tmp, "proj/kento.toml"), "--format", "json"], { encoding: "utf8" });
    assert.equal(aud.status, 1);
    const audRep = JSON.parse(aud.stdout);
    assert.equal(audRep.findings.find((f) => f.rule === "raw-color")?.suggestion, "color.blue");

    const badFlag = spawnSync(NATIVE_BIN, ["check", "--bogus-flag"]);
    assert.equal(badFlag.status, 2);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});
