# Contributing to Kento

Thank you for contributing to Kento! This guide covers local development, testing, and code quality standards.

## Prerequisites

- **Rust** `1.98+` (edition `2024`) with `rustfmt`, `clippy`, and the `wasm32-unknown-unknown` target:
  ```bash
  rustup target add wasm32-unknown-unknown
  ```
- **Node.js** `22+` and **`wasm-bindgen-cli`** `0.2.130` (for `@tamesystems/kento` WASM bundle tests):
  ```bash
  cargo install --locked wasm-bindgen-cli --version 0.2.130
  ```

## Local Verification Checklist

Every pull request must pass all of the following checks with zero warnings:

```bash
# 1. Formatting
cargo fmt --all -- --check

# 2. Native + wasm32 Clippy (pedantic warnings denied)
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p kento-wasm --target wasm32-unknown-unknown -- -D warnings

# 3. Conformance & Tear property-based test suite
cargo test --workspace

# 4. @tamesystems/kento WASM bundle + Node CLI tests
npm --prefix packages/kento run build:wasm
npm --prefix packages/kento test

# 5. VS Code / Cursor LSP extension build
npm --prefix editors/vscode install
npm --prefix editors/vscode run build
```

## Coding Standards

- **`unsafe_code = "forbid"`** is enabled workspace-wide. Only `kento-wasm` (for `#[wasm_bindgen]`) and `kento-plugin-sdk` (for the internal guest pointer shim) allow `unsafe` in narrowly scoped FFI glue.
- **Property-Based Testing with Tear (`tear-pbt`):** New compiler, color, parser, resolver, or interop invariants should include Tear property tests in `crates/kento-conformance/tests/`. When Tear discovers a minimal counterexample to a real bug, pin it with `.example(...)` as a permanent regression test.
- **Keep `kento-wasm` portable:** Never pull native-only crates (such as `wasmi`) into `wasm32` builds. Gate host-only integrations behind `#[cfg(not(target_arch = "wasm32"))]`.

## Licensing

By submitting a contribution, you agree that your contribution is dual-licensed under **MIT OR Apache-2.0**, matching `LICENSE-MIT` and `LICENSE-APACHE`.
