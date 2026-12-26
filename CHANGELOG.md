# Changelog

All notable changes to Kento are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.7.2] - 2026-12-26

### Fixed

- **Strict TypeScript `noUncheckedIndexedAccess` in generated `resolveTokens`:** `render_multi_context_ts` (`engine/contexts.blood`) now guards `a !== undefined` before indexing `ctx[a]`, preventing `TS2538: Type 'undefined' cannot be used as an index type` in projects compiled with `noUncheckedIndexedAccess: true`.
- **Avoid double-applying opacity in React Native shadow tokens:** `format_rn_value` (`engine/emit_native.blood`) now emits an opaque 6-digit hex `shadowColor` alongside `shadowOpacity: <alpha>` instead of an `rgba(...)` string with alpha already baked in.

## [0.7.1] - 2026-12-26

### Fixed

- **Enforce `[audit].exclude` across every audit entrypoint:** `auditDirectory` / `collectSourceFiles` (`packages/kento/src/node.mjs`), WASM `auditProject` (`packages/kento/scripts/build-wasm.mjs`), the Oxlint/ESLint plugin (`packages/kento/src/lint.mjs`), and the native Blood CLI `audit_project_dir` (`cli/git_audit.blood`) now all respect `[audit].exclude` globs from `kento.toml` (plus CLI `--exclude <glob>` and `auditDirectory({ exclude })`), preventing test and fixture files from being flagged during audits.

## [0.7.0] - 2026-12-23

### Added & Hardened — Full Pre-Rewrite Parity (13/13 Audited Areas)

- **DTCG 2025.10 parser & resolver hardening:** Full resolver schema validation (`version`, `resolutionOrder`, inline `sources`, nested external `$ref` traversal, internal `$ref` cycle detection), bounded recursive `$extends` resolution with cached chain-height limits (fixing deep inheritance crashes in WASM), ancestor `$type` inheritance, and RFC 6901 property `$ref` pointer validation (including leading-zero array index rejection and repeated composite alias chains).
- **Transactional filesystem safety & `EmitLedger` (`cli/main.blood` & `packages/kento/src/node.mjs`):**
  - Pre-flight collision detection across Tailwind, SCSS, Android XML, React Native `StyleSheet`, Kotlin, Tokens Studio, and multi-context outputs.
  - OS `(dev, ino)` identity checks for both `build` and `build --check` (rejecting hard-linked, symlinked, and case-folded aliases before writing).
  - 3-phase atomic staged writes with pre-flight replaceability checks, permission preservation (`0600`, `0200`, `0640`, `0750`), full Phase 3A/3B rollback on write limits (`RLIMIT_FSIZE`/`ENOSPC`) or ACL errors, and fail-closed POSIX symlink/traversal resolution (`ELOOP`, `ENOTDIR`, `ENOENT`, `EACCES`, chained & nested symlinks).
- **Multi-context builds, testing & semantic workflows:**
  - Compound context error propagation (`K103`), up to 512-combination matrix evaluation, union `split_by_group` emission, per-context P3 gamut fallbacks, and Uniwind multi-context `@variant` output.
  - Complete `kento test` parity (translucent backdrop rejection, contrast filters, context parity, explicit `-c` selection, `all_contexts = false`, `require.contexts`).
  - Structural `kento diff` (manifest/resolver loading, deprecation diffs, transitive `dependents`, canonical key-order-insensitive comparisons) and full `kento audit` (4 rules, OKLab/HSL closest match, comment/ignore handling, baseline suppression, unused tokens).
- **Importers, Tokens Studio export & platform codegen:** Multi-file native & npm importers (CSS repeated-selector merging & prefix `$root` promotion, Figma modes/scopes, Tokens Studio sanitized sets, Style Dictionary, stdin `-`), full composite Tokens Studio round-trip (`color` alpha, 6 structured composite types, `$themes`), Kotlin import ordering, React Native DP overrides & generated styles, Android XML `values-night/` & typography/integer resources, Panda `semanticTokens` inside `presetKento`, Flutter `copyWith`, and CSS/Lit at-rule `mode_selectors`.
- **Live LSP, MCP, WASM schemas & CLI:** Multi-document UTF-8 byte-framed LSP (`didOpen`/`didChange`/`didClose`, live `publishDiagnostics`, `definition`, column-aware `hover`), single-line framed MCP (`tools/list`, `resolve_context`, JSON Schema `inputSchema`, backdrop `over`), aligned WASM response schemas, and comprehensive Blood (`23/23`) + npm (`17/17`) conformance parity suites.

## [0.6.1] - 2026-12-23

### Fixed

- **Restored the full token documentation catalog design in Blood (`engine/docs.blood` + `engine/docs_assets.blood`).** `kento docs`, `kento serve`, `@tamesystems/kento` `compileDocs`, and all 25 standalone brand catalogs now render the full 3-column Fumadocs / Scalar / Mintlify layout with responsive mobile drawers, visual color swatch grid & WCAG badges, sticky inspector with Light/Dark contrast matrix & platform code snippets, `⌘K` command search, Dark/Light UI toggle, rich per-role token previews (shadows on light/dark, typography specimens, spacing/radius/blur/breakpoint rulers, opacity checkerboards, ranked z-index stack, cubic-bezier SVG curves & motion replay stage), and live multi-context theme switching.
- **Fixed mobile horizontal overflow on the reference documentation page** (`apps/playground/docs.html`) by adding responsive table scroll containers and `minmax(0, 1fr)` grid sizing.

## [0.6.0] - 2026-12-23

### Architecture — Complete Blood Rewrite

- **Rewritten end-to-end in [Blood](https://blood-lang.org/) (`13` Rust crates / `~64k` LOC → `4` Blood packages / `~11k` LOC, zero `unsafe`).** The workspace is now composed of `engine/` (`kento`, pure zero-FFI compiler core), `cli/` (`kento_cli`, all 18 CLI subcommands + native LSP/MCP/TUI/HTTP server), `studio/` (`kento_studio`, native GPU desktop studio), and `wasm/` (`kento_wasm`, zero-host-imports `wasm32` cdylib).
- **Capability-enforced plugins replace `wasmi`.** Custom `Generator` and `Validator` plugins run natively at zero overhead with empty effect clauses (`needs {}`) verified at compile time — no filesystem, network, process, or clock access is possible without explicit capability grants.
- **Pure-Blood WebAssembly core (`kento_wasm_bg.wasm`, `0` host imports).** Powers `@tamesystems/kento`, the offline Figma plugin, and the Browser Playground with zero `wasm-bindgen-cli` and zero Rust toolchain required.

### Added

- **`kento serve` live local studio.** Embedded HTTP server + filesystem watcher with automatic live reload, interactive theme/mode matrix, OKLCH gamut inspection, WCAG contrast checks, and instant token search.
- **`kento tui` interactive terminal inspector** (plus `--snapshot` for CI/non-interactive use).
- **`kento-studio` native desktop app** (`studio/`), a `2.1 MB` GPU-accelerated desktop token studio built with Blood's `pkg/ui`.
- **Expanded `kento fix` composite normalization.** Automatically normalizes legacy `letterSpacing` units (`"em"` → `"rem"`, bare numeric `0` → `{ value: 0, unit: "px" }`) inside composite `typography` tokens so strict DTCG checks pass cleanly on both Figma SDS (`19 → 0`) and Microsoft Fluent 2 (`32 → 0`).

### Performance & Footprint

- **Up to 65.3× faster than Terrazzo and 46.4× faster than Style Dictionary** (Apple M3):
  - Shopify Polaris (67 tokens): `2.4ms` native CLI / `0.7ms` WASM (vs. `154.1ms` Terrazzo, `109.5ms` Style Dictionary).
  - Figma SDS (298 tokens): `3.0ms` native CLI / `2.2ms` WASM (vs. `187.3ms` Terrazzo, `121.5ms` Style Dictionary).
  - Stress Corpus (2,500 tokens): `11.0ms` native CLI / `12.8ms` WASM (vs. `485.5ms` Terrazzo, `205.3ms` Style Dictionary).
- **Smaller native binary:** `3.6 MB` single-binary CLI (down from `~6.8 MB` Rust CLI with embedded `wasmi`).

### Breaking Changes

- **Rust crates (`kento-*` on Cargo) and external `.wasm` `wasmi` plugins are removed.** Embedders on JavaScript/TypeScript continue using `@tamesystems/kento` (API-compatible); native Blood plugins implement `kento.Generator` or `kento.Validator` directly in Blood.
- **Native prebuilt release archives** now ship for `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu`, and `aarch64-unknown-linux-gnu` (matching Blood's prebuilt toolchain targets; Intel macOS users can run `npx @tamesystems/kento`).

## [0.5.1] - 2026-12-18

### Performance

- **3.19× faster multi-context builds (`347.0ms → 108.9ms` on 52-file GitHub Primer).** Added a prepared/cached resolver session (native and WASM) that parses the resolver document and referenced JSON files once and pre-merges the invariant leading `sets` prefix across context runs.
- **Zero-clone multi-context IR sharing & sound cartesian pruning.** Shared baseline snapshots via `Arc`, borrowed unfiltered `MultiAxisIR` and token maps without deep-cloning, and conservatively pruned cross-axis cartesian runs for delta emitters when modifier axes are proven independent (public `MultiAxisIR::build` and audit consumers continue evaluating the full product).
- **20% faster single-file Primer & WASM builds.** Trimmed hot-path allocations in token parsing, `TokenRole` classification, and CSS emission (`Stress Corpus WASM: 26.1ms → 21.0ms`; `Shopify Polaris WASM: 1.5ms → 1.1ms`).

## [0.5.0] - 2026-12-18

### Added

- **Token roles.** DTCG `$type` says what a value is, not what it is for: a `dimension` can be a radius, a font size, a blur or a breakpoint. Kento now resolves that purpose once per token, as its *role* (`TokenRole`, with the `RoleSource` that decided it, on every resolved token), and the consumers that need a purpose read it instead of guessing from the path. See "Token roles" in the README.
  - **Precedence**, first hit wins: (1) `$extensions["org.kento.role"]` on the token; (2) the role its `$type` implies (`color`, `shadow`, `duration`, ...); (3) imported Figma scopes in `$extensions["org.kento.figmaScopes"]`, when they agree on one role; (4) whole words of the token path (`font.size.md`, `fontSize.md` and `font-size.md` are font sizes; `workspace`, `newsletter` and `blurple` are not spacing, letter spacing or blur); (5) for a whole-token alias, the role of the token it points at; otherwise unknown.
  - **`org.kento.role`** takes `"spacing"`, `"size"`, `"radius"`, `"borderWidth"`, `"fontSize"`, `"letterSpacing"`, `"lineHeight"`, `"blur"`, `"breakpoint"`, `"opacity"`, `"opacityPercent"`, `"zIndex"`, `"fontWeight"`, or `"unknown"` to opt a token out. A value that is not a role name, or a role the token's `$type` cannot have (`"opacity"` on a dimension), is reported as K202: a warning, and an error with `[validation] strict = true`.
  - **Opt-in per target.** Build output is unchanged unless a target sets `roles = true`. Then `panda` picks categories by role, `unocss` also fills `letterSpacing`, `lineHeight`, `lineWidth`, `blur` and `breakpoints`, `tailwind` names variables by theme namespace with the `prefix` inside it (`--radius-ds-md`, `--text-ds-md`), `android-xml` writes `sp` for text measures and `dp` otherwise, `kotlin` uses `TextUnit` for them, and `figma` writes scopes from the imported scopes or the role. With the option on, two tokens that end up with one name fail the build, and so does a token whose `$type` or role differs between the modes a target writes it for (`CompileError::RoleConflicts`): make the types agree, or give the token an explicit `org.kento.role`.
  - **The note when it is off.** While a target that roles would change leaves the option off, `kento build` prints one line for it with the number of distinct tokens, over every mode the target writes, that would get a different name, bucket, unit or scope. The output itself is not changed.
  - **Docs previews and `kento audit` always use roles**, with no option: a preview is chosen by what the token is for, and audit suggestions use the role of a token (a font size, a z-index) to decide what it can replace.
- **`kento import css|figma --roles`: opt-in classification by words and scopes.** Without the flag an import types every token as before (see the note on Figma scopes below for the one addition to its files). With it:
  - **Names are read as words**, the way token roles read a path. A keyword counts as a word of the shape `[head…] keyword [plural] [scale]`. The head of a closed compound must be a recognised interface noun (`fontweights`, `buttonopacity`, `gridgap`, `maxwidth`, `bodyfontfamily`), so `lightweight`, `heavyweights`, `ultralightweight`, `bandwidth`, `networkbandwidth`, `resize/handle`, `autoresize` and the `size` inside `emphasized` no longer make a font weight or a length. The plural is `s`, `es` or `ies` (`--opacities-low: 0` and `--z-indexes-modal: 0` become numbers). The scale is digits or a T-shirt size on the keyword itself (`weight600`, `spacingxs`, `radius2xl`). Any other tail is another word (`weighted-average`, `gapless`). `z-index`, `font-family` and `font-stack` may be written as two adjacent words in any spelling, so `--zIndex-x: 0` is a number and `--fontFamily-base` a font family, while `--z-2-index` and `--font-2-family` are neither.
  - **Figma scopes decide before names.** A FLOAT with a length scope (`GAP`, `WIDTH_HEIGHT`, `CORNER_RADIUS`, `STROKE_FLOAT`, `FONT_SIZE`, `LINE_HEIGHT`, `LETTER_SPACING`, `PARAGRAPH_SPACING`, and now `EFFECT_FLOAT` and `PARAGRAPH_INDENT`) is a `px` dimension, and one with a plain-number scope (`OPACITY`, `FONT_WEIGHT`) is a number, whatever it is called: `size/opacity` scoped to `OPACITY` is a number. Scopes of both kinds decide nothing and leave it to the name, for every length scope alike: `gap/mixed` with `GAP` + `FONT_WEIGHT` is a dimension by its name, and the same scopes on a variable called `mixed` give a number (a dimension without the flag).
  - **Aliased FLOATs get one type.** Variables linked by aliases, in any mode, are decided together, since an alias and its target must have the same type to build: scopes anywhere in the chain beat names, and a length named or scoped anywhere makes the unconstrained variables of the chain lengths (an unscoped `base` that an `EFFECT_FLOAT` variable points at becomes `8px`). A chain that links a length scope to a plain-number scope fails the import, naming both variables, and writes nothing.
  - The flag is refused for `tokens-studio` and `style-dictionary`, where it would do nothing. It is also `importCss(css, { roles: true })` and `importFigma(payload, { roles: true })` in the npm package, and `import_css_variables_with` / `import_figma_variables_with` with `ImportOptions` in `kento-compiler`. The MCP server has no import tool.
- **Tokens Studio root key: `kento export tokens-studio --root-key <NAME>` and `kento import tokens-studio --root-key <NAME>`.** A Tokens Studio token cannot also be a group, so a project with `color.blue.$root` beside `color.blue.500` does not export (that is unchanged, and stays the default; the error now suggests the option). With a root key the export writes each `$root` token as a child of its group, `color.blue.DEFAULT` for `--root-key DEFAULT`, and every reference to it as `{color.blue.DEFAULT}`, in every set and theme. Importing with the same key maps the child key back to `$root` and the references back to `{color.blue.$root}`, in every set, so export then import gives back the same token paths and references.
  - **References are kept.** `kento export tokens-studio --root-key <NAME>` keeps references without `--preserve-references` (an unkeyed export still writes values unless asked), in every mode: see the Tokens Studio note under the migration notes for what a mode inherits and what it writes.
  - **Every `$root` moves, lone ones too.** Without the option a `$root` that has no siblings is still written at its group's key (`a.$root` at `a`), as before. With it, that token is written at `a.<NAME>` like the others: import reads every token at the root key as a `$root`, and one rule for all of them is what makes the round trip exact.
  - **Errors.** `value`, `type`, `description`, an empty name, a name starting with `$`, and one containing `.`, `{` or `}` are not root keys. A `$root` beside a real token `<NAME>` is a collision that names both tokens; beside a group `<NAME>` likewise. A token named `<NAME>` anywhere else is rejected too, since import would read it back as a `$root`: choose another key. On import, a group that has both a token at `<NAME>` and a `$root` is an error naming the set and both paths, and nothing is written; only a whole `{...}` reference to a token at the key is rewritten, never other text. A `$root` at the top of a document is written as `$root` without a key (as before) and as `<NAME>` with one. `--root-key` with no name, or followed by another flag, is an error in both CLIs. The option is refused for `figma` exports and for every other import source.
  - **Where it is.** A build target takes `root_key = "DEFAULT"` under `[targets.<id>]` with `plugin = "tokens-studio"`. In the npm package: `exportProject(manifest, files, "tokens-studio", contexts, { rootKey })`, `exportTokensStudio(tokens, { rootKey })`, `importTokensStudio(payload, { rootKey })`, and the same two flags on the npm CLI. In `kento-compiler`: `RootKey`, `TokensStudioOptions`, `export_tokens_studio_with`, `export_tokens_studio_checked_with`, `import_tokens_studio_with`; the existing functions are unchanged and mean no root key. The MCP server has no import or export tool.
  - In Kento a reference to a root is always written `{color.blue.$root}` (`{color.blue}` names a group and does not resolve), so that is the one form an export has to rewrite.

### Changed — migration notes

- **`kento import figma` keeps each variable's scopes.** Every imported token whose variable has a `scopes` key, aliases and explicitly empty arrays included, now carries them verbatim in `$extensions["org.kento.figmaScopes"]`; a variable without the key gets nothing. This is the only difference from the files 0.4.0 writes: with that key (and an `$extensions` object holding nothing else) removed, a default import is identical, and types, values, descriptions, `system.resolver.json` and `kento.toml` are unchanged. The scopes feed token roles at build time and are written back by the Figma export. Tools that reject unknown `$extensions` keys need to allow this one.
- **A build or export that would lose a token now fails instead of writing lossy output.** Generators record what they write in an emission ledger, and the build checks it before any file is written. Diagnostics name the token paths, the target, the file and, where it helps, `exclude`. A build that lost nothing writes the same bytes as before, with these exceptions: `split_by_group` targets with `contexts = true` (next item), SCSS theme maps with `preserve_references` and Tokens Studio references (below), and the previews of `kento docs` when the docs target sets `rem_base`. The new failures:
  - two tokens that become one name, key or file in a target (`CompileError::Collisions`);
  - a context that does not resolve for a target that reads it (`CompileError::ContextResolution`);
  - a token that only a non-default context defines and that a target has nowhere to write (`CompileError::StrandedTokens`, see below).
- **`split_by_group` with `contexts = true`: each file now holds its own group only, in every context.** Before, the context output of SCSS (`$kento-themes`, theme mixins), Lit, StyleX, vanilla-extract and Android XML qualifier files repeated the whole target in every group's file, while split CSS, Tailwind, TypeScript, React Native, Flutter, Figma and Tokens Studio dropped tokens that only a context defines.
  - A lookup that used to work across groups no longer does: `map.get(map.get($kento-themes, 'dark'), 'b-x')` in `a.scss` must read `b.scss`.
  - A theme export exists only in the files whose group the context changes: import `darkTheme` from the group file that defines the overridden tokens.
  - A token that only a context defines is written to its group's file. If its group has no file (no token of the group exists in the default context), the build fails with `StrandedTokens` (`StrandedReason::NoGroupFile`): give the group a default-context token, or `exclude` the token. This applies to every target that writes the token for that context. It does not apply to a target that never writes it (a number in an asset catalog, any token in a target that only writes the default context such as `json`, `tailwind-v3`, `unocss`, `dtcg-bundle` or an external WASM plugin), nor to `docs`, which writes one page per default-context group and leaves such a token off it.
  - A context that fails to resolve fails the target even when the target has no group to write.
- **StyleX, vanilla-extract, Panda, Flutter, Swift, Kotlin and asset catalogs reject context-only tokens.** These formats declare every token from the default context (`stylex.defineVars`, `createThemeContract`, `tokens` / a semantic token's `base`, the members of `KentoTokens`, the required fields of Flutter's `KentoTheme`, a color set's default color) and only override values per context. A token missing from the default context used to be dropped (Panda, Swift, Kotlin, asset catalogs), written as an override of a variable that does not exist (StyleX, vanilla-extract), or left out of a `KentoTheme` instance that requires it, which does not compile (Flutter). It is now a `StrandedTokens` error (`StrandedReason::NoDeclaration`), with or without `split_by_group`: give the token itself a default value or `exclude` it. An asset catalog only reports colors, and only for contexts it has an appearance for. It checks each axis's context on its own (two axes may both have a `dark`), and also rejects a color whose default-context token is not a color (`StrandedReason::DefaultType`) and two contexts that are the same Apple appearance with different colors (`StrandedReason::Contested`); it used to write both as duplicate entries, or let the last axis win. A context counts for an appearance when its color differs from the default or when its own sources supply the token (to the default color, too), by declaring it or by declaring the `$extends` that brings it into its group; a context that only inherits the default does not. Which contexts count never changes the entries of a color set that builds, or their order. Colors are compared as the catalog writes them, so an optional `hex` does not make two equal colors differ.
- **Tokens Studio export writes composite values in Tokens Studio's own forms, and import reads them back.** Until now these tokens were written as CSS text, which import kept as text: the imported project failed `kento check` with K202 for every such token (5 in `examples/basic`, 32 in Visa Nova). Export, import and build now works for every vendored example that exports, and a project of values the format holds exactly exports to the same bytes again after an import. That is a round trip from Kento to Kento: Kento's export read by Kento's import. What the Tokens Studio plugin itself does with each form is a separate matter, set out under "Kento and the plugin" below. **The exported document changes** for these types (everything else is byte-identical, apart from the mode entries noted last):

  | Type | Before | Now |
  | --- | --- | --- |
  | `typography` | `"500 14px/1.4 Inter, sans-serif"` (letter spacing dropped) | `{ "fontFamily": "Inter, sans-serif", "fontWeight": "500", "fontSize": "14px", "lineHeight": "140%", "letterSpacing": "0px" }` |
  | `boxShadow` | `"0px 2px 8px 0px color(srgb 0 0 0 / 0.12)"` | `{ "x": "0px", "y": "2px", "blur": "8px", "spread": "0px", "color": "#0000001f", "type": "dropShadow" }`, a list of them for several layers, `"innerShadow"` for an inset one |
  | `border` | `"1px solid #000000"` | `{ "color": "#000000", "width": "1px", "style": "solid" }` |
  | `transition` | `"150ms cubic-bezier(0.2, 0, 0, 1) 0ms"` | `{ "duration": "150ms", "delay": "0ms", "timingFunction": [0.2, 0, 0, 1] }` |
  | `cubicBezier` | `"cubic-bezier(0.2, 0, 0, 1)"` | `[0.2, 0, 0, 1]` |
  | `gradient` | `"linear-gradient(<css color> 30%, ...)"` | the same function with hex colors and positions that divide back exactly |
  | `strokeStyle` with a dash array | `"dashed"` | `{ "dashArray": ["2px", "4px"], "lineCap": "round" }` |

  - **Why these shapes.** The typography keys and the `x`/`y`/`blur`/`spread`/`color`/`type` shadow object with `dropShadow` and `innerShadow` are the plugin's own value types; a line height is a percentage because Tokens Studio reads a bare number as pixels. Tokens Studio names `cubicBezier`, `transition` and `border` as token types without documenting a value shape for the first two, so those are written in the DTCG shape their names come from. It has no structured gradient: a gradient stays a CSS function.
  - **References inside composites are kept** with `preserve_references`: a field that refers to another token is written as that reference, with the root key applied, and comes back as one. That covers a typography's `fontFamily`, `fontWeight`, `fontSize` and `letterSpacing`; each field of a shadow layer, layer by layer, whatever the other layers of the list are; a border's `color`, `width` and `style`; a transition's `duration`, `delay` and `timingFunction`; the color of a gradient stop (`linear-gradient({color.brand} 0%, #0000ff 100%)`); and each length of a `dashArray`. A mode that leaves such a composite alone inherits it, so its fields follow the mode's own tokens. Four references are written as the value they resolve to instead:
    - a typography `lineHeight` that refers to a number token. It is written as that number's percentage (`1.5` as `"150%"`): the plugin reads a bare number as pixels, so the reference would mean 1.5px there. Earlier in this release's development the reference was written; a document with one still imports.
    - an item of a shadow list that refers to another shadow. It is written as the layers of that shadow, with the references in their fields kept, so the link to the shadow is gone and the links to its colors and lengths are not.
    - a font family that is a reference inside a list of families, and the position of a gradient stop.
  - **Import** reads those forms into DTCG composites (`x`/`y` to `offsetX`/`offsetY`, `innerShadow` to `inset`, `fontWeights` numbers and style names such as `Semi Bold` to DTCG weights, a comma-separated `fontFamilies` string to a list, with a comma inside quotes left in its name). Anything it cannot read for certain is left as written for `kento check` to report (K202), rather than guessed at.
    - **Idiomatic group `$type` inheritance & percentage tokens.** Import now preserves the author's `$type` placement instead of stamping inherited group `$type`s onto every untyped child token, keeping imported DTCG 2025.10 files DRY and allowing cross-set group `$type` overrides to work natively. Standalone percentage `lineHeights` (`"150%"` -> `$type: "number", $value: 1.5`) and `opacity` (`"50%"` -> `$type: "number", $value: 0.5`) tokens convert directly to valid DTCG numbers, keeping live typography aliases (`"{lineHeights.body}"`) intact across all themes. Standalone pixel `lineHeights` tokens (`24` / `"24px"`) are imported honestly as DTCG `dimension` tokens (`{ "value": 24, "unit": "px" }`).
    - **Pixel line heights in typography.** Inline pixel line heights (`"24"`, `24`, `"24px"`) beside a pixel font size convert to a DTCG multiple (`1.5`). A typography referencing a `dimension` line-height token (or inline pixels beside a referenced `fontSize`, via `{ref}` or `$ref` JSON Pointer including property-pointer font-size chains) is settled across each theme's merged sets in resolution order: when every theme agrees on a single multiple, that multiple is written so strict `kento check` passes out of the box.
    - **Multi-theme pixel line-height disagreement.** When one shared typography resolves to different ratios across themes (e.g. `24px` in light vs `20px` in dark beside `16px`), import generates no synthetic tokens or extra resolver entries and emits an actionable warning (`ImportedProject::warnings`) naming the token, themes, and computed ratios. When all disagreeing themes resolve `dimension` tokens, the live alias (`"{lh}"`) is kept intact: strict `kento check` (`strict = true`) catches it with `K202` (never silently `2400%`), while lenient mode (`strict = false`) resolves the pixel ratio dynamically per theme with the alias preserved. (Only when a plain `number` theme would otherwise silently accept a bare number as a huge multiple is the reference written as `"{lh}px"`.)
    - **Curves.** A `cubicBezier`, and the `timingFunction` of a transition, is read from four numbers, four numeric strings, the plugin's `"0.4, 0, 0.2, 1"`, `"cubic-bezier(0.4, 0, 0.2, 1)"` and `"[0.4, 0, 0.2, 1]"`; a reference stays a reference.
    - **CSS text of earlier exports** is still read where the text says everything DTCG needs. A family name is split at commas outside quotes only; text with an unmatched quote, an empty family or shadow layer, or `inset` twice in one layer is left as written. Two things the old text never held do not come back: a typography's letter spacing (the old shorthand dropped it, so the imported token has none), and a custom dash pattern (the old export wrote `dashed`, which is what imports).
    - **Not supported, and reported by `kento check` after import:** the plugin's `property` on a transition; the typography keys `textCase`, `textDecoration`, `paragraphSpacing` and `paragraphIndent`; a letter spacing in percent; a gradient with a direction or angle (`linear-gradient(90deg, ...)`: a DTCG gradient is stops only); and an `AUTO` line height. DTCG has no place for any of them. Remove or rewrite the value in the imported file.
  - **Kento and the plugin.** The forms were checked against the plugin's source (tokens-studio/figma-plugin at `91e9d6ce`), not by running it in Figma.
    - *The plugin's own value types:* the `typography` object, the `boxShadow` object and list, a `border` with a string `style`, a `cubicBezier` of four numbers, and a `transition` with `duration`, `timingFunction` and `delay`.
    - *Kento conventions the plugin does not define:* a `border` whose `style` is a `{ "dashArray", "lineCap" }` object (the plugin applies string styles only), and a standalone `strokeStyle` token (the plugin has no such type). Both are there so that a DTCG stroke style survives a trip through the file; expect the plugin to ignore or mishandle them.
    - *Choices of this exporter, not requirements of the plugin:* a color is gamut-mapped to 8-bit sRGB hex; a named font weight is written as its number (the plugin accepts names too); a list of font families is written as one comma-separated string.
  - **Migration.** A consumer of the exported JSON that parsed the CSS text for these types has to read the object forms instead; documents exported earlier keep importing. `fontWeights`, `fontFamilies`, colors, dimensions, durations and numbers are written as before. Three things do not come back exactly through Kento's own export and import: a color is 8-bit sRGB hex, a named font weight comes back as its number, and a font family that was one string with commas comes back as a list. The references listed above as written resolved come back as values.
  - **Modes: a mode's set holds what the mode's own sources set, and a mode with nothing of its own is still a theme.** This changes documents, and a reader sees it:
    - A token is left to the default set only when the mode takes it from the same declaration as the default mode: neither context's sources set it, or both get it from the same `$ref` in the resolver (one file or set named by both). Two contexts that each write the token inline have two declarations, however alike, and each is written. Everything a mode's own sources set is written in its set, with its own type and description, even when it is written exactly as the default set's entry is: a value the mode restates, or two colors within one hex step of each other (Geist's dark `color.teal.700` and its light one are different OKLCH colors and both `#00a995`). The same reference in both is the one exception, since it means the same either way. Before, a mode left out any token whose resolved value equalled the default's, and for a while during this release's development any token written the same; after an import such a token followed every later edit of the default set, and a token whose type alone differed took the default's type.
    - A mode whose every token is inherited has no set to write. Its theme is still listed in `$themes`, selecting the default set alone, and import gives it back as a context. Before, the mode vanished from the document (with `split_by_group`, a file whose group no mode changes listed one theme where the project has four).
    - In the vendored examples this adds a few mode entries per document (Geist 9, Porsche 2, Primer 2, Spectrum 26, and Visa Nova 10 when exported with a root key) and restores the theme list of 1,066 split files.
    - This needs to know where each mode's tokens come from. Builds and `kento export` know; a direct `export_tokens_studio_with` call says so through `TokensStudioOptions::set_origins` (from `ResolverRunOutput::context_origins`), and without it a mode leaves out a value equal to the default set's, as before.
- **Tokens Studio export rejects trees the format cannot represent**: a token that is also a group (`color.blue.$root` beside `color.blue.500`), a token or group named `value`, `type` or `description`, and a context whose name starts with `$` (`$themes`, `$metadata` and every other `$` key are Tokens Studio's own, and are not read back as token sets). Such exports used to lose tokens on import. With `preserve_references`, a reference names the key its target is written at (`{a}` for `a.$root`) and is written as the resolved value when the exported set does not hold the target. References are kept per mode: a mode inherits a reference it leaves unchanged (read against the mode's tokens it gives the mode's value), writes a reference of its own where it points the token somewhere else or the default set has a plain value, and writes a plain value where it has one, even when that equals what the default set's reference would give there. Before, every mode wrote such tokens as resolved values, so an imported mode lost its references. This needs each mode's token graph: builds and `kento export` supply it, and a direct `export_tokens_studio` call does through `TokensStudioOptions::set_graphs` (without it a mode writes values, as before). Which tokens a mode writes at all is set out under the composite-values item above ("Modes"). Figma export rejects two tokens with one variable name.
- **`kento export` (npm) exits non-zero when the export fails**; it no longer falls back to exporting the default context alone. It also builds only the export itself (new `exportProject(manifestToml, files, format, contexts)` in the package), so a configured target neither blocks the export nor is mistaken for it.
- **SCSS `preserve_references`**: a reference inside `$kento-themes` or a theme mixin is written as `$name` only when the module declares that variable with the value the target has in that theme, and as the resolved value otherwise. (`$a-y` is the default context's `a.y`; a theme that changes `a.y` used to read the default value through it.)
- **Panda**: a token's `token()` name drops every `DEFAULT` segment, as Panda does; two tokens behind one such name are a collision.

### Changed — Rust API (`kento-compiler`)

- These helpers now return `Result<_, CompileError>` and fail with `CompileError::ContextResolution` when a context they read does not resolve (they used to skip it silently). Success values are unchanged.

  | Function | Before | Now |
  | --- | --- | --- |
  | `generate_context_stylesheet`, `generate_context_stylesheet_from_ir` | `GeneratedFile` | `Result<GeneratedFile, CompileError>` |
  | `generate_multi_context_scss`, `generate_multi_context_lit`, `generate_multi_context_panda` | `GeneratedFile` | `Result<GeneratedFile, CompileError>` |
  | `generate_multi_context_stylex`, `generate_multi_context_vanilla_extract` | `Result<GeneratedFile, PluginError>` | `Result<GeneratedFile, CompileError>` (a plugin error is `CompileError::Plugin`) |
  | `generate_multi_context_android_xml`, `generate_multi_context_xcassets` | `Vec<GeneratedFile>` | `Result<Vec<GeneratedFile>, CompileError>` |
  | `render_multi_axis_typescript`, `render_multi_axis_rn` | `String` | `Result<String, CompileError>` |

- New `CompileError` variants: `Collisions(CollisionReport)`, `ContextResolution(ContextFailureReport)`, `RoleConflicts(RoleConflictReport)`, `StrandedTokens(StrandedTokenReport)`. Match exhaustively or add a wildcard arm. `Collision::kind` is one of `Name`, `LeafGroup`, `Reserved`, `Generated`, `File`.
- The seven `generate_multi_context_*` helpers also fail with `CompileError::StrandedTokens` for a token their format has no declaration for (see the migration notes); the report's `target` is empty for such a direct call. `render_multi_context_flutter`, `render_multi_context_swift` and `render_multi_context_kotlin` return a `String` and cannot fail: called directly they behave as before (Swift and Kotlin leave the token out, Flutter omits a required argument), and their documentation now states the precondition that every token of `themes` is in `base`. New `render_multi_context_flutter_checked`, `render_multi_context_swift_checked` and `render_multi_context_kotlin_checked` take the same arguments and return `Result<String, CompileError>`, failing with `StrandedTokens` instead; prefer them unless the inputs are known to satisfy the precondition. A configured build reports the token either way.
- `StrandedToken` has new fields `reason: StrandedReason` and `other_context: Option<String>`. `StrandedReason` is `#[non_exhaustive]`: `NoGroupFile`, `NoDeclaration(&'static str)`, `DefaultType { is, needs }`, `Contested(&'static str)`.
- Ledger: `Unplaced` (an entry of `EmitLedger::unplaced()`) has a new public field `why: UnplacedWhy`, and `UnplacedWhy` (`Undeclared`, `DefaultType(&'static str)`, `Contested(Arc<str>)`) is re-exported from the crate root. Code that builds an `Unplaced` literal or destructures one exhaustively needs the field.
- `kento-wasm` (Rust callers of the crate, not the JS API): `import_figma_json` and `import_css_json` take a second argument, `roles: Option<bool>`. Pass `None` for the previous behaviour. From JavaScript the argument is optional, so existing `importFigma(json)` / `importCss(css)` calls are unaffected.
- `kento-parser`: new `expand_extends_traced` and `parse_value_into_traced`, which do what `expand_extends` and `parse_value_into` do and also return, from the same single expansion, each inherited token with the group whose `$extends` places it (`InheritedToken`). The resolver uses them, so tracking what a context supplies costs no extra expansion.
- `kento-resolver`: `ResolverRunOutput` has a new public field `context_tokens: BTreeMap<String, BTreeSet<TokenPath>>`: per modifier, the tokens its active context's own sources supply. That is every token they declare (even with the value it already had, and even if a later layer overrides it), plus every token that an `$extends` they declare places in its group, when that directive is still the group's after all layers are merged. A token the group declares itself is not listed on that account. Where a nested group has an independent `$extends` of its own, a token only the nested directive brings is the nested directive's (it would still be there with the outer one removed), and a token both would bring is the outer directive's. Known limitation: a token that only depends on what the context declares, through an alias or through an `$extends` declared in another layer, is not listed. Build the struct with `..Default::default()` and match it with `..`; a resolver callback that returns a hand-made `ResolverRunOutput` without the field is treated as supplying nothing, so its contexts take part in checks only by value and must fill the field for an explicit default assignment to count.
- **Checked exports.** `export_figma_variables` and `export_tokens_studio` return the document unchecked, as before. For the guarantees of `kento export`, call the new `export_figma_variables_checked` / `export_tokens_studio_checked`, or wrap any export in `ledger::checked_export(id, plugin, destination, || ...)`; both return `Err(CollisionReport)` instead of a lossy document.
- Docs: `render_html_catalog_with_rem_base`, `render_multi_context_html_catalog_with_rem_base` and `docs_rem_base(&config)`; `kento docs` now draws previews at the `rem_base` of the first docs target (`docs`, `documentation` or `html`). `render_html_catalog_from_ledger` and `render_multi_context_html_catalog_from_ledger` take a `rem_base: f64` argument (pass `docs_rem_base(&config)`, or 16 for the old behaviour).
- `kento-wasm`: new `export_project_json` / `exportProject`.
- Root key (see Added): new `InteropError::InvalidRootKey` variant, and a new public field `root_key: Option<String>` on `kento_core::TargetConfig` (code that builds a `TargetConfig` literal without `..Default::default()` needs the field). `kento-wasm` Rust signatures: `export_project_json` and `export_project_wasm` take a trailing `root_key` argument, and `import_tokens_studio_json` a second one; pass `None` for the previous behaviour. `export_tokens_studio_json` is unchanged, with the new `export_tokens_studio_json_with` beside it. From JavaScript the arguments are optional.
- Where a context's tokens come from: new public field `context_origins` on `kento_resolver::ResolverRunOutput`, `kento_compiler::CheckOutput` and `kento_compiler::ContextSnapshot` (for each modifier, the source entry that declares each token the active context sets: `$ref <target>` for a reference, `<modifier>/<context>#<index>` for an inline source), and `set_origins` on `TokensStudioOptions`. Code that builds a `CheckOutput` or `ContextSnapshot` literal needs the field; an empty map is the previous behaviour.
- Import warnings: new public field `warnings: Vec<String>` on `kento_compiler::ImportedProject` (code that builds the struct literally needs the field; it deserializes as empty when absent). Only the Tokens Studio import fills it, for the line-height limitation above.

## [0.4.0] - 2026-12-12

### Added

- **Unified Multi-Axis Resolved IR (`MultiAxisIR`)**:
  - Shared multi-context / multi-axis intermediate representation across all built-in targets, `kento test`, `kento audit`, and WebAssembly (`kento-wasm`), resolving single-axis slices once per build and automatically detecting invariant tokens and non-orthogonal compound interactions.
  - Eliminated duplicated multi-context dispatch and test-runner code between native CLI and WebAssembly builds.
- **First-Class Multi-Context & Multi-Axis Codegen for TypeScript, React Native, and CSS**:
  - **TypeScript (`contexts = true`, `css_vars = true`)**: emits strongly-typed `tokens`, `invariantTokens`, `themes`, per-axis `axes`, `defaultTheme`, `defaultContexts`, `compoundOverrides`, `resolveTokens(selection)`, `contextAttributes(selection)`, union types, and prefix-aware `cssVarNames`, `cssVars` (`var(--<prefix>-...)`), and `cssVar(token)` helpers.
  - **React Native (`contexts = true`)**: emits `tokens`, `invariantTokens`, `themes`, per-axis `axes`, `defaultContexts`, `compoundOverrides`, `resolveTokens(selection)`, and `createStyles(themeOrContexts)` with full RN lowering (gamut-mapped `#rrggbb` / `rgba(...)` colors, configurable `rem_base` numeric dp, numeric durations & `zIndex`, and RN shadow objects with accurate zero-elevation handling).
  - **Multi-Axis CSS / Tailwind**: emits independent orthogonal per-axis selectors without combinatorial explosion, and automatically emits compound selector blocks (supporting explicit compound `mode_selectors` like `"theme=dark,density=hmi"`, composed selectors, and nested `@media` rules) only when axes interact non-orthogonally.
  - **Multi-Axis `kento test` Filters**: supports single-axis filters (e.g. `contexts = ["theme=high-contrast"]` for WCAG AAA `7.0:1`) and compound conjunction filters (`contexts = ["theme=high-contrast,density=hmi"]`) on both `[[tests.contrast]]` and `[[tests.require]]`.
- **Codebase-to-Token Enforcement (`kento audit` & `@tamesystems/kento/lint`)**:
  - New `kento audit` CLI command (native & `npx kento`), `[audit]` configuration in `kento.toml`, and `auditProject` / `auditDirectory` / `exportAuditManifest` APIs.
  - Flags raw color literals (`#hex`, `rgb()`, `rgba()`, `hsl()`, `oklch()`, etc.) with perceptual `OKLab` (`ΔE_OK`) closest-token suggestions, raw/off-scale `fontSize` literals, raw `zIndex` numbers, and broken or deprecated `var(--<prefix>-...)` references across `.ts`, `.tsx`, `.js`, `.jsx`, `.css`, and `.scss` (including top-level SCSS `$var` declarations), while automatically ignoring Kento-generated outputs, test files, SVG/data URIs, URLs, CSS ID selectors, allowlists, and `kento-audit-ignore` directives.
  - Supports `--unused` (with transitive alias closure), `--write-baseline` / `--baseline` incremental ratchet mode, and `text`, `json`, `sarif` (SARIF 2.1.0), and `markdown` output formats.
  - Added zero-dependency `@tamesystems/kento/lint` plugin (`createKentoLintPlugin`, `kentoLintPlugin`, `rules`, `configs.recommended`) compatible with both Oxlint JS plugins and ESLint flat config (`no-raw-color`, `no-raw-font-size`, `no-raw-z-index`, `no-invalid-css-var`).
- **Built-In CI Drift Gate (`kento build --check` & `checkBuild`)**:
  - Compares freshly generated target outputs against existing files on disk (or in memory) without mutating disk, reporting `up_to_date`, `stale`, and `missing` files clearly and exiting non-zero on drift.
- **Color Perceptual Distance & CSS Color Literal Parser (`kento-color`)**:
  - Added `ColorValue::to_oklab`, `ColorValue::delta_e_ok`, `ColorValue::perceptual_distance`, and `ColorValue::parse_css`.

## [0.3.0] - 2026-12-10

### Added

- **2 New Importers (4 Total)**:
  - **CSS Custom Properties (`kento import css` / `importCss`)**: parses `--custom-property` declarations across `:root`, `[data-theme]`, class selectors, and `@media (prefers-color-scheme: dark)` blocks into strict DTCG 2025.10 tokens, preserving `var(--...)` aliases, CSS Color 4 (`#hex`, `rgb()`, `hsl()`, `oklch()`, `color(display-p3 ...)`), dimensions, durations, font weights, and multi-mode resolvers.
  - **Style Dictionary v3/v4 (`kento import style-dictionary` / `importStyleDictionary`)**: migrates legacy `value`/`type`/`comment` and CTI-inferred trees (`color`, `size`/`spacing`, `font`, `time`, `shadow`, `border`) with `{alias}` preservation into strict DTCG 2025.10.
- **4 New Built-In Targets (21 Total)**:
  - **Lit / Web Components Constructable Stylesheets (`lit` / `css-sheet`)**: emits `export const tokens = new CSSStyleSheet();` with `:host` / `:host([data-theme=...])` scopes for Shadow DOM design systems.
  - **Canonical DTCG Bundle (`dtcg-bundle`)**: merges multi-file, `$extends`, and resolver-ordered sources into a single distributable DTCG 2025.10 JSON artifact with alias and metadata preservation.
  - **Panda CSS Preset (`panda`)**: emits `definePreset(...)` with `theme.tokens` and multi-context `theme.semanticTokens` (`_dark`, `_highContrast`, etc.).
  - **UnoCSS Preset (`unocss`)**: emits a typed UnoCSS preset (`theme.colors`, `spacing`, `borderRadius`, `fontSize`, `fontFamily`, `boxShadow`) wired to CSS variables or resolved values.
- **Modern CSS & SCSS Upgrades**:
  - CSS Color 5 `light_dark = true` (`color-scheme: light dark;` + `light-dark(<light>, <dark>)`) for two-context light/dark themes.
  - `base_selector` customization (`:root`, `:host`, `[data-theme]`, etc.) across CSS & Tailwind.
  - CSS Houdini `register_properties = true` (`@property --token { syntax; inherits; initial-value; }`) for animatable color, dimension, and number tokens.
  - SCSS `mixins = true` (`@mixin kento-theme-<context>`) for scoped Sass theming.
- **Fluid Dimensions & Forced-Colors Extensions**:
  - `$extensions["org.kento.fluid"]` compiles explicit or viewport-interpolated fluid typography & spacing into CSS `clamp(min, preferred, max)`.
  - `$extensions["org.kento.forcedColors"]` emits `@media (forced-colors: active)` overrides validated against CSS Color 4 System Colors (`Canvas`, `CanvasText`, `LinkText`, `Highlight`, `ButtonText`, etc.).
- **Multi-Context Native Targets**:
  - **SwiftUI (`swift`)**: emits a multi-context `KentoTheme` struct with `static let light` / `dark` presets and dynamic `adaptiveColor(light:dark:)` helpers.
  - **Kotlin / Jetpack Compose (`kotlin`)**: emits `@Immutable data class KentoTheme` + `CompositionLocalProvider` (`LocalKentoTheme`) with per-context instances.
  - **iOS Asset Catalog (`xcassets`)**: supports combined `luminosity: dark` + `contrast: high` appearance sets alongside `dark` and `high-contrast`.
- **Expanded Real-World DTCG 2025.10 Corpus (24 Design Systems, 9,645 Tokens)**:
  - Added 17 production design system ports to `examples/real-world/` and the live Playground: Vercel Geist, Porsche v3, Red Hat UX, Visa Nova, Palantir Blueprint, Cisco Momentum, eBay Evo, VMware Clarity, HashiCorp Helios, Workday Canvas, Adobe Spectrum 2, Dell DDS, JSTOR Pharos, Instructure UI, USWDS, Salesforce Lightning (SLDS), and GOV.UK.

## [0.2.1] - 2026-12-10

### Changed

- **Redesigned Generated HTML Token Catalog (`kento docs` / `plugin = "docs"`)**:
  - Zero-dependency, self-contained 3-column documentation portal inspired by Scalar, Fumadocs, Mintlify, and Fern: left Group & Type navigation tree, grouped main reference with visual color swatch cards & Table toggle, and a right sticky Token Inspector.
  - Added `⌘K` / `/` command palette, 4×2 multi-platform copyable code tabs (`CSS`, `TW v4`, `TS`, `RN`, `Swift`, `Kotlin`, `Flutter`, `SCSS`), clickable alias lineage & blast-radius dependents, interactive **Across Contexts** switcher, inline SVG cubic-bezier plots, and light/dark UI support with responsive mobile card layouts.
- **Fixed** translucent color contrast badges in generated docs to use alpha-composited WCAG 2.1 contrast (`contrast_ratio_over`) with checkerboard swatch previews.

## [0.2.0] - 2026-12-10

### Added

- **8 New Built-In Targets (17 Total)**
  - **Flutter / Dart (`flutter`)**: `Color(0xAARRGGBB)`, `double` (scaled by `rem_base`), `FontWeight`, `TextStyle`, `BoxShadow`, `Duration`, `Cubic`, plus multi-context `ThemeExtension<KentoTheme>` with `copyWith` & `lerp`.
  - **SCSS / Sass (`scss`)**: `!default` variables with alias preservation, `$kento-tokens`, and multi-context `$kento-themes` map.
  - **Android XML Resources (`android-xml`)**: `<color>`, `<dimen>` (`dp`/`sp`), `<integer>`, `<string>`, plus automatic `values-night/` and `values-<ctx>/` override files.
  - **iOS Asset Catalog (`xcassets`)**: `Contents.json` + `<Name>.colorset/Contents.json` with native `display-p3` wide-gamut colors and automatic `luminosity: dark` / `contrast: high` appearances.
  - **Tailwind CSS v3 Preset (`tailwind-v3`)**: typed `kentoPreset` (`theme.extend`) with optional `preserve_references` CSS variable bindings.
  - **StyleX (`stylex`) & vanilla-extract (`vanilla-extract`)**: `stylex.defineVars` + `stylex.createTheme`, and `createThemeContract` + `createTheme` across all modifier contexts.
  - **Bidirectional Tokens Studio Export (`tokens-studio` & `kento export tokens-studio`)**: multi-set JSON export (`$themes`, `$metadata.tokenSetOrder`) with full round-trip compatibility into `kento import tokens-studio`.
- **Uniwind `@variant` Support on Tailwind v4 (`uniwind = true`)**: splits invariant tokens into `@theme` and emits all context-varying tokens inside `@layer theme { :root { @variant dark { … } @variant light { … } } }` (with `mode_selectors` and `gamut_fallbacks` support).
- **Alpha-Composited WCAG 2.1 Contrast**:
  - Added Porter-Duff `source-over` compositing (`ColorValue::composite_over`, `contrast_ratio_over`, WASM `compositeColor`, `checkColorContrast(fg, bg, over?)`).
  - `[[tests.contrast]]` and MCP `check_contrast` automatically composite translucent foregrounds onto surfaces and support `over = "<surface.token>"` for translucent tonal fills painted over opaque surfaces.
- **WASM CLI `-V` / `--version`** flag support in `@tamesystems/kento`.

## [0.1.1] - 2026-12-10

### Fixed

- Normalized `@tamesystems/kento` `package.json` `bin` path (`bin/kento.mjs`) and enabled zero-secret GitHub Actions OIDC Trusted Publishing with Sigstore SLSA v1 provenance.

## [0.1.0] - 2026-12-10

### Added

- **DTCG 2025.10 Core Specification Support**
  - Full Format module parser (`$value`, `$type` inheritance, `$root` group tokens, `$extends` deep-merge inheritance, `$deprecated`, `$extensions`, curly-brace `{alias}` and JSON Pointer `{ "$ref": "#/..." }` resolution including composite sub-properties).
  - Complete Color module supporting all 14 DTCG 2025.10 color spaces (`srgb`, `srgb-linear`, `hsl`, `hwb`, `lab`, `lch`, `oklab`, `oklch`, `display-p3`, `a98-rgb`, `prophoto-rgb`, `rec2020`, `xyz-d50`, `xyz-d65`), `"none"` missing channel keywords, CSS Color 4 OKLCH binary-search gamut mapping, and WCAG 2.1 relative luminance & contrast ratio math.
  - Full Resolver module (`*.resolver.json` v2025.10) supporting `sets`, `modifiers`, `contexts`, `resolutionOrder`, and contextual resolution both on disk and in virtual memory.
- **Built-in Target Generators (9 Platforms)**
  - CSS custom properties (`css`, with `preserve_references`, `contexts`, `@layer`, custom `mode_selectors`, and `@supports` wide-gamut fallbacks)
  - Tailwind CSS v4 `@theme` (`tailwind`, with `preserve_references`, `contexts`, `@layer`, custom `mode_selectors`, and `@supports` wide-gamut fallbacks)
  - Per-target filtering and output shaping (`include`, `exclude`, `prefix`, `strip_prefix`, `split_by_group`) across all targets
  - TypeScript (`typescript`)
  - React Native `StyleSheet` (`react-native`, with multi-theme `createStyles` and configurable `rem_base`)
  - SwiftUI (`swift`, with configurable `rem_base`)
  - Kotlin / Jetpack Compose (`kotlin`, with configurable `rem_base`)
  - Figma Variables JSON (`figma`, single & multi-mode with `VARIABLE_ALIAS` preservation)
  - Self-contained Static HTML Documentation Catalog (`docs`, with live multi-context switcher, type-filter pills, search, contrast badges, and click-to-copy)
  - Canonical Resolved JSON (`json`)
- **Sandboxed External WebAssembly Plugins (`kento_plugin_v1`)**
  - Fuel-metered, zero-import `wasmi` host (`kento-plugin-wasm`) supporting both external `.wasm` generators and `[validation]` validators.
  - Zero-`unsafe` Rust plugin authoring SDK (`kento-plugin-sdk`) with `kento_generator!` and `kento_validator!` macros.
  - Pure-Rust FIPS 180-4 SHA-256 plugin integrity pinning (`sha256`, `[validation.checksums]`, `path@sha256:<hex>`) and `kento plugin new|hash|verify` CLI commands.
- **Developer Toolchain & CI Automation**
  - Full CLI: `init`, `check` (`--lenient`), `resolve` (`--lenient`), `build` (`--lenient`), `fix` (`--dry-run`, `--check`), `inspect`, `diff`, `lint`, `format`, `test`, `import` (including stdin `-`), `export`, `plugin`, `docs`, `watch`, `mcp`, `lsp`.
  - Zero-config auto-discovery across CLI, MCP, and `npx kento` (works directly on directories, `*.resolver.json`, or `*.tokens.json` with no `kento.toml` required).
  - Exact JSON `line:col` source spans surfaced in CLI diagnostics, GitHub Actions annotations, and LSP diagnostics.
  - Configurable built-in policy rules under `[validation.rules]` (`naming_case`, `require_description`, `no_raw_values_in`, `allowed_color_spaces`, `max_alias_depth`).
  - Mechanical DTCG autofixer (`kento fix` & WASM `fixDocument`) and `--lenient` migration mode for upgrading messy real-world token repositories.
  - Declarative `kento test` assertion engine (modifier context parity, WCAG 2.1 contrast invariants, required token contracts, deprecation rules).
  - Bidirectional Figma Variables & Tokens Studio interop (`kento import`, `kento export`).
  - GitHub-Flavored Markdown reporters (`--format markdown`) and reusable GitHub Action (`action.yml`) with deduplicated PR impact comments.
- **Ecosystem Integrations**
  - `@tamesystems/kento` npm/WebAssembly package (`packages/kento`) with full browser/Figma/Node API and zero-Rust `npx kento` CLI.
  - Model Context Protocol (MCP) JSON-RPC 2.0 server (`kento mcp`) for AI coding agents.
  - Language Server Protocol (LSP) server (`kento lsp`) and VS Code / Cursor extension (`editors/vscode`).
  - Zero-backend interactive browser playground (`apps/playground`) preloaded with 6 real-world design systems and a one-click `Fix DTCG` button, with GitHub Pages deployment (`.github/workflows/pages.yml`).
  - 7-brand real-world open-source token corpus (`examples/real-world/`) and reproducible benchmark suite (`benchmarks/`) comparing Kento against Terrazzo and Style Dictionary v4.
  - Comprehensive DTCG 2025.10 conformance suite and Tear (`tear-pbt`) property-based fuzz suite.
