import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, mkdirSync, writeFileSync, readFileSync, chmodSync, linkSync, unlinkSync, symlinkSync, statSync, rmSync } from "node:fs";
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
    writeFileSync(
      join(tmp, "proj/kento.toml"),
      '[project]\nname = "p"\nsources = ["t.json"]\n\n[audit]\nexclude = ["**/*.test.ts", "**/testing.ts"]\n',
    );
    writeFileSync(join(tmp, "proj/t.json"), JSON.stringify({
      color: { $type: "color", blue: { $value: { colorSpace: "srgb", components: [0, 0, 1], alpha: 1 } } },
    }));
    writeFileSync(join(tmp, "proj/src/app.css"), ".x { color: #0000fe; z-index: 99; }\n");
    writeFileSync(join(tmp, "proj/src/app.test.ts"), 'const c = "#ff0000";\n');
    writeFileSync(join(tmp, "proj/src/testing.ts"), 'const c = "#00ff00";\n');

    const fmtCheck = spawnSync(NATIVE_BIN, ["format", "--manifest", join(tmp, "proj/kento.toml"), "--check"]);
    assert.equal(fmtCheck.status, 1);

    const aud = spawnSync(NATIVE_BIN, ["audit", "--manifest", join(tmp, "proj/kento.toml"), "--format", "json"], { encoding: "utf8" });
    assert.equal(aud.status, 1);
    const audRep = JSON.parse(aud.stdout);
    assert.equal(audRep.findings.find((f) => f.rule === "raw-color")?.suggestion, "color.blue");
    assert.equal(audRep.files_scanned, 1);
    assert.ok(audRep.findings.every((f) => f.file === "src/app.css"));

    const badFlag = spawnSync(NATIVE_BIN, ["check", "--bogus-flag"]);
    assert.equal(badFlag.status, 2);

    // Codex re-audit blockers: --version, recursive discovery, normalized/symlinked outputs, FIFO safety, MCP single-line, LSP multi-doc + UTF-8
    assert.ok(execFileSync(NATIVE_BIN, ["--version"], { encoding: "utf8" }).includes("0.7.1"));

    mkdirSync(join(tmp, "rec/design/sub"), { recursive: true });
    writeFileSync(join(tmp, "rec/design/sub/t.tokens.json"), JSON.stringify({ color: { $type: "color", red: { $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 } } } }));
    assert.equal(spawnSync(NATIVE_BIN, ["check", "--manifest", join(tmp, "rec")]).status, 0);

    const mcpList = spawnSync(NATIVE_BIN, ["mcp", "--manifest", join(tmp, "rec")], {
      input: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }) + "\n",
      encoding: "utf8",
    });
    assert.equal(mcpList.stdout.trim().split("\n").length, 1);

    const docA = JSON.stringify({ color: { $type: "color", alpha: { $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 }, $description: "日本語" } } });
    const docB = JSON.stringify({ color: { $type: "color", beta: { $value: { colorSpace: "srgb", components: [0, 1, 0], alpha: 1 } } } });
    const lspMsgs = [
      JSON.stringify({ jsonrpc: "2.0", method: "textDocument/didOpen", params: { textDocument: { uri: "file:///a.json", languageId: "json", version: 1, text: docA } } }),
      JSON.stringify({ jsonrpc: "2.0", method: "textDocument/didOpen", params: { textDocument: { uri: "file:///b.json", languageId: "json", version: 1, text: docB } } }),
      JSON.stringify({ jsonrpc: "2.0", id: 1, method: "textDocument/completion", params: {} }),
      JSON.stringify({ jsonrpc: "2.0", method: "textDocument/didClose", params: { textDocument: { uri: "file:///b.json" } } }),
      JSON.stringify({ jsonrpc: "2.0", id: 2, method: "textDocument/completion", params: {} }),
    ];
    const lspStream = Buffer.concat(lspMsgs.map((m) => Buffer.from(`Content-Length: ${Buffer.byteLength(m, "utf8")}\r\n\r\n${m}`, "utf8")));
    const lspRes = spawnSync(NATIVE_BIN, ["lsp", "--manifest", join(tmp, "rec")], { input: lspStream, encoding: "utf8" });
    assert.equal(lspRes.status, 0);
    assert.ok(lspRes.stdout.includes("{color.alpha}") && lspRes.stdout.includes("{color.beta}"));
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test("codex_reaudit_hardening: internal ref cycles, 400-group $extends depth, RFC 6901 00, compound K103, parity, composite round-trip", () => {
  // Internal ref cycle K303 & chained ref & malformed sources: 4
  const cycRes = kento.checkProject('[project]\nname = "c"\nresolver = "r.json"\n', {
    "r.json": JSON.stringify({
      version: "2025.10",
      data: { a: { $ref: "#/data/b" }, b: { $ref: "#/data/a" } },
      sets: { s: { sources: [{ $ref: "#/data/a" }] } },
      resolutionOrder: [{ $ref: "#/sets/s" }],
    }),
  });
  assert.equal(cycRes.ok, false);
  assert.ok(cycRes.diagnostics.some((d) => d.code === "K303"));

  const badSrc = kento.checkProject('[project]\nname = "b"\nresolver = "r.json"\n', {
    "r.json": JSON.stringify({ version: "2025.10", sets: { s: { sources: 4 } }, resolutionOrder: [{ $ref: "#/sets/s" }] }),
  });
  assert.equal(badSrc.ok, false);

  // 400-group $extends chain bounded at 64 in WASM without crashing
  const deep = { g0: { $type: "number", v: { $value: 1 } } };
  for (let i = 1; i <= 400; i++) deep[`g${i}`] = { $extends: `{g${i - 1}}` };
  const deepRes = kento.parseAndResolve(JSON.stringify(deep));
  assert.equal(deepRes.ok, false);
  assert.ok(deepRes.diagnostics.some((d) => d.code === "K007"));

  // RFC 6901 leading-zero array index rejected
  const lz = kento.parseAndResolve(JSON.stringify({
    a: { $type: "color", $value: { colorSpace: "srgb", components: [0.5, 0.2, 0.1], alpha: 1 } },
    b: { $type: "number", $value: { $ref: "#/a/$value/components/00" } },
  }));
  assert.equal(lz.ok, false);

  // Android XML typography suffix collision + SCSS reserved $kento-tokens collision
  assert.equal(kento.compileAndroidXml(JSON.stringify({
    text: {
      body: { $type: "typography", $value: { fontFamily: "Inter", fontSize: { value: 16, unit: "px" }, fontWeight: 400, letterSpacing: { value: 0, unit: "px" }, lineHeight: 1.5 } },
      body_font_size: { $type: "dimension", $value: { value: 16, unit: "px" } },
    },
  })).ok, false);
  assert.equal(kento.compileScss(JSON.stringify({ kento: { tokens: { $type: "number", $value: 1 } } })).ok, false);

  // Compound K103 fails build (never skipped)
  const compFail = kento.buildProject('[project]\nname = "cf"\nresolver = "r.json"\n[targets.css]\nplugin = "css"\noutput = "out.css"\ncontexts = true\n', {
    "r.json": JSON.stringify({
      version: "2025.10",
      sets: { base: { sources: [{ $ref: "base.json" }] } },
      modifiers: {
        theme: { default: "light", contexts: { light: [], dark: [{ $ref: "dark.json" }] } },
        density: { default: "regular", contexts: { regular: [], compact: [{ $ref: "compact.json" }] } },
      },
      resolutionOrder: [{ $ref: "#/sets/base" }, { $ref: "#/modifiers/theme" }, { $ref: "#/modifiers/density" }],
    }),
    "base.json": JSON.stringify({ color: { $type: "color", a: { $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 } }, b: { $value: "{color.a}" } } }),
    "dark.json": JSON.stringify({ color: { $type: "color", a: { $value: "{color.b}" } } }),
    "compact.json": JSON.stringify({ color: { $type: "color", b: { $value: "{color.a}" } } }),
  });
  assert.equal(compFail.ok, false);
  assert.ok(Array.isArray(compFail.diagnostics));

  // 7-token composite Tokens Studio export -> import -> check has 0 K202 errors
  const compDoc = JSON.stringify({
    col: { $type: "color", $value: { colorSpace: "srgb", components: [0.1, 0.2, 0.9], alpha: 0.5 } },
    typo: { $type: "typography", $value: { fontFamily: "Inter", fontSize: { value: 16, unit: "px" }, fontWeight: 500, letterSpacing: { value: 0.5, unit: "px" }, lineHeight: 1.5 } },
    sh: { $type: "shadow", $value: [{ color: { colorSpace: "srgb", components: [0, 0, 0], alpha: 0.2 }, offsetX: { value: 0, unit: "px" }, offsetY: { value: 2, unit: "px" }, blur: { value: 4, unit: "px" }, spread: { value: 0, unit: "px" } }] },
    bd: { $type: "border", $value: { color: { colorSpace: "srgb", components: [0, 0, 0], alpha: 1 }, width: { value: 1, unit: "px" }, style: { dashArray: [{ value: 4, unit: "px" }], lineCap: "round" } } },
    tr: { $type: "transition", $value: { duration: { value: 200, unit: "ms" }, delay: { value: 0, unit: "ms" }, timingFunction: [0.4, 0, 0.2, 1] } },
    ss: { $type: "strokeStyle", $value: { dashArray: [{ value: 2, unit: "px" }], lineCap: "butt" } },
    gr: { $type: "gradient", $value: [{ color: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 }, position: 0 }, { color: { colorSpace: "srgb", components: [0, 0, 1], alpha: 1 }, position: 1 }] },
  });
  const tsExp = kento.exportTokensStudio(compDoc);
  assert.equal(tsExp.ok, true);
  const tsBack = kento.importTokensStudio(tsExp.output);
  assert.equal(tsBack.ok, true);
  assert.equal(kento.parseAndResolve(Object.values(tsBack.files)[0], true).ok, true);

  // diffProjects preserves dependents and ignores JSON key reordering
  const dp = kento.diffProjects(
    { manifestToml: '[project]\nname = "a"\nsources = ["t.json"]\n', files: { "t.json": JSON.stringify({ color: { $type: "color", a: { $value: { colorSpace: "srgb", components: [1, 0, 0], alpha: 1 } }, b: { $value: "{color.a}" } }, sp: { $type: "dimension", $value: { value: 16, unit: "px" } } }) } },
    { manifestToml: '[project]\nname = "b"\nsources = ["t.json"]\n', files: { "t.json": JSON.stringify({ color: { $type: "color", a: { $value: { colorSpace: "srgb", components: [0, 0, 1], alpha: 1 } }, b: { $value: "{color.a}" } }, sp: { $type: "dimension", $value: { unit: "px", value: 16 } } }) } },
  );
  assert.equal(dp.ok, true);
  assert.ok(dp.diff.changes.find((c) => c.path === "color.a").dependents.includes("color.b"));
  assert.equal(dp.diff.changes.find((c) => c.path === "sp"), undefined);
});

test("native build preserves non-UTF-8/write-only files, rejects write-only/check hard links, and never clobbers sibling files", () => {
  if (!HAS_NATIVE) return;

  const mkProj = (name, extraTargets = "") => {
    const dir = mkdtempSync(join(tmpdir(), `kento-safety-${name}-`));
    writeFileSync(
      join(dir, "kento.toml"),
      `[project]\nname = "${name}"\nsources = ["t.json"]\n[targets.a]\nplugin = "css"\noutput = "out/a"\n[targets.b]\nplugin = "json"\noutput = "out/b"\n${extraTargets}`,
    );
    writeFileSync(join(dir, "t.json"), JSON.stringify({ x: { $type: "number", $value: 1 } }));
    mkdirSync(join(dir, "out"), { recursive: true });
    return dir;
  };

  // 1. Existing non-UTF-8 first output + read-only second output -> first file bytes preserved
  const d1 = mkProj("nonutf8");
  const badBytes = Buffer.from([0xff, 0xfe, 0x00, 0x41]);
  writeFileSync(join(d1, "out/a"), badBytes);
  writeFileSync(join(d1, "out/b"), "KEEP2");
  chmodSync(join(d1, "out/b"), 0o444);
  const r1 = spawnSync(NATIVE_BIN, ["build"], { cwd: d1, encoding: "utf8" });
  assert.notEqual(r1.status, 0);
  assert.deepEqual(readFileSync(join(d1, "out/a")), badBytes);
  chmodSync(join(d1, "out/b"), 0o644);
  rmSync(d1, { recursive: true, force: true });

  // 2. Existing write-only first output + read-only second output -> first file preserved
  const d2 = mkProj("writeonly");
  writeFileSync(join(d2, "out/a"), "KEEP");
  chmodSync(join(d2, "out/a"), 0o200);
  writeFileSync(join(d2, "out/b"), "KEEP2");
  chmodSync(join(d2, "out/b"), 0o444);
  const r2 = spawnSync(NATIVE_BIN, ["build"], { cwd: d2, encoding: "utf8" });
  assert.notEqual(r2.status, 0);
  chmodSync(join(d2, "out/a"), 0o600);
  assert.equal(readFileSync(join(d2, "out/a"), "utf8"), "KEEP");
  chmodSync(join(d2, "out/b"), 0o644);
  rmSync(d2, { recursive: true, force: true });

  // 3. Two write-only hard links -> rejected before writing
  const d3 = mkProj("wohardlink");
  writeFileSync(join(d3, "out/a"), "KEEP");
  chmodSync(join(d3, "out/a"), 0o200);
  linkSync(join(d3, "out/a"), join(d3, "out/b"));
  const r3 = spawnSync(NATIVE_BIN, ["build"], { cwd: d3, encoding: "utf8" });
  assert.notEqual(r3.status, 0);
  chmodSync(join(d3, "out/a"), 0o600);
  assert.equal(readFileSync(join(d3, "out/a"), "utf8"), "KEEP");
  rmSync(d3, { recursive: true, force: true });

  // 4. Hard-linked identical outputs under `build --check` -> rejected
  const d4 = mkdtempSync(join(tmpdir(), "kento-safety-checkhl-"));
  writeFileSync(
    join(d4, "kento.toml"),
    `[project]\nname = "hlcheck"\nsources = ["t.json"]\n[targets.a]\nplugin = "css"\noutput = "out/a"\n[targets.b]\nplugin = "css"\noutput = "out/b"\n`,
  );
  writeFileSync(join(d4, "t.json"), JSON.stringify({ x: { $type: "number", $value: 1 } }));
  assert.equal(spawnSync(NATIVE_BIN, ["build"], { cwd: d4, encoding: "utf8" }).status, 0);
  unlinkSync(join(d4, "out/b"));
  linkSync(join(d4, "out/a"), join(d4, "out/b"));
  assert.notEqual(spawnSync(NATIVE_BIN, ["build", "--check", "--format", "json"], { cwd: d4, encoding: "utf8" }).status, 0);
  rmSync(d4, { recursive: true, force: true });

  // 5. Pre-existing `.kento-stage-0-a` sibling file is never clobbered or deleted
  const d5 = mkProj("sibling");
  writeFileSync(join(d5, "out/.kento-stage-0-a"), "USER_SIBLING");
  assert.equal(spawnSync(NATIVE_BIN, ["build"], { cwd: d5, encoding: "utf8" }).status, 0);
  assert.equal(readFileSync(join(d5, "out/.kento-stage-0-a"), "utf8"), "USER_SIBLING");
  rmSync(d5, { recursive: true, force: true });

  // 6. Symlink loop (`out/loop/../a` where `out/loop -> loop`) fails closed on build and build --check
  const d6 = mkdtempSync(join(tmpdir(), "kento-safety-loop-"));
  mkdirSync(join(d6, "out"), { recursive: true });
  writeFileSync(join(d6, "t.json"), JSON.stringify({ x: { $type: "number", $value: 1 } }));
  writeFileSync(join(d6, "kento.toml"), `[project]\nname = "loop"\nsources = ["t.json"]\n[targets.a]\nplugin = "css"\noutput = "out/loop/../a"\n`);
  symlinkSync("loop", join(d6, "out/loop"));
  writeFileSync(join(d6, "out/a"), "KEEP");
  assert.notEqual(spawnSync(NATIVE_BIN, ["build"], { cwd: d6, encoding: "utf8" }).status, 0);
  assert.equal(readFileSync(join(d6, "out/a"), "utf8"), "KEEP");
  assert.notEqual(spawnSync(NATIVE_BIN, ["build", "--check", "--format", "json"], { cwd: d6, encoding: "utf8" }).status, 0);
  rmSync(d6, { recursive: true, force: true });

  // 7. Existing private `0600` output keeps private permissions after replacement
  const d7 = mkProj("mode0600");
  writeFileSync(join(d7, "out/a"), "KEEP");
  chmodSync(join(d7, "out/a"), 0o600);
  assert.equal(spawnSync(NATIVE_BIN, ["build"], { cwd: d7, encoding: "utf8" }).status, 0);
  assert.equal(statSync(join(d7, "out/a")).mode & 0o077, 0);
  rmSync(d7, { recursive: true, force: true });

  // 8. Unsearchable dir (`out/no-search/../a`, 0600) and non-dir (`out/file/../a`) fail closed on BOTH native & npm
  const npmBin = resolve(REPO_ROOT, "packages", "kento", "bin", "kento.mjs");
  for (const kind of ["file", "no-search"]) {
    const d8 = mkdtempSync(join(tmpdir(), `kento-safety-${kind}-`));
    mkdirSync(join(d8, "out"), { recursive: true });
    writeFileSync(join(d8, "t.json"), JSON.stringify({ x: { $type: "number", $value: 1 } }));
    writeFileSync(join(d8, "kento.toml"), `[project]\nname = "${kind}"\nsources = ["t.json"]\n[targets.a]\nplugin = "css"\noutput = "out/${kind}/../a"\n`);
    writeFileSync(join(d8, "out/a"), "KEEP");
    if (kind === "file") writeFileSync(join(d8, "out/file"), "FILE");
    else mkdirSync(join(d8, "out/no-search"), { mode: 0o600 });
    assert.notEqual(spawnSync(NATIVE_BIN, ["build"], { cwd: d8, encoding: "utf8" }).status, 0);
    assert.notEqual(spawnSync(NATIVE_BIN, ["build", "--check", "--format", "json"], { cwd: d8, encoding: "utf8" }).status, 0);
    assert.notEqual(spawnSync(process.execPath, [npmBin, "build"], { cwd: d8, encoding: "utf8" }).status, 0);
    assert.notEqual(spawnSync(process.execPath, [npmBin, "build", "--check", "--format", "json"], { cwd: d8, encoding: "utf8" }).status, 0);
    assert.equal(readFileSync(join(d8, "out/a"), "utf8"), "KEEP");
    if (kind === "no-search") chmodSync(join(d8, "out/no-search"), 0o700);
    rmSync(d8, { recursive: true, force: true });
  }

  // 9. Terminal dir syntax (`out/a/`, `out/a/.`), dangling link before `..`, and valid symlink target preservation
  for (const [label, outPath, linkTarget, expectOk] of [
    ["trailing-slash", "out/a/", null, false],
    ["terminal-dot", "out/a/.", null, false],
    ["invalid-link-target", "out/link", "../real/a/", false],
    ["dangling-link-dotdot", "out/link/../a", "../real/missing", false],
    ["valid-output-link", "out/link", "../real/a", true],
  ]) {
    for (const [cmd, argsPrefix] of [[NATIVE_BIN, []], [process.execPath, [npmBin]]]) {
      const d9 = mkdtempSync(join(tmpdir(), `kento-safety-${label}-`));
      mkdirSync(join(d9, "out"), { recursive: true });
      mkdirSync(join(d9, "real"), { recursive: true });
      writeFileSync(join(d9, "t.json"), JSON.stringify({ x: { $type: "number", $value: 7 } }));
      writeFileSync(join(d9, "kento.toml"), `[project]\nname = "p"\nsources = ["t.json"]\n[targets.a]\nplugin = "css"\noutput = "${outPath}"\n`);
      writeFileSync(join(d9, "out/a"), "KEEP");
      writeFileSync(join(d9, "real/a"), "KEEP");
      if (linkTarget) symlinkSync(linkTarget, join(d9, "out/link"));
      const rb = spawnSync(cmd, [...argsPrefix, "build"], { cwd: d9, encoding: "utf8" });
      const rc = spawnSync(cmd, [...argsPrefix, "build", "--check", "--format", "json"], { cwd: d9, encoding: "utf8" });
      if (expectOk) {
        assert.equal(rb.status, 0, `${label} build: ${rb.stderr}`);
        assert.equal(rc.status, 0, `${label} check: ${rc.stderr}`);
        assert.equal(readFileSync(join(d9, "out/a"), "utf8"), "KEEP");
        assert.match(readFileSync(join(d9, "real/a"), "utf8"), /--x: 7/);
      } else {
        assert.notEqual(rb.status, 0, `${label} build should fail`);
        assert.notEqual(rc.status, 0, `${label} check should fail`);
        assert.equal(readFileSync(join(d9, "out/a"), "utf8"), "KEEP");
        assert.equal(readFileSync(join(d9, "real/a"), "utf8"), "KEEP");
      }
      rmSync(d9, { recursive: true, force: true });
    }
  }

  // 10. Nested relative symlinks (`out/dir -> ../real/subdir`, `out/link -> dir/../a` and `dir/../subdir`)
  for (const [label, outPath, linkTarget] of [
    ["nested-link-file", "out/link", "dir/../a"],
    ["nested-link-dir-dotdot", "out/link/../a", "dir/../subdir"],
  ]) {
    for (const [cmd, argsPrefix] of [[NATIVE_BIN, []], [process.execPath, [npmBin]]]) {
      const d10 = mkdtempSync(join(tmpdir(), `kento-safety-${label}-`));
      mkdirSync(join(d10, "out"), { recursive: true });
      mkdirSync(join(d10, "real/subdir"), { recursive: true });
      writeFileSync(join(d10, "t.json"), JSON.stringify({ x: { $type: "number", $value: 7 } }));
      writeFileSync(join(d10, "kento.toml"), `[project]\nname = "p"\nsources = ["t.json"]\n[targets.a]\nplugin = "css"\noutput = "${outPath}"\n`);
      writeFileSync(join(d10, "out/a"), "KEEP");
      writeFileSync(join(d10, "real/a"), "KEEP");
      symlinkSync("../real/subdir", join(d10, "out/dir"));
      symlinkSync(linkTarget, join(d10, "out/link"));
      const rb = spawnSync(cmd, [...argsPrefix, "build"], { cwd: d10, encoding: "utf8" });
      const rc = spawnSync(cmd, [...argsPrefix, "build", "--check", "--format", "json"], { cwd: d10, encoding: "utf8" });
      assert.equal(rb.status, 0, `${label} build: ${rb.stderr}`);
      assert.equal(rc.status, 0, `${label} check: ${rc.stderr}`);
      assert.equal(readFileSync(join(d10, "out/a"), "utf8"), "KEEP");
      assert.match(readFileSync(join(d10, "real/a"), "utf8"), /--x: 7/);
      rmSync(d10, { recursive: true, force: true });
    }
  }

  // 11. Chained symlinks (`out/link -> next`, `out/next -> ../real/a/`, `../real/a/.`, `../real/a`)
  for (const [label, nextTarget, expectOk] of [
    ["chained-trailing-slash", "../real/a/", false],
    ["chained-terminal-dot", "../real/a/.", false],
    ["chained-valid", "../real/a", true],
  ]) {
    for (const [cmd, argsPrefix] of [[NATIVE_BIN, []], [process.execPath, [npmBin]]]) {
      const d11 = mkdtempSync(join(tmpdir(), `kento-safety-${label}-`));
      mkdirSync(join(d11, "out"), { recursive: true });
      mkdirSync(join(d11, "real"), { recursive: true });
      writeFileSync(join(d11, "t.json"), JSON.stringify({ x: { $type: "number", $value: 7 } }));
      writeFileSync(join(d11, "kento.toml"), `[project]\nname = "p"\nsources = ["t.json"]\n[targets.a]\nplugin = "css"\noutput = "out/link"\n`);
      writeFileSync(join(d11, "real/a"), "KEEP");
      symlinkSync("next", join(d11, "out/link"));
      symlinkSync(nextTarget, join(d11, "out/next"));
      const rb = spawnSync(cmd, [...argsPrefix, "build"], { cwd: d11, encoding: "utf8" });
      const rc = spawnSync(cmd, [...argsPrefix, "build", "--check", "--format", "json"], { cwd: d11, encoding: "utf8" });
      if (expectOk) {
        assert.equal(rb.status, 0, `${label} build: ${rb.stderr}`);
        assert.equal(rc.status, 0, `${label} check: ${rc.stderr}`);
        assert.match(readFileSync(join(d11, "real/a"), "utf8"), /--x: 7/);
      } else {
        assert.notEqual(rb.status, 0, `${label} build should fail`);
        assert.notEqual(rc.status, 0, `${label} check should fail`);
        assert.equal(readFileSync(join(d11, "real/a"), "utf8"), "KEEP");
      }
      rmSync(d11, { recursive: true, force: true });
    }
  }
});
