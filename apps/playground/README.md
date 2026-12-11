# Kento Browser Playground

Zero-backend DTCG 2025.10 compiler running entirely client-side via `@tamesystems/kento` WebAssembly. Includes:

- Live validation (Strict DTCG 2025.10 vs. Lenient migration mode)
- One-click **`Fix DTCG`** (`kento fix`) auto-upgrader
- Preloaded real-world design systems (Shopify Polaris, Figma SDS, Microsoft Fluent 2, IBM Carbon, GitHub Primer, Adobe Spectrum) plus Figma Variables & Tokens Studio import
- Live compilation to CSS, Tailwind v4, TypeScript, React Native, SwiftUI, Kotlin Compose, Figma JSON, and HTML Docs

## Build & Run Locally

```sh
npm --prefix packages/kento run build:wasm
node apps/playground/scripts/build.mjs
npx serve apps/playground/dist
```

Deployed automatically to GitHub Pages via [`.github/workflows/pages.yml`](../../.github/workflows/pages.yml).
