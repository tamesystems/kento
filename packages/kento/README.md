# `@tamesystems/kento`

Specification-first **DTCG 2025.10** design token compiler powered by Kento’s pure-Blood, zero-host-imports WebAssembly engine (`1.7 MB`, zero `unsafe`).

Works in **Node.js**, **Bun**, **browsers**, **Figma plugins**, and **React Native** pipelines.

## CLI Usage (`npx kento`)

```bash
npm install -D @tamesystems/kento

npx kento init
npx kento check
npx kento build
npx kento build --check
npx kento audit --unused
npx kento audit --format sarif
npx kento audit --write-baseline kento-baseline.json
npx kento resolve -c theme=dark -c density=hmi
npx kento inspect color.button.primary.background
npx kento diff kento.toml kento.toml --base-context theme=light --head-context theme=dark
npx kento lint
npx kento test
npx kento format --check
```

## Oxlint / ESLint Plugin (`@tamesystems/kento/lint`)

Enforce Kento tokens in JS/TS/JSX with zero external dependencies using the same resolved token manifest:

```js
import { createKentoLintPlugin } from "@tamesystems/kento/lint";

const kento = createKentoLintPlugin({ kentoConfig: "./kento.toml" });

// ESLint flat config (or Oxlint JS plugin)
export default [kento.configs.recommended];
```

Rules: `kento/no-raw-color`, `kento/no-raw-font-size`, `kento/no-raw-z-index`, `kento/no-invalid-css-var`.

## Node.js CI Drift & Audit API (`@tamesystems/kento/node`)

```ts
import { checkBuild, auditDirectory } from "@tamesystems/kento/node";

const drift = checkBuild();
if (!drift.ok) process.exit(1);

const audit = auditDirectory({ reportUnused: true });
if (!audit.ok) process.exit(1);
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
