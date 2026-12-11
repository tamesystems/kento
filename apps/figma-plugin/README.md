# Kento Figma Plugin

100% offline (`networkAccess: { allowedDomains: ["none"] }`) Figma plugin powered by `@tamesystems/kento` WebAssembly:

- **Figma → DTCG 2025.10:** Pulls local Figma Variables & collections, validates against strict DTCG 2025.10, and previews/copies canonical `.tokens.json`, CSS, Tailwind v4, TypeScript, React Native, SwiftUI, or Kotlin Compose.
- **DTCG 2025.10 → Figma:** Auto-fixes messy tokens with `kento fix`, resolves aliases, and syncs collections, modes, colors, dimensions, and `VARIABLE_ALIAS` bindings back into Figma Variables.

## Build & Load in Figma Desktop

```sh
npm --prefix packages/kento run build:wasm
npm --prefix apps/figma-plugin run build
npm --prefix apps/figma-plugin test
```

Then in Figma Desktop: **Plugins → Development → Import plugin from manifest…** → select [`apps/figma-plugin/manifest.json`](manifest.json).
