# Changelog

All notable changes to Kento are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
