# Kento

**The missing infrastructure for design tokens.**

An open-source, specification-first, Rust-powered toolchain for parsing, validating, resolving, querying, and compiling [DTCG 2025.10](https://www.designtokens.org/) design tokens into every platform, tool, and design system surface.

> In traditional Japanese woodblock printing (*ukiyo-e*), the **kento** is the carved registration notch that locks every color pass and layer into exact alignment.

---

## Architecture

Kento models design tokens as a **typed, contextual dependency graph** rather than flat JSON objects undergoing ad-hoc string transforms.

| Crate | Responsibility |
| :--- | :--- |
| [`kento-core`](crates/kento-core) | Canonical token model, typed dependency graph, diagnostics, and `kento.toml` config |
| [`kento-color`](crates/kento-color) | DTCG Color module types, color spaces, validation, and conversions |
| [`kento-parser`](crates/kento-parser) | DTCG 2025.10 Format parser (`$value`, `$type` inheritance, aliases, extensions) |
| [`kento-resolver`](crates/kento-resolver) | Alias, group, and contextual resolution with cycle detection |
| [`kento-plugin`](crates/kento-plugin) | Extensible generator/validator traits and `kento_plugin_v1` WASM ABI wire types |
| [`kento-plugin-sdk`](crates/kento-plugin-sdk) | Zero-`unsafe` Rust SDK (`kento_generator!`, `kento_validator!`) for authoring portable `.wasm` plugins |
| [`kento-plugin-wasm`](crates/kento-plugin-wasm) | Sandboxed, fuel-metered (`wasmi`) host for external `.wasm` plugins |
| [`kento-compiler`](crates/kento-compiler) | End-to-end compilation pipeline, semantic diff, formatter, lints, watch engine, and built-in generators |
| [`kento-wasm`](crates/kento-wasm) | Portable `wasm-bindgen` WebAssembly & in-memory JSON runtime (`wasm32-unknown-unknown`) |
| [`kento-mcp`](crates/kento-mcp) | AI-native Model Context Protocol (MCP) JSON-RPC 2.0 server for coding agents |
| [`kento-lsp`](crates/kento-lsp) | Language Server Protocol (LSP) server for VS Code, Cursor, Zed, and Neovim |
| [`kento-conformance`](crates/kento-conformance) | DTCG 2025.10 conformance suite + Tear (`tear-pbt`) property tests |
| [`kento-cli`](crates/kento-cli) | `kento` developer CLI |

---

## Quick Start

```bash
# Run tests and conformance suite
cargo test

# Validate the example design system (default `theme=light` context)
cargo run -- check --manifest examples/basic/kento.toml

# Validate with machine-readable JSON diagnostics
cargo run -- check --manifest examples/basic/kento.toml --format json

# Resolve the design system for `theme=dark` as canonical JSON
cargo run -- resolve --manifest examples/basic/kento.toml -c theme=dark

# Inspect a token and its dependency chain in dark mode
cargo run -- inspect color.button.primary.background --manifest examples/basic/kento.toml -c theme=dark

# Compile targets (multi-context CSS, TypeScript, JSON)
cargo run -- build --manifest examples/basic/kento.toml

# Semantic diff across contexts or versions (with SemVer bump & CI gate)
cargo run -- diff examples/basic/kento.toml examples/basic/kento.toml \
  --base-context theme=light --head-context theme=dark

# Lint for deprecated references and policy checks
cargo run -- lint --manifest examples/basic/kento.toml

# Format all DTCG token & resolver JSON files canonically
cargo run -- format --manifest examples/basic/kento.toml --check

# Run declarative token tests (context parity, WCAG contrast, required contracts)
cargo run -- test --manifest examples/basic/kento.toml

# Export resolved multi-mode tokens to Figma Variables JSON
cargo run -- export figma --manifest examples/basic/kento.toml --all-contexts --preserve-references -o dist/figma.json

# Import Figma Variables or Tokens Studio JSON into canonical DTCG 2025.10
cargo run -- import figma dist/figma.json --out ./imported-design-system
```

## CLI Commands

```text
kento init       Initialize a new Kento design token project
kento check      Parse, validate, and resolve tokens against DTCG 2025.10 (`--format text|json`)
kento resolve    Resolve a DTCG 2025.10 resolver for any context (`-c key=value`) to JSON
kento build      Compile tokens into CSS, Tailwind v4, TypeScript, React Native, SwiftUI, Compose, Figma, Docs, and JSON
kento inspect    Inspect a token's resolved value, provenance, and dependents (`--format text|json`)
kento diff       Semantic diff, blast radius, and SemVer bump (`--fail-on-breaking`, `--format json`)
kento lint       Enforce built-in and `.wasm` policy rules (`--deny-warnings`, `--format json`)
kento format     Canonically format DTCG 2025.10 JSON documents (`--check`)
kento test       Run declarative token assertions (context parity, WCAG 2.1 contrast, contracts)
kento import     Import Figma Variables or Tokens Studio JSON into canonical DTCG 2025.10
kento export     Export resolved single- or multi-mode tokens to Figma Variables JSON
kento plugin     Scaffold (`new`), fingerprint (`hash`), and verify (`verify`) external `.wasm` plugins
kento docs       Generate a self-contained static HTML token catalog
kento watch      Watch token & resolver files and rebuild automatically on change
kento mcp        Start MCP JSON-RPC 2.0 stdio server for AI coding agents
kento lsp        Start Language Server (LSP) over stdio for editor diagnostics, completion, hover, and definitions
```

## JavaScript / TypeScript / React Native (`@tamesystems/kento`)

No Rust installation required — [`packages/kento`](packages/kento) ships the WebAssembly compiler core + `npx kento` CLI:

```bash
# Build the WASM bundle and run the Node test suite
npm --prefix packages/kento run build:wasm
npm --prefix packages/kento test
```

```ts
import { init, compileCss, compileReactNative } from "@tamesystems/kento";

await init();
const rn = compileReactNative(tokens);
```

## Portable WASM Plugins

Author custom generators or policy validators in Rust (zero `unsafe` via [`kento-plugin-sdk`](crates/kento-plugin-sdk)) or any language compiling to `wasm32-unknown-unknown` — executed inside a fuel-metered `wasmi` sandbox with zero filesystem or network access:

```toml
[targets.scss]
plugin = "./plugins/scss_generator.wasm"
sha256 = "e3b0c442..." # optional integrity pin (verified before instantiation)
output = "dist/scss/_tokens.scss"

[validation]
strict = true
plugins = ["./plugins/naming_policy.wasm"]

[validation.checksums]
"./plugins/naming_policy.wasm" = "e3b0c442..."
```

Scaffold, fingerprint, and verify plugins with the CLI:

```bash
kento plugin new ./my-plugin --kind generator
kento plugin hash ./plugins/scss_generator.wasm
kento plugin verify --manifest kento.toml
```

See [`examples/plugins/scss-generator`](examples/plugins/scss-generator) and [`examples/plugins/naming-policy`](examples/plugins/naming-policy).

## GitHub Action, Editor Extension & Browser Playground

- **GitHub Action ([`action.yml`](action.yml)):** Validate tokens, run WCAG contrast assertions (`kento test --format markdown`), lint policies, and post deduplicated semantic diff PR impact comments (`--fail-on-breaking`, `--deny-warnings`).
- **VS Code & Cursor Extension ([`editors/vscode`](editors/vscode)):** Wraps `kento lsp` for inline diagnostics, `{alias}` autocomplete, hover previews, and go-to-definition across `*.tokens.json` and `*.resolver.json`.
- **Browser Playground ([`apps/playground`](apps/playground)):** Zero-backend client-side DTCG 2025.10 / Figma / Tokens Studio playground powered by `@tamesystems/kento` WebAssembly.

## License

Dual-licensed under MIT or Apache-2.0.
