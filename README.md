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
| [`kento-plugin`](crates/kento-plugin) | Extensible generator and validator contracts (future WASM plugin boundary) |
| [`kento-compiler`](crates/kento-compiler) | End-to-end compilation pipeline and built-in target generators |
| [`kento-conformance`](crates/kento-conformance) | DTCG 2025.10 specification conformance test suite |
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
```

## CLI Commands

```text
kento init       Initialize a new Kento design token project
kento check      Parse, validate, and resolve tokens against DTCG 2025.10 (`--format text|json`)
kento resolve    Resolve a DTCG 2025.10 resolver for any context (`-c key=value`) to JSON
kento build      Compile tokens into CSS (single or multi-context), TypeScript, and JSON
kento inspect    Inspect a token's resolved value, provenance, and dependents (`--format text|json`)
kento diff       Semantic diff, blast radius, and SemVer bump (`--fail-on-breaking`, `--format json`)
kento lint       Enforce design system policy rules (`--deny-warnings`, `--format json`)
kento format     Canonically format DTCG 2025.10 JSON documents (`--check`)
kento watch      Rebuild on token file changes (planned)
kento test       Run token & conformance assertions (planned)
kento docs       Generate token catalog documentation (planned)
```

## License

Dual-licensed under MIT or Apache-2.0.
