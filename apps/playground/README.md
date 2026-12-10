# Kento Browser Playground

Zero-backend, 100% client-side DTCG 2025.10 playground powered by `@tamesystems/kento` WebAssembly.

## Run Locally

```bash
# 1. Build the WASM bundle
npm --prefix packages/kento run build:wasm

# 2. Serve the repository root over HTTP (required for ES modules & .wasm streaming)
python3 -m http.server 4173
```

Open `http://localhost:4173/apps/playground/` in your browser.
