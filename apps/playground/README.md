# Kento Web — Marketing Site + Live Browser Playground

Unified static marketing site (`index.html`) merged with the zero-backend DTCG 2025.10 WebAssembly playground (`index.html#playground` and fullscreen `playground.html`), powered entirely client-side by `@tamesystems/kento`.

## Highlights

- **Embedded + Fullscreen Live WASM Playground:** Preloaded with 6 real-world open-source design systems (Shopify Polaris, Figma SDS, Microsoft Fluent 2, IBM Carbon, GitHub Primer, Adobe Spectrum) plus Figma Variables & Tokens Studio importers.
- **One-click `Fix DTCG` (`kento fix`)** and **Strict vs. Lenient** validation toggle with live millisecond timings.
- **8 live platform outputs:** CSS, Tailwind v4, TypeScript, React Native, SwiftUI, Kotlin Compose, Figma JSON, and live HTML Docs preview.
- **Verified Benchmarks & Corpus Explorer:** Clicking any real-world brand in the table scrolls straight to the embedded playground and loads it into WASM.

## Build & Run Locally

```sh
npm --prefix packages/kento run build:wasm
node apps/playground/scripts/build.mjs
npx serve apps/playground/dist
```

Deployed automatically to GitHub Pages via [`.github/workflows/pages.yml`](../../.github/workflows/pages.yml).
