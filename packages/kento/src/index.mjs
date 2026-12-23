import wasmInit, {
  auditProject as wasmAuditProject,
  buildProject as wasmBuildProject,
  exportProject as wasmExportProject,
  checkBuildProject as wasmCheckBuildProject,
  checkColorContrast as wasmCheckColorContrast,
  checkColorContrastOver as wasmCheckColorContrastOver,
  checkProject as wasmCheckProject,
  compileAndroidXml as wasmCompileAndroidXml,
  compileCss as wasmCompileCss,
  compileDocs as wasmCompileDocs,
  compileDtcgBundle as wasmCompileDtcgBundle,
  compileFlutter as wasmCompileFlutter,
  compileKotlin as wasmCompileKotlin,
  compileLit as wasmCompileLit,
  compilePanda as wasmCompilePanda,
  compileReactNative as wasmCompileReactNative,
  compileScss as wasmCompileScss,
  compileStylex as wasmCompileStylex,
  compileSwift as wasmCompileSwift,
  compileTailwind as wasmCompileTailwind,
  compileTailwindV3 as wasmCompileTailwindV3,
  compileTypeScript as wasmCompileTypeScript,
  compileUnoCss as wasmCompileUnoCss,
  compileVanillaExtract as wasmCompileVanillaExtract,
  compositeColor as wasmCompositeColor,
  diffDocuments as wasmDiffDocuments,
  diffProjects as wasmDiffProjects,
  exportAuditManifest as wasmExportAuditManifest,
  exportFigma as wasmExportFigma,
  exportTokensStudio as wasmExportTokensStudio,
  fixDocument as wasmFixDocument,
  formatDocument as wasmFormatDocument,
  importCss as wasmImportCss,
  importFigma as wasmImportFigma,
  importStyleDictionary as wasmImportStyleDictionary,
  importTokensStudio as wasmImportTokensStudio,
  initSync,
  inspectProjectToken as wasmInspectProjectToken,
  lintProject as wasmLintProject,
  parseAndResolve as wasmParseAndResolve,
  renderAuditMarkdown as wasmRenderAuditMarkdown,
  renderAuditSarif as wasmRenderAuditSarif,
  renderAuditText as wasmRenderAuditText,
  renderDiffMarkdown as wasmRenderDiffMarkdown,
  renderLintMarkdown as wasmRenderLintMarkdown,
  renderTestMarkdown as wasmRenderTestMarkdown,
  resolveProject as wasmResolveProject,
  testProject as wasmTestProject,
} from "../dist/wasm/kento_wasm.js";

let initialized = false;

/**
 * Initialize the Kento WebAssembly runtime.
 *
 * - In browsers / bundlers: call `await init()` once (or pass custom WASM bytes/URL for Figma plugins).
 * - In Node.js / Bun: calling `await init()` automatically loads the bundled `.wasm` file from disk,
 *   or import from `@tamesystems/kento/node` for synchronous zero-setup usage.
 *
 * @param {Parameters<typeof wasmInit>[0]} [moduleOrPath]
 */
export async function init(moduleOrPath) {
  if (initialized) return;
  if (moduleOrPath !== undefined) {
    await wasmInit({ module_or_path: moduleOrPath });
    initialized = true;
    return;
  }

  // Detect Node.js / Bun environments where `fetch(new URL("file://..."))` may be unavailable.
  const isNodeLike =
    typeof process !== "undefined" &&
    Boolean(process.versions?.node || process.versions?.bun);

  if (isNodeLike) {
    const { readFileSync } = await import("node:fs");
    const wasmUrl = new URL("../dist/wasm/kento_wasm_bg.wasm", import.meta.url);
    initSync({ module: readFileSync(wasmUrl) });
    initialized = true;
    return;
  }

  await wasmInit();
  initialized = true;
}

/**
 * Synchronously initialize the Kento WebAssembly runtime from raw WASM bytes or a compiled `WebAssembly.Module`.
 * Ideal for Figma plugins or edge workers with bundled bytes.
 *
 * @param {BufferSource | WebAssembly.Module} bytesOrModule
 */
export function initFromBytes(bytesOrModule) {
  if (initialized) return;
  initSync({ module: bytesOrModule });
  initialized = true;
}

function ensureInitialized() {
  if (!initialized) {
    throw new Error(
      "Kento WASM runtime is not initialized. Call `await init()` (or import from `@tamesystems/kento/node`).",
    );
  }
}

function toJsonString(input) {
  return typeof input === "string" ? input : JSON.stringify(input);
}

/**
 * Parse, resolve, and validate a DTCG 2025.10 JSON document.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ strict?: boolean }} [options]
 */
export function parseAndResolve(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmParseAndResolve(toJsonString(tokens), Boolean(options.strict ?? true)),
  );
}

/**
 * Compile a DTCG 2025.10 document directly to CSS custom properties.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean }} [options]
 */
export function compileCss(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmCompileCss(
      toJsonString(tokens),
      Boolean(options.preserveReferences ?? true),
    ),
  );
}

/**
 * Compile a DTCG 2025.10 document directly to a typed TypeScript module.
 * @param {string | Record<string, unknown>} tokens
 */
export function compileTypeScript(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompileTypeScript(toJsonString(tokens)));
}

/**
 * Compile a DTCG 2025.10 document directly to a React Native `StyleSheet` module.
 * @param {string | Record<string, unknown>} tokens
 */
export function compileReactNative(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompileReactNative(toJsonString(tokens)));
}

/**
 * Compile a DTCG 2025.10 document directly to Tailwind CSS v4 `@theme` custom properties.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean }} [options]
 */
export function compileTailwind(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmCompileTailwind(
      toJsonString(tokens),
      Boolean(options.preserveReferences ?? true),
    ),
  );
}

/**
 * Compile a DTCG 2025.10 document directly to SwiftUI `Color`/`CGFloat`/`Font` tokens.
 * @param {string | Record<string, unknown>} tokens
 */
export function compileSwift(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompileSwift(toJsonString(tokens)));
}

/**
 * Compile a DTCG 2025.10 document directly to Kotlin / Jetpack Compose tokens.
 * @param {string | Record<string, unknown>} tokens
 */
export function compileKotlin(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompileKotlin(toJsonString(tokens)));
}

/**
 * Compile a DTCG 2025.10 document directly to a self-contained static HTML token catalog.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ title?: string }} [options]
 */
export function compileDocs(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(wasmCompileDocs(toJsonString(tokens), options.title));
}

/**
 * Export a DTCG 2025.10 document to Figma Variables REST API JSON.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean }} [options]
 */
export function exportFigma(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmExportFigma(
      toJsonString(tokens),
      Boolean(options.preserveReferences ?? true),
    ),
  );
}

/**
 * Compile DTCG 2025.10 tokens to Flutter / Dart constants.
 * @param {string | Record<string, unknown>} tokens
 */
export function compileFlutter(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompileFlutter(toJsonString(tokens)));
}

/**
 * Compile DTCG 2025.10 tokens to SCSS / Sass `!default` variables and `$kento-tokens` map.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean }} [options]
 */
export function compileScss(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmCompileScss(toJsonString(tokens), Boolean(options.preserveReferences)),
  );
}

/**
 * Compile DTCG 2025.10 tokens to Android XML `<resources>`.
 * @param {string | Record<string, unknown>} tokens
 */
export function compileAndroidXml(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompileAndroidXml(toJsonString(tokens)));
}

/**
 * Compile DTCG 2025.10 tokens to a Tailwind CSS v3 TypeScript preset.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean }} [options]
 */
export function compileTailwindV3(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmCompileTailwindV3(
      toJsonString(tokens),
      Boolean(options.preserveReferences),
    ),
  );
}

/**
 * Compile DTCG 2025.10 tokens to Meta StyleX `defineVars`.
 * @param {string | Record<string, unknown>} tokens
 */
export function compileStylex(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompileStylex(toJsonString(tokens)));
}

/**
 * Compile DTCG 2025.10 tokens to vanilla-extract `createThemeContract` + `createTheme`.
 * @param {string | Record<string, unknown>} tokens
 */
export function compileVanillaExtract(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompileVanillaExtract(toJsonString(tokens)));
}

/**
 * Export DTCG 2025.10 tokens to Tokens Studio JSON.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean, rootKey?: string }} [options] `rootKey` writes
 *   every `$root` token as that child key of its group (`color.blue.DEFAULT`), which is what
 *   lets a token that is also a group be exported; see `importTokensStudio`.
 */
export function exportTokensStudio(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmExportTokensStudio(
      toJsonString(tokens),
      Boolean(options.preserveReferences ?? true),
      options.rootKey ?? undefined,
    ),
  );
}

/**
 * Compile DTCG 2025.10 tokens to a Web Components / Lit Constructable `CSSStyleSheet` ES module.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean }} [options]
 */
export function compileLit(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmCompileLit(toJsonString(tokens), Boolean(options.preserveReferences ?? true)),
  );
}

/**
 * Compile DTCG 2025.10 tokens into a canonical standalone DTCG 2025.10 single-file bundle.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean }} [options]
 */
export function compileDtcgBundle(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmCompileDtcgBundle(
      toJsonString(tokens),
      Boolean(options.preserveReferences ?? true),
    ),
  );
}

/**
 * Compile DTCG 2025.10 tokens to a Panda CSS `tokens` + `semanticTokens` preset.
 * @param {string | Record<string, unknown>} tokens
 */
export function compilePanda(tokens) {
  ensureInitialized();
  return JSON.parse(wasmCompilePanda(toJsonString(tokens)));
}

/**
 * Compile DTCG 2025.10 tokens to a typed UnoCSS preset.
 * @param {string | Record<string, unknown>} tokens
 * @param {{ preserveReferences?: boolean }} [options]
 */
export function compileUnoCss(tokens, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmCompileUnoCss(toJsonString(tokens), Boolean(options.preserveReferences)),
  );
}

/**
 * Import a Figma Variables REST API JSON export into canonical DTCG 2025.10 virtual project files.
 * @param {string | Record<string, unknown>} figmaPayload
 * @param {{ roles?: boolean }} [options] `roles` reads variable names as whole words, lets
 *   scopes decide a type before the name (effect and paragraph-indent scopes are lengths), and
 *   gives variables linked by aliases one type. Off by default.
 */
export function importFigma(figmaPayload, options = {}) {
  ensureInitialized();
  return JSON.parse(wasmImportFigma(toJsonString(figmaPayload), Boolean(options?.roles)));
}

/**
 * Import a legacy or mixed Tokens Studio JSON export into canonical DTCG 2025.10 virtual project files.
 * @param {string | Record<string, unknown>} tokensStudioPayload
 * @param {{ rootKey?: string }} [options] `rootKey` is the child key that stands for a group's
 *   `$root` token, as `exportProject(..., { rootKey })` wrote it: a token at that key becomes
 *   `$root` again and references to it follow.
 */
export function importTokensStudio(tokensStudioPayload, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmImportTokensStudio(toJsonString(tokensStudioPayload), options?.rootKey ?? undefined),
  );
}

/**
 * Import CSS custom properties (`--*`) into canonical DTCG 2025.10 virtual project files.
 * @param {string} rawCss
 * @param {{ roles?: boolean }} [options] `roles` reads property names as whole words. Off by
 *   default.
 */
export function importCss(rawCss, options = {}) {
  ensureInitialized();
  return JSON.parse(wasmImportCss(String(rawCss), Boolean(options?.roles)));
}

/**
 * Import a Style Dictionary v3/v4 JSON document into canonical DTCG 2025.10 virtual project files.
 * @param {string | Record<string, unknown>} sdPayload
 */
export function importStyleDictionary(sdPayload) {
  ensureInitialized();
  return JSON.parse(wasmImportStyleDictionary(toJsonString(sdPayload)));
}

/**
 * Compute a semantic diff and suggested SemVer bump between two DTCG JSON documents.
 * @param {string | Record<string, unknown>} base
 * @param {string | Record<string, unknown>} head
 */
export function diffDocuments(base, head) {
  ensureInitialized();
  return JSON.parse(wasmDiffDocuments(toJsonString(base), toJsonString(head)));
}

/**
 * Canonically format a DTCG 2025.10 JSON document.
 * @param {string | Record<string, unknown>} tokens
 */
export function formatDocument(tokens) {
  ensureInitialized();
  return JSON.parse(wasmFormatDocument(toJsonString(tokens)));
}

/**
 * Mechanically autofix real-world DTCG spec deviations in a token JSON document.
 * @param {string | Record<string, unknown>} tokens
 */
export function fixDocument(tokens) {
  ensureInitialized();
  return JSON.parse(wasmFixDocument(toJsonString(tokens)));
}

/**
 * Evaluate WCAG contrast ratio and AA/AAA compliance between two DTCG color objects.
 * Translucent foregrounds are automatically alpha-composited onto the background.
 * When `background` is a translucent fill (e.g. a tonal button wash), pass `over`
 * to composite `background` onto an opaque surface first.
 * @param {string | Record<string, unknown>} foreground
 * @param {string | Record<string, unknown>} background
 * @param {string | Record<string, unknown>} [over]
 */
export function checkColorContrast(foreground, background, over) {
  ensureInitialized();
  if (over !== undefined && over !== null) {
    return JSON.parse(
      wasmCheckColorContrastOver(
        toJsonString(foreground),
        toJsonString(background),
        toJsonString(over),
      ),
    );
  }
  return JSON.parse(
    wasmCheckColorContrast(toJsonString(foreground), toJsonString(background)),
  );
}

/**
 * Alpha-composite a source DTCG color over a backdrop color in sRGB (`source-over`).
 * @param {string | Record<string, unknown>} foreground
 * @param {string | Record<string, unknown>} background
 */
export function compositeColor(foreground, background) {
  ensureInitialized();
  return JSON.parse(
    wasmCompositeColor(toJsonString(foreground), toJsonString(background)),
  );
}

/**
 * Validate and resolve an entire multi-file Kento project (`kento.toml` + virtual files map).
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {Record<string, string>} [contexts]
 */
export function checkProject(manifestToml, files, contexts = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmCheckProject(
      manifestToml,
      JSON.stringify(files),
      JSON.stringify(contexts),
    ),
  );
}

/**
 * Resolve an entire multi-file Kento project for a given modifier context map.
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {Record<string, string>} [contexts]
 */
export function resolveProject(manifestToml, files, contexts = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmResolveProject(
      manifestToml,
      JSON.stringify(files),
      JSON.stringify(contexts),
    ),
  );
}

/**
 * Compile all configured targets in `kento.toml` (CSS, TypeScript, React Native StyleSheet, JSON) in memory.
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {Record<string, string>} [contexts]
 */
export function buildProject(manifestToml, files, contexts = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmBuildProject(
      manifestToml,
      JSON.stringify(files),
      JSON.stringify(contexts),
    ),
  );
}

/**
 * Build one checked interop document for a project. The project's configured targets do not
 * run: the response's only file is the document, and `ok` is false (with diagnostics) when
 * the export would lose tokens or a context does not resolve.
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {"figma" | "tokens-studio"} format
 * @param {Record<string, string>} [contexts]
 * @param {{ rootKey?: string }} [options] `rootKey` (`tokens-studio` only) writes every `$root`
 *   token as that child key of its group, e.g. `color.blue.$root` as `color.blue.DEFAULT`.
 *   Without it a `$root` beside child tokens fails the export.
 */
export function exportProject(manifestToml, files, format, contexts = {}, options = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmExportProject(
      manifestToml,
      JSON.stringify(files),
      JSON.stringify(contexts),
      format,
      options?.rootKey ?? undefined,
    ),
  );
}

/**
 * Inspect a single token's resolved value, alias chain, and transitive dependents in a project.
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {string} tokenPath
 * @param {Record<string, string>} [contexts]
 */
export function inspectProjectToken(
  manifestToml,
  files,
  tokenPath,
  contexts = {},
) {
  ensureInitialized();
  return JSON.parse(
    wasmInspectProjectToken(
      manifestToml,
      JSON.stringify(files),
      tokenPath,
      JSON.stringify(contexts),
    ),
  );
}

/**
 * Run validation and built-in policy lints against a multi-file Kento project.
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {Record<string, string>} [contexts]
 */
export function lintProject(manifestToml, files, contexts = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmLintProject(
      manifestToml,
      JSON.stringify(files),
      JSON.stringify(contexts),
    ),
  );
}

/**
 * Compute a semantic diff and SemVer bump between two multi-file Kento projects.
 * @param {{ manifestToml: string, files: Record<string, string>, contexts?: Record<string, string> }} base
 * @param {{ manifestToml: string, files: Record<string, string>, contexts?: Record<string, string> }} head
 */
export function diffProjects(base, head) {
  ensureInitialized();
  return JSON.parse(
    wasmDiffProjects(
      base.manifestToml,
      JSON.stringify(base.files),
      head.manifestToml,
      JSON.stringify(head.files),
      JSON.stringify(base.contexts ?? {}),
      JSON.stringify(head.contexts ?? {}),
    ),
  );
}

/**
 * Run declarative `[tests]` assertions (context parity, WCAG contrast, contracts) on a virtual project.
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {Record<string, string>} [contexts]
 */
export function testProject(manifestToml, files, contexts = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmTestProject(
      manifestToml,
      JSON.stringify(files),
      JSON.stringify(contexts),
    ),
  );
}

/**
 * Render a `SemanticDiff` object as a GitHub-Flavored Markdown PR impact report.
 * @param {string} baseLabel
 * @param {string} headLabel
 * @param {Record<string, unknown>} diff
 */
export function renderDiffMarkdown(baseLabel, headLabel, diff) {
  ensureInitialized();
  return wasmRenderDiffMarkdown(baseLabel, headLabel, toJsonString(diff));
}

/**
 * Render a `TestReport` object as a GitHub-Flavored Markdown table.
 * @param {Record<string, unknown>} report
 */
export function renderTestMarkdown(report) {
  ensureInitialized();
  return wasmRenderTestMarkdown(toJsonString(report));
}

/**
 * Render a `Diagnostic[]` array as a GitHub-Flavored Markdown lint report.
 * @param {unknown[]} diagnostics
 */
export function renderLintMarkdown(diagnostics) {
  ensureInitialized();
  return wasmRenderLintMarkdown(toJsonString(diagnostics));
}

/**
 * Compile all configured targets in memory and compare against an existing output map without mutating anything.
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {Record<string, string>} existingOutputs
 * @param {Record<string, string>} [contexts]
 */
export function checkBuildProject(
  manifestToml,
  files,
  existingOutputs,
  contexts = {},
) {
  ensureInitialized();
  return JSON.parse(
    wasmCheckBuildProject(
      manifestToml,
      JSON.stringify(files),
      JSON.stringify(existingOutputs),
      JSON.stringify(contexts),
    ),
  );
}

/**
 * Export the resolved `AuditManifest` for a virtual Kento project (used by `kento audit` and `@tamesystems/kento/lint`).
 * @param {string} manifestToml
 * @param {Record<string, string>} files
 * @param {Record<string, string>} [contexts]
 */
export function exportAuditManifest(manifestToml, files, contexts = {}) {
  ensureInitialized();
  return JSON.parse(
    wasmExportAuditManifest(
      manifestToml,
      JSON.stringify(files),
      JSON.stringify(contexts),
    ),
  );
}

/**
 * Audit a virtual map of application source files (`relativePath -> contents`) against a virtual Kento project.
 * @param {string} manifestToml
 * @param {Record<string, string>} tokenFiles
 * @param {Record<string, string>} sourceFiles
 * @param {{ contexts?: Record<string, string>, report_unused?: boolean, reportUnused?: boolean, baseline?: { version: number, entries: string[] } | null }} [options]
 */
export function auditProject(
  manifestToml,
  tokenFiles,
  sourceFiles,
  options = {},
) {
  ensureInitialized();
  const normalizedOpts = {
    contexts: options.contexts ?? {},
    report_unused: Boolean(options.report_unused ?? options.reportUnused ?? false),
    baseline: options.baseline ?? null,
  };
  return JSON.parse(
    wasmAuditProject(
      manifestToml,
      JSON.stringify(tokenFiles),
      JSON.stringify(sourceFiles),
      JSON.stringify(normalizedOpts),
    ),
  );
}

/**
 * Render an `AuditReport` as human-readable terminal text.
 * @param {Record<string, unknown>} report
 */
export function renderAuditText(report) {
  ensureInitialized();
  return wasmRenderAuditText(toJsonString(report));
}

/**
 * Render an `AuditReport` as a GitHub-Flavored Markdown table.
 * @param {Record<string, unknown>} report
 */
export function renderAuditMarkdown(report) {
  ensureInitialized();
  return wasmRenderAuditMarkdown(toJsonString(report));
}

/**
 * Render an `AuditReport` as a SARIF 2.1.0 JSON string.
 * @param {Record<string, unknown>} report
 */
export function renderAuditSarif(report) {
  ensureInitialized();
  return wasmRenderAuditSarif(toJsonString(report));
}
