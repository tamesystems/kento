# Kento Benchmarks

Reproducible head-to-head benchmark comparing **Kento** (native Rust CLI & `@tamesystems/kento` WebAssembly) against **Terrazzo CLI** (`@terrazzo/cli`) and **Style Dictionary v4** (`style-dictionary`) on identical DTCG 2025.10 token corpora, compiling to a single CSS custom properties output (`tokens.css`).

## Latest Results

- **Hardware:** Apple M3 (8 cores, `darwin/arm64`)
- **Runtimes:** Node `v26.12.1`, Rust release profile (`--release`), `@terrazzo/cli 2.11.0` (`@terrazzo/plugin-css 2.11.0`), `style-dictionary 4.4.0`
- **Methodology:** Cold CLI wall-clock time (process spawn + parse + resolve + CSS emit + disk write) for CLI tools; in-process call time for Kento WASM (`@tamesystems/kento/node`). Median of 7 measured runs after 2 warmup runs.

| Corpus | Tokens | Kento CLI (Rust) | Kento WASM (Node) | Terrazzo CLI `2.11.0` | Style Dictionary `4.4.0` | Kento vs Terrazzo | Kento vs Style Dictionary |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Shopify Polaris** | 67 | **2.3ms** | 1.4ms | 152.8ms | 111.4ms | **66.6×** | **48.6×** |
| **Figma SDS (fixed)** | 298 | **3.2ms** | 4.2ms | 193.2ms | 125.6ms | **60.0×** | **39.0×** |
| **GitHub Primer** | 1,473 | **17.2ms** | 35.5ms | failed on upstream `custom-string` | 299.3ms | — | **17.4×** |
| **Stress Corpus (2,500)** | 2,500 | **12.9ms** | 23.4ms | 536.8ms | 210.1ms | **41.5×** | **16.3×** |

Multi-context **52-file GitHub Primer** (resolving all 6 `theme` + `size` contexts into a single multi-theme CSS bundle): **104.2ms** cold-to-disk with Kento CLI.

> **Fairness note:** CLI wall-clock timings include Node.js startup overhead for Terrazzo and Style Dictionary (which is also what developers experience in CI, git hooks, and `npm run build`). For in-process JS embedding without CLI spawn overhead, Kento WASM (`@tamesystems/kento/node`) compiles the 2,500-token corpus in **23.4ms**.

## Reproduce Locally

```sh
cargo build --release --bin kento
npm --prefix packages/kento run build:wasm
npm --prefix benchmarks install
npm --prefix benchmarks run bench
```
