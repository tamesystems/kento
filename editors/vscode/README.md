# Kento for VS Code & Cursor

Language Server Protocol (LSP) support for [Kento](https://github.com/tamesystems/kento) and [DTCG 2025.10](https://www.designtokens.org/) design token files (`*.tokens.json`, `*.resolver.json`, `kento.toml`).

## Features

- **Live Diagnostics** — DTCG 2025.10 schema, color space, and alias resolution errors as you type.
- **`{alias}` Autocomplete** — Suggests valid token paths inside alias references with resolved value previews.
- **Hover Previews** — Displays resolved color/dimension values, DTCG `$type`, alias chain, and transitive dependent counts.
- **Go to Definition** — Jump directly from `{color.blue}` to its token declaration across files.
- **One-Click Assertions** — Run `Kento: Run Token Assertions` from the Command Palette.

## Development

```bash
cd editors/vscode
npm install
npm run build
```

Set `kento.binaryPath` in VS Code / Cursor settings if `kento` is not on your `PATH`.
