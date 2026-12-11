# Real-World Design System Corpus

Seven real open-source design systems in DTCG 2025.10 format (`3,981` tokens across `72` token files), vendored verbatim from [terrazzoapp/dtcg-examples](https://github.com/terrazzoapp/dtcg-examples) (`v1.1.3`, MIT licensed — see [`UPSTREAM-LICENSE`](UPSTREAM-LICENSE)). Only the `./<brand>/` path prefix inside each brand's `*.resolver.json` was normalized so every directory is self-contained and runs zero-config with `kento check` / `kento build`.

## Corpus Overview

| Brand | Files | Tokens | Modifiers | Strict `kento check` | Lenient `kento check --lenient` | Upstream quirks caught by Kento |
| :--- | ---: | ---: | :--- | :--- | :--- | :--- |
| **[Shopify Polaris](shopify-polaris/)** | 3 | 67 | — | **0 errors** | **0 errors**, 0 warnings | 100% DTCG 2025.10 compliant out of the box |
| **[GitHub Primer](github-primer/)** | 52 | 1,473 | `theme`, `size` | 5 errors | **0 errors**, 5 warnings | 3x custom `$type: "custom-string"` (`boxShadow.*`), 2x `em` unit (`text.codeInline.*`) |
| **[Figma SDS](figma-sds/)** | 4 | 298 | `theme` | 19 errors | **0 errors**, 19 warnings | 19x `letterSpacing` using `em` unit instead of `px`/`rem` |
| **[Microsoft Fluent 2](microsoft-fluent/)** | 5 | 179 | `theme` | 32 errors | **0 errors**, 32 warnings | 19x 3-digit `#000`/`#fff` hex fallbacks, 13x numeric `letterSpacing: 0` + vendor CSS keys (`WebkitFontSmoothing`) |
| **[IBM Carbon](ibm-carbon/)** | 3 | 356 | `breakpoint` | 68 errors | **0 errors**, 68 warnings | 6x 3-digit hex fallbacks, `vw`/empty dimension units, string (`"0.16px"`) & numeric (`0`) `letterSpacing` |
| **[Adobe Spectrum](adobe-spectrum/)** | 3 | 1,579 | `theme`, `size` | 177 errors | **0 errors**, 177 warnings | 154x non-standard `$type: "string"`, 20x 3-digit `#000`/`#fff` hex fallbacks, 3x `dp`/`em` dimension units |
| **[Apple HIG](apple-hig/)** | 2 | 29 | `theme`, `size` | 28 errors | 11 errors | Upstream `apple-hig.resolver.json` omits `{ "$ref": "#/sets/typography" }` from `resolutionOrder` (11 unresolved aliases); `color/light.tokens.json` puts `$type: "color"` on `systemBlue` instead of the `color` group |

## Try It Yourself

Every directory works zero-config (no `kento.toml` required).

### Strict DTCG 2025.10 audit (default)

```sh
# 100% clean strict pass
kento check --manifest examples/real-world/shopify-polaris

# Surface real upstream spec deviations in GitHub Primer (52 files, 1,473 tokens)
kento check --manifest examples/real-world/github-primer

# Supply explicit modifier contexts when a resolver omits defaults
kento check --manifest examples/real-world/adobe-spectrum -c theme=light -c size=desktop
kento check --manifest examples/real-world/ibm-carbon -c breakpoint=md
kento check --manifest examples/real-world/microsoft-fluent -c theme=default
```

### Lenient migration mode (`--lenient`) & full CSS/TS/JSON build

`--lenient` (or `[validation] strict = false` in `kento.toml`) downgrades non-structural DTCG strictness violations (custom `$type`, shorthand `#rgb` hex fallbacks, non-`px`/`rem` units, messy typography fields) to warnings while still failing on structural graph bugs (broken aliases, cycles, invalid JSON).

```sh
kento build --lenient --manifest examples/real-world/github-primer
kento build --lenient --manifest examples/real-world/adobe-spectrum -c theme=light -c size=desktop
kento build --lenient --manifest examples/real-world/figma-sds
kento build --lenient --manifest examples/real-world/ibm-carbon -c breakpoint=md
kento build --lenient --manifest examples/real-world/microsoft-fluent -c theme=default
kento build --manifest examples/real-world/shopify-polaris
```

## Attribution & Licensing

- **Upstream corpus:** [terrazzoapp/dtcg-examples](https://github.com/terrazzoapp/dtcg-examples) (`v1.1.3`), licensed under the MIT License (included verbatim in [`UPSTREAM-LICENSE`](UPSTREAM-LICENSE)).
- Brand names and design system token definitions belong to their respective open-source design system authors (Adobe Spectrum, Apple Human Interface Guidelines, Figma Simple Design System, GitHub Primer, IBM Carbon, Microsoft Fluent 2, and Shopify Polaris).
