<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/kento-logo-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/kento-logo.svg" />
    <img alt="Kento" src="assets/kento-logo.svg" height="44" />
  </picture>
</p>

A specification-first compiler and toolchain for [DTCG 2025.10](https://www.designtokens.org/) design tokens. Define tokens once, validate them against the full spec, test contrast and theme parity in CI, and compile them into 21 built-in targets: CSS (`light-dark()`, `@property`, `forced-colors`, fluid `clamp()`), Tailwind v4 (+ Uniwind `@variant`), Tailwind v3, SCSS (+ `@mixin`), Web Components / Lit (`CSSStyleSheet`), Panda CSS, UnoCSS, StyleX, vanilla-extract, TypeScript, JSON, DTCG single-file bundle, React Native, Flutter/Dart, SwiftUI (multi-context `KentoTheme`), iOS `.xcassets`, Jetpack Compose (`LocalKentoTheme`), Android XML, Figma Variables, Tokens Studio, and interactive HTML docs.

Written in Rust. Ships as a native CLI and a zero-dependency WebAssembly package (`@tamesystems/kento`) that runs in Node, Bun, browsers, and Figma plugins.

> In traditional Japanese woodblock printing (*ukiyo-e*), the **kento** is the carved registration notch that locks every color pass and layer into exact alignment.

## What you get

- **Full DTCG 2025.10 compliance.** Parses Format (`$value`, `$type` inheritance, `$root`, `$extends`, `$deprecated`), all 14 Color spaces with CSS Color 4 OKLCH gamut mapping, and `.resolver.json` multi-context resolution (`sets`, `modifiers`, `contexts`, `resolutionOrder`), with exact `file:line:col` source spans for CLI, LSP, and GitHub Actions annotations.
- **Fast at enterprise scale.** On Apple Silicon (release build), Kento parses 2,520 tokens in **14.5 ms**, resolves the graph in **3.2 ms**, computes a full semantic diff in **1.8 ms**, and compiles 6 platforms (CSS with `@supports` wide-gamut fallbacks, Tailwind v4, TypeScript, React Native, SwiftUI, and Kotlin Compose) in **24.4 ms**.
- **Typed dependency graph, not flat JSON.** Every alias (`{color.blue}` and `{ "$ref": "#/..." }`) is tracked in a graph, so you can inspect lineage, measure blast radius before removing a primitive, and compute exact SemVer bumps.
- **21 built-in platform targets with full production control.** Compile to CSS (`light-dark()`, `@property`, `base_selector`, `forced-colors`, fluid `clamp()`), Tailwind v4 (+ Uniwind `@variant`), Tailwind v3, SCSS (+ `@mixin`), Web Components / Lit (`CSSStyleSheet`), Panda CSS, UnoCSS, StyleX, vanilla-extract, TypeScript, JSON, DTCG single-file bundle, React Native, Flutter/Dart (`ThemeExtension`), SwiftUI (multi-context `KentoTheme` + `adaptiveColor`), iOS `.xcassets` (`display-p3` + dark/high-contrast appearances), Jetpack Compose (`LocalKentoTheme`), Android XML (`values/` + `values-night/`), Figma Variables, Tokens Studio, and HTML docs — with `include`/`exclude` globs, `prefix`/`strip_prefix`, `split_by_group`, custom `mode_selectors`, `@layer`, and progressive `@supports` wide-gamut fallbacks.
- **Declarative tests & configurable lints.** Assert WCAG 2.1 contrast ratios and theme parity with `kento test`, and enforce `require_description`, `naming_case`, `no_raw_values_in`, `allowed_color_spaces`, and `max_alias_depth` right from `kento.toml`.
- **Semantic diffs & PR impact comments.** Catch breaking removals and type changes before merge, compute suggested SemVer bumps, and post deduplicated Markdown PR reports with the bundled GitHub Action.
- **Bidirectional Figma & Tokens Studio interop.** Import Figma Variables or legacy Tokens Studio exports into canonical DTCG 2025.10 in one command, or export multi-mode tokens straight back to Figma.
- **Sandboxed `.wasm` plugins.** Extend Kento with custom generators or lint validators written in Rust (`kento-plugin-sdk`, zero `unsafe`) or any language targeting `wasm32-unknown-unknown`—executed with zero filesystem/network access, fuel metering, and optional SHA-256 pinning.
- **Built for editors and AI agents.** Ships an LSP server (`kento lsp` + VS Code / Cursor extension) and a stdio MCP server (`kento mcp`) so coding agents query your real token graph instead of guessing hex codes.
- **Battle-tested & property-fuzzed.** Verified on every commit by 19 conformance suites (76+ deterministic tests + 37 Tear property/fuzz tests running 7,200 randomized inputs per pass), 26 real-world design systems (`10,281` tokens across `131` files — including Vercel Geist, Porsche v3, Red Hat RHDS, Visa Nova, Palantir Blueprint, Cisco Momentum, eBay Evo, Clarity, HashiCorp Helios, Workday Canvas, Adobe Spectrum 2, Dell DDS, JSTOR Pharos, Instructure UI, USWDS, Salesforce Lightning, GOV.UK, Oracle JET Redwood, SAP Horizon, GitHub Primer, Adobe Spectrum v1, IBM Carbon, Figma SDS, Microsoft Fluent 2, Shopify Polaris, and Apple HIG), pedantic native + `wasm32` Clippy (`-D warnings`), and end-to-end Node/WASM package tests.

## Install

### macOS / Linux native binary (no Rust required)

Downloads the prebuilt native binary from GitHub Releases and verifies `SHA256SUMS.txt`:

```sh
curl -fsSL https://tamesystems.github.io/kento/install.sh | sh
```

Or install via Homebrew formula ([`Formula/kento.rb`](Formula/kento.rb)):

```sh
brew install https://raw.githubusercontent.com/tamesystems/kento/main/Formula/kento.rb
```

### npm / Bun / pnpm (no Rust required)

`@tamesystems/kento` bundles the WebAssembly compiler core and the `kento` CLI for Node 18+, Bun, browsers, and Figma plugins — run with zero install or add as a devDependency:

```sh
npx @tamesystems/kento build
bunx @tamesystems/kento build
pnpm dlx @tamesystems/kento build

# Or add to your project:
npm install --save-dev @tamesystems/kento   # or: bun add -d / pnpm add -D @tamesystems/kento
```

### Native CLI (Rust / Prebuilt Binaries)

Download prebuilt binaries for macOS, Linux, and Windows from [GitHub Releases](https://github.com/tamesystems/kento/releases) (with `SHA256SUMS.txt`), or install from source with Cargo (Rust 1.98+):

```sh
cargo install --git https://github.com/tamesystems/kento --locked kento-cli
```

## Quick start

### Zero config (no `kento.toml` required)

If your repo already contains `*.tokens.json` or a `*.resolver.json`, Kento discovers them automatically and compiles CSS (`dist/css/tokens.css`), TypeScript (`dist/typescript/tokens.ts`), and resolved JSON (`dist/json/tokens.resolved.json`) with no config file:

```sh
npx kento check
npx kento build
```

You can also scaffold a starter project or import directly from Figma Variables (local file or piped from the Figma REST API) or Tokens Studio:

```sh
npx kento init --name acme-design-system
npx kento import figma figma-variables.json --out ./design-system
npx kento import tokens-studio tokens.json --out ./design-system
npx kento import css tokens.css --out ./design-system
npx kento import style-dictionary sd-tokens.json --out ./design-system

# Pull straight from the Figma REST API via stdin:
curl -fsSL -H "X-Figma-Token: $FIGMA_ACCESS_TOKEN" \
  "https://api.figma.com/v1/files/$FIGMA_FILE_KEY/variables/local" \
  | npx kento import figma - --out ./design-system
```

### Customize targets and assertions with `kento.toml` (optional)

Add a `kento.toml` whenever you want additional targets (Tailwind v4, React Native, SwiftUI, Kotlin, Figma), custom output paths, `@layer` / `rem_base` options, WCAG contrast tests, or WASM plugins:

```toml
[project]
name = "acme-design-system"
spec = "2025.10"
resolver = "system.resolver.json"

[targets.css]
plugin = "css"
output = "dist/css/tokens.css"
preserve_references = true
contexts = true
layer = "tokens"
gamut_fallbacks = true
prefix = "ds"
exclude = ["color.primitive.*"]
mode_selectors = { "theme=dark" = "@media (prefers-color-scheme: dark)" }

[targets.tailwind]
plugin = "tailwind"
output = "dist/css/theme.css"
contexts = true

[targets.react_native]
plugin = "react-native"
output = "dist/react-native/tokens.ts"
contexts = true
rem_base = 16.0

[targets.swift]
plugin = "swift"
output = "dist/ios/KentoTokens.swift"

[targets.kotlin]
plugin = "kotlin"
output = "dist/android/KentoTokens.kt"

[validation]
strict = true

[validation.rules]
naming_case = "kebab-case"
require_description = ["color.button.*"]
no_raw_values_in = ["color.button.*", "color.surface.*"]
allowed_color_spaces = ["oklch", "srgb"]
max_alias_depth = 3

[tests]
all_contexts = true
no_deprecated_refs = true

[[tests.contrast]]
name = "Primary button label meets WCAG AA"
foreground = "color.button.primary.foreground"
background = "color.button.primary.background"
min_ratio = 4.5
contexts = ["theme=light"]

[[tests.require]]
path = "color.button.primary.background"
type = "color"
not_deprecated = true
```

### 3. Validate, test, build, and inspect

```sh
kento check                                  # validate DTCG 2025.10 schema, colors, and aliases
kento fix                                    # auto-upgrade legacy/messy tokens to strict DTCG 2025.10
kento test                                   # run contrast, contract, and multi-context parity assertions
kento build                                  # compile all configured targets
kento watch                                  # rebuild automatically when token files change
kento inspect color.button.primary.background -c theme=dark
kento docs -o dist/docs/index.html           # generate an interactive multi-theme HTML catalog
```

### 4. Gate pull requests in CI

Compare contexts or git revisions, compute the SemVer bump, and fail CI on breaking changes:

```sh
kento diff main/kento.toml kento.toml --fail-on-breaking --format markdown
```

Or drop the reusable GitHub Action into `.github/workflows/tokens.yml` to validate tokens, run WCAG contrast assertions, and post a deduplicated PR impact comment automatically:

```yaml
- uses: tamesystems/kento@v0.1.0
  with:
    manifest: kento.toml
    base-ref: origin/main
    fail-on-breaking: true
```

## Use from TypeScript, Browsers & Figma Plugins

Import `@tamesystems/kento` in browsers or Figma plugins (call `await init()` once), or import `@tamesystems/kento/node` in Node/Bun for synchronous zero-setup calls:

```ts
import { init, compileCss, compileReactNative, checkColorContrast } from "@tamesystems/kento";

await init();

const css = compileCss(tokens, { preserveReferences: true });
const rn = compileReactNative(tokens);
const contrast = checkColorContrast(
  { colorSpace: "srgb", components: [1, 1, 1] },
  { colorSpace: "srgb", components: [0.145, 0.388, 0.922] },
);
// { ok: true, ratio: 5.17, aa_normal: true, aa_large: true, aaa_normal: false, aaa_large: true }
```

## AI Agents (MCP) & Editors (LSP)

- **AI coding agents:** Run `kento mcp --manifest kento.toml` as a stdio MCP server so agents can search tokens, inspect resolved values per theme, check WCAG contrast, and avoid hardcoding raw hex values.
- **VS Code & Cursor:** Use the extension in [`editors/vscode`](editors/vscode) (backed by `kento lsp`) for live diagnostics, `{alias}` autocomplete, hover previews, and go-to-definition on `*.tokens.json` and `*.resolver.json`.
- **Browser Playground & Docs:** Try Kento client-side with 6 real-world design systems and live `kento fix` diffs at [tamesystems.github.io/kento](https://tamesystems.github.io/kento/) ([`apps/playground`](apps/playground)).
- **Offline Figma Plugin:** Sync Figma Variables ↔ DTCG 2025.10 100% offline inside Figma with [`apps/figma-plugin`](apps/figma-plugin).

## Portable WASM Plugins

Extend `kento build` and `kento lint` with sandboxed `.wasm` generators or validators (zero host imports, fuel-metered, optional SHA-256 integrity pinning):

```sh
kento plugin new ./my-plugin --kind generator
kento plugin hash ./plugins/my_plugin.wasm
kento plugin verify --manifest kento.toml
```

```toml
[targets.scss]
plugin = "./plugins/scss_generator.wasm"
sha256 = "e3b0c442..."
output = "dist/scss/_tokens.scss"

[validation]
strict = true

[validation.rules]
naming_case = "kebab-case"
require_description = ["color.button.*"]
no_raw_values_in = ["color.button.*", "color.surface.*"]
allowed_color_spaces = ["oklch", "srgb"]
max_alias_depth = 3
plugins = ["./plugins/naming_policy.wasm"]

[validation.checksums]
"./plugins/naming_policy.wasm" = "e3b0c442..."
```

See [`examples/plugins/scss-generator`](examples/plugins/scss-generator), [`examples/plugins/naming-policy`](examples/plugins/naming-policy), and the 7-brand real-world corpus in [`examples/real-world`](examples/real-world) (Adobe Spectrum, Apple HIG, Figma SDS, GitHub Primer, IBM Carbon, Microsoft Fluent 2, and Shopify Polaris).

## Performance

Measured on Apple M3 (`darwin/arm64`, median of 7 cold CLI runs, single CSS target — reproduce with [`benchmarks/run.mjs`](benchmarks/run.mjs)):

| Corpus | Tokens | Kento CLI (Rust) | Kento WASM (Node) | Terrazzo `2.11.0` | Style Dictionary `4.4.0` |
| :--- | ---: | ---: | ---: | ---: | ---: |
| Shopify Polaris | 67 | **2.3ms** | 1.4ms | 152.8ms | 111.4ms |
| Figma SDS | 298 | **3.2ms** | 4.2ms | 193.2ms | 125.6ms |
| GitHub Primer | 1,473 | **17.2ms** | 35.5ms | — | 299.3ms |
| Stress Corpus | 2,500 | **12.9ms** | 23.4ms | 536.8ms | 210.1ms |

See [`benchmarks/README.md`](benchmarks/README.md) for methodology and multi-context timings.

## CLI Reference

```text
kento init       Scaffold a new Kento design token project
kento check      Validate tokens and resolver against DTCG 2025.10 (--lenient, --format text|json|markdown)
kento resolve    Resolve tokens for any modifier context (-c key=value, --lenient) to JSON
kento build      Compile tokens into all configured platform targets (--lenient)
kento test       Run declarative contrast, parity, and contract assertions (--format text|json|markdown)
kento diff       Semantic diff, blast radius, and SemVer bump (--fail-on-breaking, --format text|json|markdown)
kento lint       Enforce built-in and .wasm policy rules (--deny-warnings, --format text|json|markdown)
kento format     Canonically format DTCG 2025.10 JSON files (--check)
kento fix        Autofix real-world DTCG spec deviations (--dry-run, --check, --format json)
kento inspect    Inspect resolved value, alias chain, and transitive dependents
kento import     Import Figma Variables or Tokens Studio JSON into DTCG 2025.10
kento export     Export resolved single- or multi-mode tokens to Figma Variables JSON
kento plugin     Scaffold (new), fingerprint (hash), and verify (verify) external .wasm plugins
kento docs       Generate a self-contained interactive multi-theme HTML token catalog
kento watch      Watch token and resolver files and rebuild automatically
kento mcp        Start stdio MCP server for AI coding agents
kento lsp        Start stdio Language Server for editors
```

## Contributing & Architecture

Building from source, running the Tear property-based conformance suite, and workspace crate layout are documented in [`CONTRIBUTING.md`](CONTRIBUTING.md). Security reporting and the WASM plugin sandbox model are covered in [`SECURITY.md`](SECURITY.md).

<details>
<summary>Workspace crates</summary>

| Crate | Responsibility |
| :--- | :--- |
| [`kento-core`](crates/kento-core) | Canonical token model, typed dependency graph, diagnostics, and `kento.toml` config |
| [`kento-color`](crates/kento-color) | All 14 DTCG Color spaces, CSS Color 4 gamut mapping, and WCAG 2.1 contrast |
| [`kento-parser`](crates/kento-parser) | DTCG 2025.10 Format parser (`$value`, `$type` inheritance, `$extends`, `$root`) |
| [`kento-resolver`](crates/kento-resolver) | DTCG 2025.10 Resolver (`sets`, `modifiers`, `contexts`) and alias resolution |
| [`kento-plugin`](crates/kento-plugin) | Generator/validator traits and `kento_plugin_v1` WASM ABI wire types |
| [`kento-plugin-sdk`](crates/kento-plugin-sdk) | Zero-`unsafe` Rust SDK (`kento_generator!`, `kento_validator!`) |
| [`kento-plugin-wasm`](crates/kento-plugin-wasm) | Sandboxed, fuel-metered (`wasmi`) WASM host with SHA-256 verification |
| [`kento-compiler`](crates/kento-compiler) | Compilation pipeline, 17 built-in targets, diff, test runner, lint, interop, docs, watch |
| [`kento-wasm`](crates/kento-wasm) | Portable `wasm-bindgen` WebAssembly & in-memory runtime (`wasm32-unknown-unknown`) |
| [`kento-mcp`](crates/kento-mcp) | Model Context Protocol (MCP) JSON-RPC 2.0 server |
| [`kento-lsp`](crates/kento-lsp) | Language Server Protocol (LSP) server |
| [`kento-conformance`](crates/kento-conformance) | DTCG 2025.10 conformance suite + Tear (`tear-pbt`) property & fuzz tests |
| [`kento-cli`](crates/kento-cli) | `kento` CLI binary |

</details>

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
