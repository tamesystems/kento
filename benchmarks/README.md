# Kento Benchmarks

Reproducible head-to-head benchmark comparing **Kento** (native Blood CLI & pure-Blood `@tamesystems/kento` WebAssembly) against **Terrazzo CLI** (`@terrazzo/cli`) and **Style Dictionary v4** (`style-dictionary`) on identical DTCG 2025.10 token corpora, compiling to a single CSS custom properties output (`tokens.css`).

## Latest Results

- **Hardware:** Apple M3 (8 cores, `darwin/arm64`)
- **Runtimes:** Blood `v0.0.19` native CLI (`3.6 MB`) & zero-host-imports `wasm32` (`1.7 MB`), Node `v26.12.1`, `@terrazzo/cli 2.11.0` (`@terrazzo/plugin-css 2.11.0`), `style-dictionary 4.4.0`
- **Methodology:** Cold CLI wall-clock time (process spawn + parse + resolve + CSS emit + disk write) for CLI tools; in-process call time for Kento WASM (`@tamesystems/kento/node`). Median of 7 measured runs after 2 warmup runs.

| Corpus | Tokens | Kento CLI (Blood) | Kento WASM (Blood) | Terrazzo CLI `2.11.0` | Style Dictionary `4.4.0` | Kento vs Terrazzo | Kento vs Style Dictionary |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Shopify Polaris** | 67 | **2.4ms** | 0.7ms | 154.1ms | 109.5ms | 65.3× | 46.4× |
| **Figma SDS (fixed)** | 298 | **3.0ms** | 2.2ms | 187.3ms | 121.5ms | 63.4× | 41.1× |
| **GitHub Primer** | 1,473 | **20.0ms** | 24.1ms | build failed | 292.7ms | — | 14.7× |
| **Stress Corpus (2,500)** | 2,500 | **11.0ms** | 12.8ms | 485.5ms | 205.3ms | 44.1× | 18.6× |

Multi-context **52-file GitHub Primer** (4 themes × 3 sizes in one CSS bundle) took **157.6ms** from cold CLI start to disk write.

> **Fairness note:** CLI wall-clock timings include Node.js startup overhead for Terrazzo and Style Dictionary (which is also what developers experience in CI, git hooks, and `npm run build`). For in-process JS embedding without CLI spawn overhead, pure-Blood Kento WASM (`@tamesystems/kento/node`) compiles the 2,500-token corpus in **12.8ms**.

## Reproduce Locally

```sh
blood build kento_cli.main -o ./kento
npm --prefix packages/kento run build:wasm
npm --prefix benchmarks install
npm --prefix benchmarks run bench
```
