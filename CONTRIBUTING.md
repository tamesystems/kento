# Contributing to Kento

Thank you for contributing to Kento! Kento is implemented in **Blood** (`blood-lang.org`), compiling to native binaries (`kento`, `kento-studio`) and a zero-`unsafe`, zero-host-imports `wasm32` core (`@tamesystems/kento`).

## Prerequisites

- **Blood** toolchain (`blood` in `PATH` or `~/.blood/bin/blood`)
- **LLVM `lld` (`wasm-ld`)** for building the `wasm32` package (`brew install lld` on macOS, `apt install lld` on Ubuntu)
- **Node.js** `22+` (for `@tamesystems/kento`, offline Figma plugin, Playground, and VS Code extension)

## Local Verification Checklist

Every pull request must pass all of the following checks:

```bash
# 1. Typecheck & capability-check the entire Blood workspace
blood check --all-errors

# 2. Run Blood unit & conformance tests
blood test

# 3. Build native CLI & desktop GPU Studio
blood build kento_cli.main -o ./kento
blood build kento_studio.main -o ./kento-studio

# 4. Build pure-Blood WASM bundle & test @tamesystems/kento + npx kento CLI
npm --prefix packages/kento run build:wasm
npm --prefix packages/kento test

# 5. Build & test offline Figma plugin
node apps/figma-plugin/scripts/build.mjs
node --test apps/figma-plugin/test/*.test.mjs

# 6. Build Playground & standalone real-world catalogs
node apps/playground/scripts/build.mjs
```

## Coding Standards

- **Zero `unsafe` & capability-enforced purity:** Keep `engine/` (`kento`) 100% pure Blood with zero FFI and zero OS dependencies so `wasm/` (`kento_wasm`) continues compiling cleanly to `wasm32` with `0` host imports.
- **Capability-enforced plugins:** Custom `Generator` and `Validator` plugins in `engine/plugin.blood` carry an empty `needs {}` effect row — compile-time isolation with no runtime WASM sandbox overhead.
- **Conformance coverage:** Add tests in `engine/conformance_tests.blood` alongside unit tests when changing parser, color, resolver, emitter, or interop behavior.

## Licensing

By submitting a contribution, you agree that your contribution is dual-licensed under **MIT OR Apache-2.0**, matching `LICENSE-MIT` and `LICENSE-APACHE`.
