# Kento Benchmarks

Reproducible head-to-head benchmark comparing **Kento** (native Rust CLI & `@tamesystems/kento` WebAssembly) against **Terrazzo CLI** (`@terrazzo/cli`) and **Style Dictionary v4** (`style-dictionary`) on identical DTCG 2025.10 token corpora, compiling to a single CSS custom properties output (`tokens.css`).

## Latest Results

- **Hardware:** Apple M3 (8 cores, `darwin/arm64`)
- **Runtimes:** Node `v26.12.1`, Rust release profile (`--release`), `@terrazzo/cli 2.11.0` (`@terrazzo/plugin-css 2.11.0`), `style-dictionary 4.4.0`
- **Methodology:** Cold CLI wall-clock time (process spawn + parse + resolve + CSS emit + disk write) for CLI tools; in-process call time for Kento WASM (`@tamesystems/kento/node`). Median of 7 measured runs after 2 warmup runs.

| Corpus | Tokens | Kento CLI (Rust) | Kento WASM (Node) | Terrazzo CLI `2.11.0` | Style Dictionary `4.4.0` | Kento vs Terrazzo | Kento vs Style Dictionary |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Shopify Polaris** | 67 | **2.8ms** | 1.1ms | 157.0ms | 111.9ms | 56.9× | 40.6× |
| **Figma SDS (fixed)** | 298 | **3.6ms** | 3.9ms | 192.8ms | 124.7ms | 54.1× | 35.0× |
| **GitHub Primer** | 1,473 | **18.2ms** | 32.7ms | build failed | 301.7ms | — | 16.6× |
| **Stress Corpus (2,500)** | 2,500 | **14.8ms** | 21.0ms | 492.0ms | 209.5ms | 33.3× | 14.2× |

Multi-context **52-file GitHub Primer** (4 themes × 3 sizes in one CSS bundle) took **108.9ms** from cold CLI start to disk write.

> **Fairness note:** CLI wall-clock timings include Node.js startup overhead for Terrazzo and Style Dictionary (which is also what developers experience in CI, git hooks, and `npm run build`). For in-process JS embedding without CLI spawn overhead, Kento WASM (`@tamesystems/kento/node`) compiles the 2,500-token corpus in **21.0ms**.

## Reproduce Locally

```sh
cargo build --release --bin kento
npm --prefix packages/kento run build:wasm
npm --prefix benchmarks install
npm --prefix benchmarks run bench
```
