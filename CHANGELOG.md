# Changelog

All notable changes to Kento are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.0] - 2026-12-12

### Added

- **Unified Multi-Axis Resolved IR (`MultiAxisIR`)**:
  - Shared multi-context / multi-axis intermediate representation across all built-in targets, `kento test`, `kento audit`, and WebAssembly (`kento-wasm`), resolving single-axis slices once per build and automatically detecting invariant tokens and non-orthogonal compound interactions.
  - Eliminated duplicated multi-context dispatch and test-runner code between native CLI and WebAssembly builds.
- **First-Class Multi-Context & Multi-Axis Codegen for TypeScript, React Native, and CSS**:
  - **TypeScript (`contexts = true`, `css_vars = true`)**: emits strongly-typed `tokens`, `invariantTokens`, `themes`, per-axis `axes`, `defaultTheme`, `defaultContexts`, `compoundOverrides`, `resolveTokens(selection)`, `contextAttributes(selection)`, union types, and prefix-aware `cssVarNames`, `cssVars` (`var(--<prefix>-...)`), and `cssVar(token)` helpers.
  - **React Native (`contexts = true`)**: emits `tokens`, `invariantTokens`, `themes`, per-axis `axes`, `defaultContexts`, `compoundOverrides`, `resolveTokens(selection)`, and `createStyles(themeOrContexts)` with full RN lowering (gamut-mapped `#rrggbb` / `rgba(...)` colors, configurable `rem_base` numeric dp, numeric durations & `zIndex`, and RN shadow objects with accurate zero-elevation handling).
  - **Multi-Axis CSS / Tailwind**: emits independent orthogonal per-axis selectors without combinatorial explosion, and automatically emits compound selector blocks (supporting explicit compound `mode_selectors` like `"theme=dark,density=hmi"`, composed selectors, and nested `@media` rules) only when axes interact non-orthogonally.
  - **Multi-Axis `kento test` Filters**: supports single-axis filters (e.g. `contexts = ["theme=high-contrast"]` for WCAG AAA `7.0:1`) and compound conjunction filters (`contexts = ["theme=high-contrast,density=hmi"]`) on both `[[tests.contrast]]` and `[[tests.require]]`.
- **Codebase-to-Token Enforcement (`kento audit` & `@tamesystems/kento/lint`)**:
  - New `kento audit` CLI command (native & `npx kento`), `[audit]` configuration in `kento.toml`, and `auditProject` / `auditDirectory` / `exportAuditManifest` APIs.
  - Flags raw color literals (`#hex`, `rgb()`, `rgba()`, `hsl()`, `oklch()`, etc.) with perceptual `OKLab` (`ΔE_OK`) closest-token suggestions, raw/off-scale `fontSize` literals, raw `zIndex` numbers, and broken or deprecated `var(--<prefix>-...)` references across `.ts`, `.tsx`, `.js`, `.jsx`, `.css`, and `.scss` (including top-level SCSS `$var` declarations), while automatically ignoring Kento-generated outputs, test files, SVG/data URIs, URLs, CSS ID selectors, allowlists, and `kento-audit-ignore` directives.
  - Supports `--unused` (with transitive alias closure), `--write-baseline` / `--baseline` incremental ratchet mode, and `text`, `json`, `sarif` (SARIF 2.1.0), and `markdown` output formats.
  - Added zero-dependency `@tamesystems/kento/lint` plugin (`createKentoLintPlugin`, `kentoLintPlugin`, `rules`, `configs.recommended`) compatible with both Oxlint JS plugins and ESLint flat config (`no-raw-color`, `no-raw-font-size`, `no-raw-z-index`, `no-invalid-css-var`).
- **Built-In CI Drift Gate (`kento build --check` & `checkBuild`)**:
  - Compares freshly generated target outputs against existing files on disk (or in memory) without mutating disk, reporting `up_to_date`, `stale`, and `missing` files clearly and exiting non-zero on drift.
- **Color Perceptual Distance & CSS Color Literal Parser (`kento-color`)**:
  - Added `ColorValue::to_oklab`, `ColorValue::delta_e_ok`, `ColorValue::perceptual_distance`, and `ColorValue::parse_css`.

## [0.3.0] - 2026-12-10

### Added

- **2 New Importers (4 Total)**:
  - **CSS Custom Properties (`kento import css` / `importCss`)**: parses `--custom-property` declarations across `:root`, `[data-theme]`, class selectors, and `@media (prefers-color-scheme: dark)` blocks into strict DTCG 2025.10 tokens, preserving `var(--...)` aliases, CSS Color 4 (`#hex`, `rgb()`, `hsl()`, `oklch()`, `color(display-p3 ...)`), dimensions, durations, font weights, and multi-mode resolvers.
  - **Style Dictionary v3/v4 (`kento import style-dictionary` / `importStyleDictionary`)**: migrates legacy `value`/`type`/`comment` and CTI-inferred trees (`color`, `size`/`spacing`, `font`, `time`, `shadow`, `border`) with `{alias}` preservation into strict DTCG 2025.10.
- **4 New Built-In Targets (21 Total)**:
  - **Lit / Web Components Constructable Stylesheets (`lit` / `css-sheet`)**: emits `export const tokens = new CSSStyleSheet();` with `:host` / `:host([data-theme=...])` scopes for Shadow DOM design systems.
  - **Canonical DTCG Bundle (`dtcg-bundle`)**: merges multi-file, `$extends`, and resolver-ordered sources into a single distributable DTCG 2025.10 JSON artifact with alias and metadata preservation.
  - **Panda CSS Preset (`panda`)**: emits `definePreset(...)` with `theme.tokens` and multi-context `theme.semanticTokens` (`_dark`, `_highContrast`, etc.).
  - **UnoCSS Preset (`unocss`)**: emits a typed UnoCSS preset (`theme.colors`, `spacing`, `borderRadius`, `fontSize`, `fontFamily`, `boxShadow`) wired to CSS variables or resolved values.
- **Modern CSS & SCSS Upgrades**:
  - CSS Color 5 `light_dark = true` (`color-scheme: light dark;` + `light-dark(<light>, <dark>)`) for two-context light/dark themes.
  - `base_selector` customization (`:root`, `:host`, `[data-theme]`, etc.) across CSS & Tailwind.
  - CSS Houdini `register_properties = true` (`@property --token { syntax; inherits; initial-value; }`) for animatable color, dimension, and number tokens.
  - SCSS `mixins = true` (`@mixin kento-theme-<context>`) for scoped Sass theming.
- **Fluid Dimensions & Forced-Colors Extensions**:
  - `$extensions["org.kento.fluid"]` compiles explicit or viewport-interpolated fluid typography & spacing into CSS `clamp(min, preferred, max)`.
  - `$extensions["org.kento.forcedColors"]` emits `@media (forced-colors: active)` overrides validated against CSS Color 4 System Colors (`Canvas`, `CanvasText`, `LinkText`, `Highlight`, `ButtonText`, etc.).
- **Multi-Context Native Targets**:
  - **SwiftUI (`swift`)**: emits a multi-context `KentoTheme` struct with `static let light` / `dark` presets and dynamic `adaptiveColor(light:dark:)` helpers.
  - **Kotlin / Jetpack Compose (`kotlin`)**: emits `@Immutable data class KentoTheme` + `CompositionLocalProvider` (`LocalKentoTheme`) with per-context instances.
  - **iOS Asset Catalog (`xcassets`)**: supports combined `luminosity: dark` + `contrast: high` appearance sets alongside `dark` and `high-contrast`.
- **Expanded Real-World DTCG 2025.10 Corpus (24 Design Systems, 9,645 Tokens)**:
  - Added 17 production design system ports to `examples/real-world/` and the live Playground: Vercel Geist, Porsche v3, Red Hat UX, Visa Nova, Palantir Blueprint, Cisco Momentum, eBay Evo, VMware Clarity, HashiCorp Helios, Workday Canvas, Adobe Spectrum 2, Dell DDS, JSTOR Pharos, Instructure UI, USWDS, Salesforce Lightning (SLDS), and GOV.UK.

## [0.2.1] - 2026-12-10

### Changed

- **Redesigned Generated HTML Token Catalog (`kento docs` / `plugin = "docs"`)**:
  - Zero-dependency, self-contained 3-column documentation portal inspired by Scalar, Fumadocs, Mintlify, and Fern: left Group & Type navigation tree, grouped main reference with visual color swatch cards & Table toggle, and a right sticky Token Inspector.
  - Added `⌘K` / `/` command palette, 4×2 multi-platform copyable code tabs (`CSS`, `TW v4`, `TS`, `RN`, `Swift`, `Kotlin`, `Flutter`, `SCSS`), clickable alias lineage & blast-radius dependents, interactive **Across Contexts** switcher, inline SVG cubic-bezier plots, and light/dark UI support with responsive mobile card layouts.
- **Fixed** translucent color contrast badges in generated docs to use alpha-composited WCAG 2.1 contrast (`contrast_ratio_over`) with checkerboard swatch previews.

## [0.2.0] - 2026-12-10

### Added

- **8 New Built-In Targets (17 Total)**
  - **Flutter / Dart (`flutter`)**: `Color(0xAARRGGBB)`, `double` (scaled by `rem_base`), `FontWeight`, `TextStyle`, `BoxShadow`, `Duration`, `Cubic`, plus multi-context `ThemeExtension<KentoTheme>` with `copyWith` & `lerp`.
  - **SCSS / Sass (`scss`)**: `!default` variables with alias preservation, `$kento-tokens`, and multi-context `$kento-themes` map.
  - **Android XML Resources (`android-xml`)**: `<color>`, `<dimen>` (`dp`/`sp`), `<integer>`, `<string>`, plus automatic `values-night/` and `values-<ctx>/` override files.
  - **iOS Asset Catalog (`xcassets`)**: `Contents.json` + `<Name>.colorset/Contents.json` with native `display-p3` wide-gamut colors and automatic `luminosity: dark` / `contrast: high` appearances.
  - **Tailwind CSS v3 Preset (`tailwind-v3`)**: typed `kentoPreset` (`theme.extend`) with optional `preserve_references` CSS variable bindings.
  - **StyleX (`stylex`) & vanilla-extract (`vanilla-extract`)**: `stylex.defineVars` + `stylex.createTheme`, and `createThemeContract` + `createTheme` across all modifier contexts.
  - **Bidirectional Tokens Studio Export (`tokens-studio` & `kento export tokens-studio`)**: multi-set JSON export (`$themes`, `$metadata.tokenSetOrder`) with full round-trip compatibility into `kento import tokens-studio`.
- **Uniwind `@variant` Support on Tailwind v4 (`uniwind = true`)**: splits invariant tokens into `@theme` and emits all context-varying tokens inside `@layer theme { :root { @variant dark { … } @variant light { … } } }` (with `mode_selectors` and `gamut_fallbacks` support).
- **Alpha-Composited WCAG 2.1 Contrast**:
  - Added Porter-Duff `source-over` compositing (`ColorValue::composite_over`, `contrast_ratio_over`, WASM `compositeColor`, `checkColorContrast(fg, bg, over?)`).
  - `[[tests.contrast]]` and MCP `check_contrast` automatically composite translucent foregrounds onto surfaces and support `over = "<surface.token>"` for translucent tonal fills painted over opaque surfaces.
- **WASM CLI `-V` / `--version`** flag support in `@tamesystems/kento`.

## [0.1.1] - 2026-12-10

### Fixed

- Normalized `@tamesystems/kento` `package.json` `bin` path (`bin/kento.mjs`) and enabled zero-secret GitHub Actions OIDC Trusted Publishing with Sigstore SLSA v1 provenance.

## [0.1.0] - 2026-12-10

### Added

- **DTCG 2025.10 Core Specification Support**
  - Full Format module parser (`$value`, `$type` inheritance, `$root` group tokens, `$extends` deep-merge inheritance, `$deprecated`, `$extensions`, curly-brace `{alias}` and JSON Pointer `{ "$ref": "#/..." }` resolution including composite sub-properties).
  - Complete Color module supporting all 14 DTCG 2025.10 color spaces (`srgb`, `srgb-linear`, `hsl`, `hwb`, `lab`, `lch`, `oklab`, `oklch`, `display-p3`, `a98-rgb`, `prophoto-rgb`, `rec2020`, `xyz-d50`, `xyz-d65`), `"none"` missing channel keywords, CSS Color 4 OKLCH binary-search gamut mapping, and WCAG 2.1 relative luminance & contrast ratio math.
  - Full Resolver module (`*.resolver.json` v2025.10) supporting `sets`, `modifiers`, `contexts`, `resolutionOrder`, and contextual resolution both on disk and in virtual memory.
- **Built-in Target Generators (9 Platforms)**
  - CSS custom properties (`css`, with `preserve_references`, `contexts`, `@layer`, custom `mode_selectors`, and `@supports` wide-gamut fallbacks)
  - Tailwind CSS v4 `@theme` (`tailwind`, with `preserve_references`, `contexts`, `@layer`, custom `mode_selectors`, and `@supports` wide-gamut fallbacks)
  - Per-target filtering and output shaping (`include`, `exclude`, `prefix`, `strip_prefix`, `split_by_group`) across all targets
  - TypeScript (`typescript`)
  - React Native `StyleSheet` (`react-native`, with multi-theme `createStyles` and configurable `rem_base`)
  - SwiftUI (`swift`, with configurable `rem_base`)
  - Kotlin / Jetpack Compose (`kotlin`, with configurable `rem_base`)
  - Figma Variables JSON (`figma`, single & multi-mode with `VARIABLE_ALIAS` preservation)
  - Self-contained Static HTML Documentation Catalog (`docs`, with live multi-context switcher, type-filter pills, search, contrast badges, and click-to-copy)
  - Canonical Resolved JSON (`json`)
- **Sandboxed External WebAssembly Plugins (`kento_plugin_v1`)**
  - Fuel-metered, zero-import `wasmi` host (`kento-plugin-wasm`) supporting both external `.wasm` generators and `[validation]` validators.
  - Zero-`unsafe` Rust plugin authoring SDK (`kento-plugin-sdk`) with `kento_generator!` and `kento_validator!` macros.
  - Pure-Rust FIPS 180-4 SHA-256 plugin integrity pinning (`sha256`, `[validation.checksums]`, `path@sha256:<hex>`) and `kento plugin new|hash|verify` CLI commands.
- **Developer Toolchain & CI Automation**
  - Full CLI: `init`, `check` (`--lenient`), `resolve` (`--lenient`), `build` (`--lenient`), `fix` (`--dry-run`, `--check`), `inspect`, `diff`, `lint`, `format`, `test`, `import` (including stdin `-`), `export`, `plugin`, `docs`, `watch`, `mcp`, `lsp`.
  - Zero-config auto-discovery across CLI, MCP, and `npx kento` (works directly on directories, `*.resolver.json`, or `*.tokens.json` with no `kento.toml` required).
  - Exact JSON `line:col` source spans surfaced in CLI diagnostics, GitHub Actions annotations, and LSP diagnostics.
  - Configurable built-in policy rules under `[validation.rules]` (`naming_case`, `require_description`, `no_raw_values_in`, `allowed_color_spaces`, `max_alias_depth`).
  - Mechanical DTCG autofixer (`kento fix` & WASM `fixDocument`) and `--lenient` migration mode for upgrading messy real-world token repositories.
  - Declarative `kento test` assertion engine (modifier context parity, WCAG 2.1 contrast invariants, required token contracts, deprecation rules).
  - Bidirectional Figma Variables & Tokens Studio interop (`kento import`, `kento export`).
  - GitHub-Flavored Markdown reporters (`--format markdown`) and reusable GitHub Action (`action.yml`) with deduplicated PR impact comments.
- **Ecosystem Integrations**
  - `@tamesystems/kento` npm/WebAssembly package (`packages/kento`) with full browser/Figma/Node API and zero-Rust `npx kento` CLI.
  - Model Context Protocol (MCP) JSON-RPC 2.0 server (`kento mcp`) for AI coding agents.
  - Language Server Protocol (LSP) server (`kento lsp`) and VS Code / Cursor extension (`editors/vscode`).
  - Zero-backend interactive browser playground (`apps/playground`) preloaded with 6 real-world design systems and a one-click `Fix DTCG` button, with GitHub Pages deployment (`.github/workflows/pages.yml`).
  - 7-brand real-world open-source token corpus (`examples/real-world/`) and reproducible benchmark suite (`benchmarks/`) comparing Kento against Terrazzo and Style Dictionary v4.
  - Comprehensive DTCG 2025.10 conformance suite and Tear (`tear-pbt`) property-based fuzz suite.
