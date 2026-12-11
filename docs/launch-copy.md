# Kento v0.1.0 Launch Copy

Ready-to-post technical announcements for Show HN, X / Bluesky, and Reddit. All numbers are verified on Apple M3 (`darwin/arm64`) against `@terrazzo/cli 2.11.0` and `style-dictionary 4.4.0` (`benchmarks/run.mjs`).

---

## Show HN

**Title:** Show HN: Kento – DTCG 2025.10 design token compiler in Rust and WebAssembly

**Body:**
Hi HN,

I built **Kento**, an open-source compiler and toolchain for the W3C **DTCG 2025.10** design token specification (Format, Color, and Resolver modules), written in Rust and also compiled to WebAssembly (`@tamesystems/kento`).

- **Live browser playground (100% client-side WASM):** https://tamesystems.github.io/kento/
- **GitHub + v0.1.0 binaries:** https://github.com/tamesystems/kento
- **Docs:** https://tamesystems.github.io/kento/docs.html

### Why build another token tool?
Most existing token pipelines treat tokens as untyped JSON maps in Node.js, slow down CI, and require custom JS transforms to handle wide-gamut colors or multi-theme contexts. Kento treats design tokens as a typed dependency graph:

1. **Full DTCG 2025.10 spec:** All 13 token types, `$root`, `$extends`, `{alias}` & JSON Pointer `$ref`, all 14 CSS Color 4 spaces (`oklch`, `display-p3`, `lab`, `rec2020`, …) with binary-search OKLCH gamut mapping, and `.resolver.json` multi-context resolution (`sets`, `modifiers`, `contexts`).
2. **9 built-in targets:** CSS (with `@layer`, custom `mode_selectors`, and `@supports` wide-gamut fallbacks), Tailwind v4 `@theme`, TypeScript, React Native `StyleSheet`, SwiftUI, Kotlin Compose, Figma Variables JSON, static HTML docs, and canonical JSON.
3. **`kento fix` & `--lenient`:** We ran Kento against 7 real-world open-source token repos (3,981 tokens across Shopify Polaris, GitHub Primer, Figma SDS, IBM Carbon, Microsoft Fluent 2, Adobe Spectrum, and Apple HIG) and turned the real spec quirks we found (3-digit `#000` fallbacks, string/numeric `letterSpacing`, empty zero units, vendor keys in typography) into an idempotent autofixer. Figma SDS drops from 19 → 0 strict errors and Microsoft Fluent 2 drops from 32 → 0; you can watch the live diff in the browser playground.
4. **Speed (Apple M3, median of 7 cold CLI runs, single CSS target):**
   - Shopify Polaris (67 tokens): **2.3ms** vs Terrazzo 2.11 (`152.8ms`, 66.6×) and Style Dictionary 4.4 (`111.4ms`, 48.6×)
   - Figma SDS (298 tokens): **3.2ms** vs Terrazzo (`193.2ms`, 60×) and Style Dictionary (`125.6ms`, 39×)
   - 2,500-token stress corpus: **12.9ms** vs Terrazzo (`536.8ms`, 41.5×) and Style Dictionary (`210.1ms`, 16.3×)
   - Multi-context 52-file GitHub Primer (6 contexts → CSS): **104.2ms**
5. **Governance & extensibility:** Declarative WCAG 2.1 contrast & context-parity assertions (`kento test`), SemVer blast-radius diffs (`kento diff --fail-on-breaking --format markdown`), sandboxed fuel-metered `.wasm` plugins (`wasmi` + SHA-256 pinning), an LSP server + VS Code extension, an offline Figma plugin, and an MCP server (`kento mcp`) so coding agents query your real tokens instead of guessing hex codes.

Testing-wise, every commit runs 16 conformance suites (68 deterministic tests + 32 Tear property/fuzz tests executing 6,250 randomized runs) plus all 7 real-world brands.

Would love feedback on the DTCG 2025.10 edge cases, the `kento fix` migration workflow, or targets you'd want next.

---

## X / Bluesky Thread (Short Form)

**Post 1:**
Introducing **Kento** (`v0.1.0`) — an open-source DTCG 2025.10 design token compiler in Rust & WebAssembly.

- 41–66× faster than Terrazzo, 16–48× faster than Style Dictionary (2.3ms Polaris, 12.9ms for 2,500 tokens)
- All 14 DTCG Color spaces + OKLCH gamut mapping + WCAG 2.1 contrast tests
- 9 native targets (CSS, Tailwind v4, TS, React Native, SwiftUI, Kotlin, Figma, Docs, JSON)
- `kento fix` autofixer + sandboxed `.wasm` plugins + MCP & LSP

Try it right in your browser (100% client-side WASM): https://tamesystems.github.io/kento/
Repo: https://github.com/tamesystems/kento

**Post 2:**
We tested Kento against 7 real open-source design systems (3,981 tokens across GitHub Primer, Adobe Spectrum, Figma SDS, IBM Carbon, Microsoft Fluent 2, Shopify Polaris, Apple HIG).

Load Figma SDS or Microsoft Fluent 2 in the browser playground, click **Diff**, and watch `kento fix` upgrade them to 0 strict DTCG 2025.10 errors live.

**Post 3:**
Install the native binary in one line (SHA-256 verified):

```sh
curl -fsSL https://tamesystems.github.io/kento/install.sh | sh
```

Zero config required — point `kento check` or `kento build` straight at any `*.resolver.json` or `*.tokens.json` directory.

---

## Reddit (`r/rust`, `r/Frontend`, `r/DesignSystems`)

**Title:** Kento v0.1.0: A DTCG 2025.10 design token compiler in Rust + WebAssembly (41–66× faster than Node toolchains, live WASM playground)

Use the Show HN body above; on `r/rust`, call out the 12-crate workspace, zero-`unsafe` `kento-plugin-sdk`, `wasmi` fuel-metered plugin sandbox with pure-Rust FIPS SHA-256 pinning, and 32 Tear (`tear-pbt`) property/fuzz test suites (6,250 randomized runs per pass).
