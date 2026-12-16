# Real-World Design System Corpus

Twenty-six real-world design systems in DTCG 2025.10 format (`10,295` default-context tokens across `131` token files), combining:

1. **19 strict DTCG 2025.10 ports (`6,314` tokens across `59` files)** converted directly from official upstream design system packages and stylesheets — passing `kento check` with **0 errors and 0 warnings** across every theme context.
2. **7 verbatim upstream corpora (`3,981` tokens across `72` files)** vendored from [terrazzoapp/dtcg-examples](https://github.com/terrazzoapp/dtcg-examples) (`v1.1.3`, MIT licensed — see [`UPSTREAM-LICENSE`](UPSTREAM-LICENSE)) to test strict spec auditing, `--lenient` migration, and `kento fix` auto-upgrades.

Every directory is self-contained and runs zero-config with `kento check` and `kento build`.

## Strict DTCG 2025.10 Ports (0 Errors, 0 Warnings)

| Brand | Files | Tokens | Modifiers & Contexts | Upstream Source | License |
| :--- | ---: | ---: | :--- | :--- | :--- |
| **[Vercel Geist](vercel-geist/)** | 3 | 114 | `theme`: `light`, `dark` | [vercel.com/geist/colors](https://vercel.com/geist/colors) (native OKLCH wide-gamut P3 + sRGB fallbacks, 10-step scales, shadows) | Vercel Geist Design System |
| **[Porsche Design System v4](porsche-v4/)** | 3 | 72 | `theme`: `light`, `dark` | [`@porsche-design-system/components-js@4.12.0`](https://designsystem.porsche.com/v4/tokens/introduction/) (theme colors and selected fixed typography, spacing, radii, shadows, and motion) | Apache-2.0 (source code) |
| **[Red Hat Design System](redhat-ux/)** | 3 | 266 | `theme`: `light`, `dark` | [`@rhds/tokens@3.2.0`](https://ux.redhat.com/) (palette, `on-light`/`on-dark` aliases, spacing, typography, shadows, motion) | MIT |
| **[Visa Product Design System](visa-nova/)** | 4 | 120 | `theme`: `light`, `dark`, `hybrid` | [`@visa/nova-styles@1.6.5`](https://design.visa.com/base-elements/color/) (`visa-light`, `visa-dark`, `visa-hybrid` palettes, elevation, typography, sizes) | Apache-2.0 |
| **[Palantir Blueprint](palantir-blueprint/)** | 3 | 145 | `theme`: `light`, `dark` | [`@blueprintjs/colors@5.1.16`](https://blueprintjs.com/docs/#core/colors) + `@blueprintjs/core@5.16.0` (87-color palette, light/dark semantic aliases & multi-layer elevation shadows) | Apache-2.0 |
| **[Cisco Momentum Design](cisco-momentum/)** | 5 | 694 | `theme`: `light`, `dark`, `hc-light`, `hc-dark` | [`@momentum-design/tokens@0.20.0`](https://momentum.design/en/tokens/theme-stable/) (core scales + 4 Webex stable themes, elevation, motion, typography) | MIT |
| **[eBay Evo](ebay-evo/)** | 3 | 337 | `theme`: `light`, `dark` | [`@ebay/design-tokens@2.4.3`](https://playbook.ebay.com/design-system/tokens) (core palette, semantic light/dark aliases, DTCG gradients, descriptions, spacing, motion) | MIT |
| **[Clarity Design System](clarity-design/)** | 3 | 553 | `theme`: `light`, `dark` | [`@cds/core@6.17.0`](https://clarity.design/) (global HSL palette, layout breakpoints, typography, animation & light/dark semantic aliases) | MIT |
| **[HashiCorp Helios](hashicorp-helios/)** | 4 | 216 | `theme`: `light`, `dark`, `darkest` | [`@hashicorp/design-system-tokens@6.0.1`](https://helios.hashicorp.design/foundations/colors?tab=palette) (core palette, HashiCorp product colors, typography, radii, elevation & light/dark/darkest themes) | MPL-2.0 |
| **[Workday Canvas](workday-canvas/)** | 3 | 686 | `theme`: `light`, `dark` | [`@workday/canvas-tokens-web@5.2.0`](https://design.workday.com/design-system/tokens/introduction) (native **OKLCH** color scales, light/dark brand & system semantic aliases, motion, opacity, shape & space) | CC-BY-ND-4.0 |
| **[Adobe Spectrum 2](adobe-spectrum-2/)** | 4 | 881 | `theme`: `light`, `dark`, `wireframe` | [`@adobe/spectrum-tokens@15.9.1`](https://spectrum.adobe.com/foundations/color/colors) (Spectrum 2 color palette, semantic aliases, layout, typography & light/dark/wireframe themes) | Apache-2.0 |
| **[Dell Design System](dell-dds/)** | 3 | 305 | `theme`: `light`, `dark` | [delldesignsystem.com](https://www.delldesignsystem.com/foundations/foundations-overview) (core color palette, sizes, spacing, radii, borders & light/dark semantic aliases) | Dell Design System |
| **[JSTOR Pharos](jstor-pharos/)** | 1 | 100 | — | [`@ithaka/pharos@14.27.1`](https://pharos.jstor.org/design-tokens/overview) (editorial color palette, semantic aliases, breakpoints, 5-level multi-layer elevation shadows, typography, radii, spacing & transitions) | MIT |
| **[Instructure UI](instructure-ui/)** | 4 | 103 | `theme`: `light`, `dark`, `canvas`, `high-contrast` | [`@instructure/ui-themes@11.7.11`](https://instructure.design/contrast) (`light`, `dark`, `canvas`, and WCAG high-contrast accessibility themes, elevation shadows, spacing, radii & stroke widths) | MIT |
| **[U.S. Web Design System (USWDS)](uswds/)** | 2 | 596 | — | [`@uswds/uswds@3.14.0`](https://designsystem.digital.gov/design-tokens/) (full 24-family color system + vivid scales, semantic theme aliases, 8px spacing scale, breakpoints & typography) | Public Domain (CC0-1.0) |
| **[Salesforce Lightning (SLDS)](salesforce-lightning/)** | 1 | 370 | — | [`@salesforce-ux/design-system@2.264.3`](https://www.lightningdesignsystem.com/2e1ef8501/p/655b28-color/b/76ba78) (official `--slds-g-*` global styling hooks: color palettes, semantic link/surface/feedback colors, shadows, durations, spacing, sizing, radii & typography) | BSD-3-Clause |
| **[GOV.UK Design System](govuk/)** | 2 | 120 | — | [`govuk-frontend@6.6.0`](https://design-system.service.gov.uk/styles/) (refreshed brand colour palette, 20 functional colour aliases, spacing points, breakpoints, layout measurements & GDS Transport typography) | MIT |
| **[Oracle JET Redwood](oracle-redwood/)** | 3 | 307 | `theme`: `light`, `dark` | [`@oracle/oraclejet@21.1.0`](https://docs.oracle.com/en/middleware/developer-tools/jet/20/develop/use-css-themes-oracle-jet-apps.html) (`oj-redwood.css` warm neutral & semantic color scales, teal-to-gold `.oj-color-invert` dark theme, 12-color DVT palette, spacing, radii, elevation shadows, motion & typography) | UPL-1.0 |
| **[SAP Design System (Horizon)](sap-horizon/)** | 5 | 329 | `theme`: `light`, `dark`, `hcb`, `hcw` | [`@sap-theming/theming-base-content@11.36.5`](https://www.sap.com/design-system/digital/foundations) (Morning, Evening, High Contrast Black & White Horizon themes, `"72"` typography, Cozy/Compact/Condensed density, elevation shadows, accent/legend/avatar palettes & Joule AI gradient) | Apache-2.0 |

## Verbatim `terrazzoapp/dtcg-examples` Audit Corpus

| Brand | Files | Tokens | Modifiers | Strict `kento check` | Lenient `kento check --lenient` | Upstream quirks caught by Kento |
| :--- | ---: | ---: | :--- | :--- | :--- | :--- |
| **[Shopify Polaris](shopify-polaris/)** | 3 | 67 | — | **0 errors** | **0 errors**, 0 warnings | 100% DTCG 2025.10 compliant out of the box |
| **[GitHub Primer](github-primer/)** | 52 | 1,473 | `theme`, `size` | 5 errors | **0 errors**, 5 warnings | 3x custom `$type: "custom-string"` (`boxShadow.*`), 2x `em` unit (`text.codeInline.*`) |
| **[Figma SDS](figma-sds/)** | 4 | 298 | `theme` | 19 errors | **0 errors**, 19 warnings | 19x `letterSpacing` using `em` unit instead of `px`/`rem` |
| **[Microsoft Fluent 2](microsoft-fluent/)** | 5 | 179 | `theme` | 32 errors | **0 errors**, 32 warnings | 19x 3-digit `#000`/`#fff` hex fallbacks, 13x numeric `letterSpacing: 0` + vendor CSS keys (`WebkitFontSmoothing`) |
| **[IBM Carbon](ibm-carbon/)** | 3 | 356 | `breakpoint` | 68 errors | **0 errors**, 68 warnings | 6x 3-digit hex fallbacks, `vw`/empty dimension units, string (`"0.16px"`) & numeric (`0`) `letterSpacing` |
| **[Adobe Spectrum (v1)](adobe-spectrum/)** | 3 | 1,579 | `theme`, `size` | 177 errors | **0 errors**, 177 warnings | 154x non-standard `$type: "string"`, 20x 3-digit `#000`/`#fff` hex fallbacks, 3x `dp`/`em` dimension units |
| **[Apple HIG](apple-hig/)** | 2 | 29 | `theme`, `size` | 28 errors | 11 errors | Upstream `apple-hig.resolver.json` omits `{ "$ref": "#/sets/typography" }` from `resolutionOrder` (11 unresolved aliases); `color/light.tokens.json` puts `$type: "color"` on `systemBlue` instead of the `color` group |

## Try It Yourself

Every directory works zero-config (no `kento.toml` required).

### Strict DTCG 2025.10 check & multi-context build

```sh
# 100% clean strict pass across all 13 newly ported design systems
kento check --manifest examples/real-world/vercel-geist -c theme=dark
kento check --manifest examples/real-world/clarity-design -c theme=dark
kento check --manifest examples/real-world/hashicorp-helios -c theme=darkest
kento check --manifest examples/real-world/workday-canvas -c theme=dark
kento check --manifest examples/real-world/adobe-spectrum-2 -c theme=wireframe
kento check --manifest examples/real-world/dell-dds -c theme=dark
kento check --manifest examples/real-world/jstor-pharos

# Build multi-context CSS + TypeScript + JSON
kento build --manifest examples/real-world/workday-canvas
kento build --manifest examples/real-world/adobe-spectrum-2
```

### Lenient migration mode (`--lenient`) on verbatim upstream examples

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

- **Verbatim upstream corpus:** [terrazzoapp/dtcg-examples](https://github.com/terrazzoapp/dtcg-examples) (`v1.1.3`), licensed under the MIT License (included verbatim in [`UPSTREAM-LICENSE`](UPSTREAM-LICENSE)).
- **Ported design system token files:** Extracted from official published token packages (`@porsche-design-system/components-js`, `@rhds/tokens`, `@visa/nova-styles`, `@blueprintjs/colors` & `@blueprintjs/core`, `@momentum-design/tokens`, `@ebay/design-tokens`, `@cds/core`, `@hashicorp/design-system-tokens`, `@workday/canvas-tokens-web`, `@adobe/spectrum-tokens`, `@ithaka/pharos`, `@instructure/ui-themes`, `@uswds/uswds`, `@salesforce-ux/design-system`, `govuk-frontend`, `@oracle/oraclejet`, `@sap-theming/theming-base-content`) and the public Vercel Geist (`vercel.com/geist/colors`) and Dell Design System (`delldesignsystem.com`) stylesheets. No proprietary fonts, logos, icons, or brand assets are included.
- All brand names, trademarks, and design system token definitions belong to their respective authors.
