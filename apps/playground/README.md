# Kento Web — Marketing Site + Live Browser Playground

Unified static marketing site (`index.html`) merged with the zero-backend DTCG 2025.10 WebAssembly playground (`index.html#playground` and fullscreen `playground.html`), powered entirely client-side by `@tamesystems/kento`.

## Highlights

- **Embedded + Fullscreen Live WASM Playground:** Preloaded with 25 real-world open-source design systems plus Figma Variables & Tokens Studio importers.
- **One-click `Fix DTCG` (`kento fix`)** and **Strict vs. Lenient** validation toggle with live millisecond timings.
- **Live code outputs + standalone Docs launch:** CSS, Tailwind v4, TypeScript, React Native, SwiftUI, Kotlin Compose, Figma JSON, and live `kento fix` diffs — plus a one-click **Open Docs Site ↗** button that opens the generated token catalog in its own full-page browser tab.
- **Standalone Generated Token Catalogs (`catalogs.html` + `catalogs/<brand>/index.html`):** All 25 real-world design systems pre-generated as standalone, multi-context HTML documentation sites with live theme switching, `⌘K` search, WCAG contrast badges, and animated motion previews.
- **Verified Benchmarks & Corpus Explorer:** Every design system in the corpus table can be opened directly as its own standalone docs catalog or loaded into the live WASM playground.

## Build & Run Locally

```sh
npm --prefix packages/kento run build:wasm
node apps/playground/scripts/build.mjs
npx serve apps/playground/dist
```

Deployed automatically to GitHub Pages via [`.github/workflows/pages.yml`](../../.github/workflows/pages.yml).
