# `@tamesystems/kento`

Specification-first **DTCG 2025.10** design token compiler powered by Kento’s Rust WebAssembly engine — zero Rust toolchain required.

Works in **Node.js**, **Bun**, **browsers**, **Figma plugins**, and **React Native** pipelines.

## CLI Usage (`npx kento`)

```bash
npm install -D @tamesystems/kento

npx kento init
npx kento check
npx kento build
npx kento resolve -c theme=dark
npx kento inspect color.button.primary.background
npx kento diff kento.toml kento.toml --base-context theme=light --head-context theme=dark
npx kento lint
npx kento format --check
```

## JavaScript / TypeScript / Browser / Figma Plugin API

```ts
import {
  init,
  parseAndResolve,
  compileCss,
  compileTypeScript,
  compileReactNative,
  checkColorContrast,
} from "@tamesystems/kento";

// Initialize once (in Node/Bun you can also import from "@tamesystems/kento/node" with zero setup)
await init();

const tokens = {
  color: {
    $type: "color",
    brand: {
      $value: {
        colorSpace: "oklch",
        components: [0.623, 0.214, 259.815],
      },
    },
  },
};

const css = compileCss(tokens, { preserveReferences: true });
const rn = compileReactNative(tokens);
```

For Figma plugins or edge workers where `.wasm` bytes are bundled inline:

```ts
import { initFromBytes, compileReactNative } from "@tamesystems/kento";
initFromBytes(wasmBytes);
```
