//! Embedded stylesheet for Kento's generated static HTML token documentation catalog.
//!
//! Design language draws from Fumadocs (crisp neutral hairlines & spacing rhythm),
//! Scalar & Fern (3-column nav / reference / sticky inspector), and Mintlify (airy typography,
//! visual palette cards, and `⌘K` command search).

pub(crate) const CATALOG_CSS: &str = r#"
  :root {
    --bg: #ffffff;
    --bg-subtle: #fafafa;
    --bg-elevated: #ffffff;
    --bg-muted: #f4f4f5;
    --bg-hover: #f4f4f5;
    --bg-active: #eceef2;
    --border: rgba(15, 23, 42, 0.09);
    --border-strong: rgba(15, 23, 42, 0.16);
    --fg: #09090b;
    --fg-secondary: #3f3f46;
    --muted: #71717a;
    --subtle: #a1a1aa;
    --accent: #e04a42;
    --accent-soft: rgba(224, 74, 66, 0.1);
    --accent-fg: #c2352d;
    --ok: #15803d;
    --ok-soft: rgba(21, 128, 61, 0.1);
    --warn: #b45309;
    --warn-soft: rgba(180, 83, 9, 0.12);
    --err: #b91c1c;
    --err-soft: rgba(185, 28, 28, 0.1);
    --code-bg: #f4f4f5;
    --code-fg: #18181b;
    --checker-a: #e4e4e7;
    --checker-b: #ffffff;
    --shadow-sm: 0 1px 2px rgba(9, 9, 11, 0.04);
    --shadow-md: 0 8px 24px -6px rgba(9, 9, 11, 0.08), 0 2px 6px rgba(9, 9, 11, 0.04);
    --shadow-lg: 0 24px 64px -12px rgba(9, 9, 11, 0.22);
    --radius-sm: 6px;
    --radius-md: 9px;
    --radius-lg: 12px;
    --sans: "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    --mono: "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    --header-h: 56px;
    --sidebar-w: 248px;
    --inspector-w: 336px;
    /* Fixed sample surfaces: shadows and borders are judged on a light and a dark
       surface whichever UI theme is active. */
    --sample-light: #f4f4f5;
    --sample-light-card: #ffffff;
    --sample-dark: #18181b;
    --sample-dark-card: #27272a;
  }

  [data-ui="dark"] {
    --bg: #09090b;
    --bg-subtle: #0e0e11;
    --bg-elevated: #121216;
    --bg-muted: #18181d;
    --bg-hover: #1c1c22;
    --bg-active: #23232b;
    --border: rgba(255, 255, 255, 0.085);
    --border-strong: rgba(255, 255, 255, 0.16);
    --fg: #fafafa;
    --fg-secondary: #d4d4d8;
    --muted: #a1a1aa;
    --subtle: #71717a;
    --accent: #f05249;
    --accent-soft: rgba(240, 82, 73, 0.14);
    --accent-fg: #ff7b73;
    --ok: #4ade80;
    --ok-soft: rgba(74, 222, 128, 0.12);
    --warn: #fbbf24;
    --warn-soft: rgba(251, 191, 36, 0.14);
    --err: #f87171;
    --err-soft: rgba(248, 113, 113, 0.14);
    --code-bg: #16161b;
    --code-fg: #e4e4e7;
    --checker-a: #27272a;
    --checker-b: #18181b;
    --shadow-sm: 0 1px 2px rgba(0, 0, 0, 0.35);
    --shadow-md: 0 12px 32px -8px rgba(0, 0, 0, 0.5);
    --shadow-lg: 0 28px 72px -12px rgba(0, 0, 0, 0.72);
  }

  *, *::before, *::after { box-sizing: border-box; }
  html { scroll-behavior: smooth; color-scheme: light; }
  html[data-ui="dark"] { color-scheme: dark; }

  body {
    margin: 0;
    font-family: var(--sans);
    background: var(--bg);
    color: var(--fg);
    font-size: 14px;
    line-height: 1.5;
    -webkit-font-smoothing: antialiased;
    text-rendering: optimizeLegibility;
  }

  /* Subtle scrollbars */
  * { scrollbar-width: thin; scrollbar-color: var(--border-strong) transparent; }
  *::-webkit-scrollbar { width: 8px; height: 8px; }
  *::-webkit-scrollbar-track { background: transparent; }
  *::-webkit-scrollbar-thumb {
    background: var(--border-strong);
    border-radius: 999px;
    border: 2px solid transparent;
    background-clip: content-box;
  }

  /* ── Top Navigation Bar (Fumadocs / Mintlify glass header) ── */
  .topbar {
    position: sticky;
    top: 0;
    z-index: 40;
    height: var(--header-h);
    background: color-mix(in srgb, var(--bg) 86%, transparent);
    backdrop-filter: blur(12px);
    -webkit-backdrop-filter: blur(12px);
    border-bottom: 1px solid var(--border);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 0 20px;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .brand-mark {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    background: #0f1117;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    border: 1px solid rgba(255, 255, 255, 0.12);
  }
  .brand-title {
    font-size: 14.5px;
    font-weight: 650;
    letter-spacing: -0.02em;
    color: var(--fg);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .brand-sep { color: var(--subtle); font-weight: 400; }
  .brand-sub {
    font-size: 12px;
    color: var(--muted);
    font-family: var(--mono);
    white-space: nowrap;
  }

  .topbar-center {
    flex: 1;
    max-width: 380px;
    display: flex;
    justify-content: center;
  }

  .search-trigger {
    width: 100%;
    height: 34px;
    padding: 0 10px 0 11px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--muted);
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
    font-family: inherit;
    font-size: 13px;
    transition: border-color 120ms ease, background 120ms ease, color 120ms ease;
  }
  .search-trigger:hover {
    border-color: var(--border-strong);
    background: var(--bg-hover);
    color: var(--fg-secondary);
  }
  .search-trigger span.placeholder { flex: 1; text-align: left; }
  .kbd {
    font-family: var(--mono);
    font-size: 11px;
    line-height: 1;
    padding: 3px 5px;
    border-radius: 5px;
    border: 1px solid var(--border);
    background: var(--bg-elevated);
    color: var(--muted);
  }

  .topbar-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .segmented {
    display: inline-flex;
    align-items: center;
    padding: 2px;
    border-radius: var(--radius-md);
    background: var(--bg-muted);
    border: 1px solid var(--border);
    gap: 2px;
  }
  .segmented button {
    height: 28px;
    padding: 0 10px;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--muted);
    font-family: inherit;
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    transition: background 120ms ease, color 120ms ease;
  }
  .segmented button:hover { color: var(--fg); }
  .segmented button.active {
    background: var(--bg-elevated);
    color: var(--fg);
    box-shadow: var(--shadow-sm);
  }

  .ctx-select-wrap {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  select#ctx {
    height: 32px;
    padding: 0 26px 0 10px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--fg);
    font-family: var(--mono);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    outline: none;
  }
  select#ctx:hover, select#ctx:focus { border-color: var(--border-strong); }

  .icon-btn {
    height: 32px;
    padding: 0 10px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--fg-secondary);
    font-family: inherit;
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    transition: border-color 120ms ease, background 120ms ease, color 120ms ease;
  }
  .icon-btn:hover {
    border-color: var(--border-strong);
    background: var(--bg-hover);
    color: var(--fg);
  }
  .mobile-menu-btn { display: none; }

  /* ── 3-Column Documentation Shell (Scalar / Fumadocs / Fern) ── */
  .shell {
    display: grid;
    grid-template-columns: var(--sidebar-w) minmax(0, 1fr) var(--inspector-w);
    align-items: stretch;
    max-width: 1640px;
    margin: 0 auto;
  }

  /* ── Left Sidebar ── */
  .sidebar {
    border-right: 1px solid var(--border);
    background: var(--bg-subtle);
  }
  .sidebar-inner {
    position: sticky;
    top: var(--header-h);
    padding: 18px 12px 24px;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .nav-section-title {
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--muted);
    padding: 0 10px 6px;
  }

  .nav-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .nav-item {
    width: 100%;
    border: none;
    background: transparent;
    color: var(--fg-secondary);
    font-family: inherit;
    font-size: 13px;
    font-weight: 450;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    text-decoration: none;
    text-align: left;
    transition: background 100ms ease, color 100ms ease;
  }
  .nav-item:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .nav-item.active {
    background: var(--bg-active);
    color: var(--fg);
    font-weight: 600;
  }
  .nav-item-label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .nav-count {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--subtle);
    flex-shrink: 0;
  }
  .nav-item.active .nav-count { color: var(--muted); }

  .type-dot {
    width: 7px;
    height: 7px;
    border-radius: 999px;
    flex-shrink: 0;
  }
  .dot-all { background: var(--fg); }
  .dot-color { background: #ec4899; }
  .dot-dimension { background: #3b82f6; }
  .dot-typography, .dot-fontFamily, .dot-fontWeight { background: #8b5cf6; }
  .dot-shadow, .dot-border, .dot-gradient { background: #14b8a6; }
  .dot-duration, .dot-cubicBezier, .dot-transition { background: #f59e0b; }
  .dot-number, .dot-strokeStyle, .dot-unknown { background: #71717a; }

  .sidebar-footer {
    margin-top: auto;
    padding: 12px 10px 0;
    border-top: 1px solid var(--border);
    font-size: 11.5px;
    color: var(--muted);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .sidebar-footer strong { color: var(--fg-secondary); font-weight: 600; }

  /* ── Center Reference Content ── */
  .main {
    min-width: 0;
    padding: 28px 36px 72px;
  }

  .hero-head {
    padding-bottom: 22px;
    border-bottom: 1px solid var(--border);
    margin-bottom: 24px;
  }
  .hero-head h1 {
    margin: 0;
    font-size: 26px;
    font-weight: 700;
    letter-spacing: -0.03em;
    line-height: 1.2;
  }
  .hero-sub {
    margin: 6px 0 0;
    font-size: 13.5px;
    color: var(--muted);
  }
  .hero-sub code {
    font-family: var(--mono);
    font-size: 12px;
    color: var(--fg-secondary);
    background: var(--code-bg);
    padding: 1px 6px;
    border-radius: 5px;
  }

  .stats-row {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 10px;
    margin-top: 18px;
  }
  .stat-card {
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    padding: 11px 14px;
  }
  .stat-val {
    font-family: var(--mono);
    font-size: 18px;
    font-weight: 650;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
    color: var(--fg);
    line-height: 1.2;
  }
  .stat-lbl {
    font-size: 11.5px;
    color: var(--muted);
    margin-top: 2px;
  }

  .filter-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin-bottom: 24px;
  }
  .filter-input-wrap {
    position: relative;
    flex: 1;
    min-width: 200px;
    max-width: 340px;
  }
  .filter-input-wrap svg {
    position: absolute;
    left: 10px;
    top: 50%;
    transform: translateY(-50%);
    color: var(--subtle);
    pointer-events: none;
  }
  input#q {
    width: 100%;
    height: 34px;
    padding: 0 12px 0 32px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--fg);
    font-family: inherit;
    font-size: 13px;
    outline: none;
    transition: border-color 120ms ease, background 120ms ease;
  }
  input#q:focus {
    border-color: var(--border-strong);
    background: var(--bg-elevated);
  }
  .result-meta {
    font-size: 12px;
    color: var(--muted);
    font-family: var(--mono);
  }

  /* ── Grouped Token Sections ── */
  .group-section {
    margin-bottom: 34px;
    scroll-margin-top: calc(var(--header-h) + 20px);
  }
  .group-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 12px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--border);
  }
  .group-head h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 650;
    letter-spacing: -0.015em;
    text-transform: capitalize;
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .group-anchor {
    color: var(--subtle);
    text-decoration: none;
    font-weight: 400;
    opacity: 0;
    transition: opacity 120ms ease;
  }
  .group-head:hover .group-anchor { opacity: 1; }
  .group-count {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--muted);
  }

  /* Visual Mode: Color Swatch Grid (Mintlify / Stripe / Radix style) */
  .color-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(196px, 1fr));
    gap: 12px;
  }
  .color-card {
    background: var(--bg-elevated);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    overflow: hidden;
    cursor: pointer;
    text-align: left;
    padding: 0;
    font-family: inherit;
    color: inherit;
    display: flex;
    flex-direction: column;
    transition: border-color 120ms ease, transform 120ms ease, box-shadow 120ms ease;
  }
  .color-card:hover {
    border-color: var(--border-strong);
    box-shadow: var(--shadow-sm);
    transform: translateY(-1px);
  }
  .color-card.selected {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }
  .swatch-hero {
    height: 68px;
    position: relative;
    background-image:
      linear-gradient(45deg, var(--checker-a) 25%, transparent 25%),
      linear-gradient(-45deg, var(--checker-a) 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, var(--checker-a) 75%),
      linear-gradient(-45deg, transparent 75%, var(--checker-a) 75%);
    background-size: 12px 12px;
    background-position: 0 0, 0 6px, 6px -6px, -6px 0;
    background-color: var(--checker-b);
    border-bottom: 1px solid var(--border);
  }
  .swatch-fill {
    position: absolute;
    inset: 0;
  }
  .swatch-badges {
    position: absolute;
    right: 8px;
    bottom: 8px;
    display: flex;
    gap: 4px;
  }
  .wcag-chip {
    font-family: var(--mono);
    font-size: 10px;
    font-weight: 650;
    padding: 2px 5px;
    border-radius: 4px;
    background: rgba(9, 9, 11, 0.72);
    color: #fafafa;
    backdrop-filter: blur(4px);
  }
  .color-card-body {
    padding: 10px 12px 11px;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .token-path {
    font-family: var(--mono);
    font-size: 12px;
    font-weight: 600;
    color: var(--fg);
    line-height: 1.38;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    overflow-wrap: break-word;
  }
  .token-path-prefix {
    color: var(--muted);
    font-weight: 450;
  }
  .token-val-mono {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .token-sub-meta {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    margin-top: 4px;
    font-size: 11px;
    color: var(--subtle);
  }

  /* Structured Token List / Table */
  .table-card {
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    overflow: hidden;
    background: var(--bg-elevated);
  }
  .token-table {
    width: 100%;
    border-collapse: collapse;
    table-layout: fixed;
  }
  .token-table th {
    text-align: left;
    padding: 9px 14px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--muted);
    background: var(--bg-subtle);
    border-bottom: 1px solid var(--border);
  }
  .token-table th.col-preview { width: 78px; }
  .token-table th.col-token { width: 34%; }
  .token-table th.col-value { width: 30%; }
  .token-table th.col-lineage { width: 26%; }
  .token-table td {
    padding: 11px 14px;
    border-bottom: 1px solid var(--border);
    vertical-align: middle;
  }
  .token-table tbody tr:last-child td { border-bottom: none; }
  .token-row {
    cursor: pointer;
    transition: background 100ms ease;
  }
  .token-row:hover { background: var(--bg-hover); }
  .token-row.selected { background: var(--accent-soft); }

  .cell-token-name {
    font-family: var(--mono);
    font-size: 12.5px;
    font-weight: 600;
    color: var(--fg);
  }
  .cell-token-var {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--muted);
    margin-top: 2px;
  }
  .cell-desc {
    font-size: 12px;
    color: var(--muted);
    margin-top: 3px;
    max-width: 340px;
  }
  .cell-val {
    font-family: var(--mono);
    font-size: 12px;
    color: var(--fg-secondary);
    word-break: break-word;
  }
  .alias-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-family: var(--mono);
    font-size: 11px;
    color: var(--fg-secondary);
    background: var(--bg-muted);
    border: 1px solid var(--border);
    padding: 2px 7px;
    border-radius: 5px;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Micro Visual Previews */
  .preview-cell { width: 84px; }
  .mini-swatch {
    width: 36px;
    height: 24px;
    border-radius: 6px;
    border: 1px solid var(--border-strong);
    position: relative;
    overflow: hidden;
    background-image:
      linear-gradient(45deg, var(--checker-a) 25%, transparent 25%),
      linear-gradient(-45deg, var(--checker-a) 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, var(--checker-a) 75%),
      linear-gradient(-45deg, transparent 75%, var(--checker-a) 75%);
    background-size: 8px 8px;
    background-position: 0 0, 0 4px, 4px -4px, -4px 0;
    background-color: var(--checker-b);
  }
  .mini-swatch > span { position: absolute; inset: 0; display: block; }
  .dim-ruler {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .dim-bar {
    height: 8px;
    border-radius: 3px;
    background: var(--accent);
    min-width: 2px;
    opacity: 0.85;
  }
  .dim-bar-lg { height: 14px; border-radius: 4px; opacity: 1; }
  /* 0: an empty tick rather than a bar. */
  .dim-bar.is-zero {
    width: 0;
    min-width: 0;
    height: 12px;
    border-radius: 0;
    background: none;
    border-left: 1.5px dashed var(--subtle);
    opacity: 1;
  }
  .dim-bar-lg.is-zero { height: 18px; }
  /* Negative: hatched instead of solid. */
  .dim-bar.is-negative {
    background: repeating-linear-gradient(
      135deg,
      var(--accent) 0 2px,
      transparent 2px 4px
    );
    outline: 1px solid var(--accent);
    outline-offset: -1px;
  }
  /* Longer than the preview: the bar fades out and is followed by a "+" marker. */
  .dim-bar.is-capped {
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
    -webkit-mask-image: linear-gradient(90deg, #000 62%, transparent);
    mask-image: linear-gradient(90deg, #000 62%, transparent);
  }
  .dim-over {
    font-family: var(--mono);
    font-size: 11px;
    font-weight: 700;
    line-height: 1;
    color: var(--accent-fg);
  }
  .dim-ruler .dim-over { margin-left: -3px; }
  .typo-row {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .typo-size {
    font-family: var(--mono);
    font-size: 10px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .ls-specimen {
    display: inline-block;
    max-width: 72px;
    padding: 3px 7px;
    border-radius: 6px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    color: var(--fg);
    font-size: 13px;
    font-weight: 500;
    line-height: 18px;
    white-space: nowrap;
    overflow: hidden;
  }
  .fs-sample {
    color: var(--fg);
    font-weight: 500;
    line-height: 1.1;
  }
  .ls-sample {
    color: var(--fg);
    font-size: 20px;
    font-weight: 500;
    line-height: 1.3;
    white-space: nowrap;
    max-width: 100%;
    overflow: hidden;
  }
  .ls-sample.ls-ref { color: var(--subtle); }
  /* Stroke width: a line of the token's thickness. */
  .bw-preview {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    width: 52px;
    min-height: 22px;
  }
  .bw-preview > span:first-child {
    display: block;
    flex: 1;
    background: var(--fg);
    border-radius: 0.5px;
  }
  .bw-preview.is-zero > span:first-child {
    height: 0;
    background: none;
    border-top: 1px dashed var(--subtle);
  }
  .bw-preview-lg { width: 200px; min-height: 48px; }
  /* Breakpoint: share of a 1920px viewport. */
  .bp-preview {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    width: 60px;
  }
  .bp-track {
    position: relative;
    flex: 1;
    height: 12px;
    border-radius: 3px;
    border: 1px solid var(--border-strong);
    background: var(--bg-subtle);
    overflow: hidden;
  }
  .bp-track > span {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    background: var(--accent);
    opacity: 0.85;
  }
  .bp-preview-lg {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 4px;
    width: 100%;
  }
  .bp-preview-lg .bp-track { flex: none; height: 18px; }
  .bp-ticks,
  .dur-scale-ticks {
    display: flex;
    justify-content: space-between;
    font-family: var(--mono);
    font-size: 10px;
    color: var(--muted);
  }
  /* Blur: a crisp striped backdrop with a pane frosted by the token's blur radius. */
  .blur-stage {
    --stripe: 4px;
    --dot: 12px;
    position: relative;
    width: 52px;
    height: 30px;
    border-radius: 7px;
    border: 1px solid var(--border);
    overflow: hidden;
    isolation: isolate;
    background: repeating-linear-gradient(
      135deg,
      var(--accent) 0 var(--stripe),
      var(--bg-elevated) var(--stripe) calc(var(--stripe) * 2)
    );
  }
  .blur-stage::before {
    content: "";
    position: absolute;
    left: calc(42% - var(--dot) / 2);
    top: calc(50% - var(--dot) / 2);
    width: var(--dot);
    height: var(--dot);
    border-radius: 50%;
    background: var(--fg);
  }
  .blur-pane {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    width: 58%;
    border-left: 1px solid var(--border-strong);
    background: color-mix(in srgb, var(--bg-elevated) 14%, transparent);
    -webkit-backdrop-filter: blur(var(--blur, 0px));
    backdrop-filter: blur(var(--blur, 0px));
  }
  .blur-stage-lg {
    --stripe: 14px;
    --dot: 40px;
    width: 100%;
    height: 120px;
    border: 0;
    border-radius: 0;
  }
  .preview-caption {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    padding: 10px 14px;
    border-top: 1px solid var(--border);
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--muted);
    word-break: break-word;
  }
  /* Radius: a box using the real border-radius; oversized values collapse to a pill. */
  .radius-preview {
    box-sizing: border-box;
    width: 44px;
    height: 28px;
    border: 1.5px solid var(--accent);
    background: color-mix(in srgb, var(--accent) 16%, transparent);
  }
  .radius-preview-lg {
    width: 160px;
    height: 96px;
    border-width: 2px;
  }
  .shadow-stage {
    width: 52px;
    height: 30px;
    border-radius: 7px;
    background: var(--sample-light);
    border: 1px solid var(--border);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
  }
  .shadow-preview {
    width: 34px;
    height: 18px;
    border-radius: 4px;
    background: var(--sample-light-card);
    border: 1px solid rgba(15, 23, 42, 0.06);
  }
  /* Inspector: the same shadow on a light and on a dark surface. */
  .shadow-surfaces {
    display: grid;
    grid-template-columns: 1fr 1fr;
  }
  .shadow-surface {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 14px;
    padding: 26px 12px 10px;
    overflow: hidden;
    font-family: var(--mono);
    font-size: 10.5px;
  }
  .shadow-surface-light { background: var(--sample-light); color: #52525b; }
  .shadow-surface-dark { background: var(--sample-dark); color: #a1a1aa; }
  .shadow-card {
    width: 84px;
    height: 48px;
    border-radius: 10px;
  }
  .shadow-surface-light .shadow-card { background: var(--sample-light-card); }
  .shadow-surface-dark .shadow-card { background: var(--sample-dark-card); }
  /* Border: an unfilled box across a light and a dark half, so light, dark and
     translucent borders are all visible in either UI theme. */
  .border-stage {
    width: 52px;
    height: 30px;
    border-radius: 7px;
    border: 1px solid var(--border);
    background: linear-gradient(90deg, var(--sample-light) 50%, var(--sample-dark) 50%);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
  }
  .border-preview {
    box-sizing: border-box;
    width: 36px;
    height: 20px;
    border-radius: 3px;
  }
  .border-stage-lg {
    display: flex;
    width: 100%;
    height: 132px;
    border: 0;
    border-radius: 0;
  }
  .border-preview-lg {
    width: 168px;
    height: 88px;
    border-radius: 6px;
  }
  .stroke-preview {
    display: inline-flex;
    align-items: center;
    width: 52px;
    height: 22px;
  }
  .stroke-preview > span {
    display: block;
    flex: 1;
    border-top: 4px solid var(--fg-secondary);
  }
  .stroke-preview-lg { width: 200px; height: 36px; }
  .stroke-preview-lg > span { border-top-width: 8px; }
  .typo-specimen {
    display: inline-flex;
    align-items: baseline;
    justify-content: center;
    min-width: 36px;
    height: 26px;
    padding: 0 7px;
    border-radius: 6px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    color: var(--fg);
    line-height: 24px;
  }
  .curve-svg {
    display: block;
    width: 52px;
    height: 26px;
    border-radius: 6px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
  }
  .bezier-inline {
    display: inline-flex;
    flex-direction: column;
    gap: 5px;
    width: 52px;
  }
  .motion-inline {
    display: inline-flex;
    align-items: center;
    width: 56px;
  }
  .motion-rail {
    position: relative;
    width: 56px;
    height: 12px;
    border-radius: 999px;
    background: var(--bg-muted);
    border: 1px solid var(--border);
    display: flex;
    align-items: center;
  }
  .motion-rail-sm {
    width: 52px;
    height: 8px;
  }
  .motion-fill {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    border-radius: 999px;
    background: color-mix(in srgb, #f59e0b 32%, transparent);
    pointer-events: none;
  }
  .motion-dot {
    position: relative;
    z-index: 1;
    width: 10px;
    height: 10px;
    margin-left: 1px;
    border-radius: 999px;
    background: #f59e0b;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.2);
    transform: translateX(0);
    transition: transform var(--motion-dur, 250ms) var(--motion-ease, linear) var(--motion-delay, 0ms);
  }
  .bezier-inline .motion-dot {
    width: 8px;
    height: 8px;
    background: var(--accent);
  }
  .token-row:hover .motion-inline .motion-dot {
    transform: translateX(42px);
  }
  .token-row:hover .bezier-inline .motion-dot {
    transform: translateX(40px);
  }
  .lh-preview {
    width: 44px;
    min-height: 28px;
    padding: 5px 6px;
    border-radius: 6px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    display: inline-flex;
    flex-direction: column;
    justify-content: center;
  }
  .lh-preview > span {
    display: block;
    height: 2.5px;
    border-radius: 999px;
    background: var(--fg-secondary);
    opacity: 0.65;
  }
  .z-preview {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 3px 6px;
    border-radius: 6px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    font-family: var(--mono);
    font-size: 10.5px;
    font-weight: 600;
    color: var(--fg-secondary);
    font-variant-numeric: tabular-nums;
  }
  .num-pill {
    /* A block box, so long values are cut with an ellipsis at the end instead of
       being clipped at both ends. */
    display: inline-block;
    vertical-align: middle;
    text-align: center;
    white-space: nowrap;
    min-width: 34px;
    max-width: 62px;
    padding: 3px 7px;
    border-radius: 6px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    font-family: var(--mono);
    font-size: 11px;
    font-weight: 600;
    color: var(--fg-secondary);
    font-variant-numeric: tabular-nums;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .badge {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-family: var(--mono);
    font-size: 10.5px;
    font-weight: 600;
    line-height: 1;
    white-space: nowrap;
    padding: 3px 7px;
    border-radius: 999px;
    background: var(--bg-muted);
    color: var(--muted);
    border: 1px solid var(--border);
  }
  .badge-dep {
    color: var(--warn);
    background: var(--warn-soft);
    border-color: color-mix(in srgb, var(--warn) 35%, transparent);
  }
  .badge-pass { color: var(--ok); background: var(--ok-soft); border-color: transparent; }
  .badge-fail { color: var(--err); background: var(--err-soft); border-color: transparent; }

  /* View Mode Toggle Rules */
  body[data-view="table"] .color-grid { display: none; }
  body[data-view="visual"] .color-table-wrap { display: none; }

  /* ── Right Sticky Token Inspector (Scalar / Fern Signature Panel) ── */
  .inspector {
    border-left: 1px solid var(--border);
    background: var(--bg-subtle);
  }
  .inspector-inner {
    position: sticky;
    top: var(--header-h);
    padding: 20px 18px 32px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .inspector-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
  }
  .inspector-kicker {
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--muted);
    margin-bottom: 4px;
  }
  .inspector-title {
    font-family: var(--mono);
    font-size: 13.5px;
    font-weight: 650;
    color: var(--fg);
    word-break: break-word;
    margin: 0;
  }
  .inspector-close {
    display: none;
    border: 1px solid var(--border);
    background: var(--bg-elevated);
    color: var(--muted);
    width: 28px;
    height: 28px;
    border-radius: 6px;
    cursor: pointer;
    flex-shrink: 0;
  }

  .inspector-preview-card {
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--bg-elevated);
    overflow: hidden;
  }
  .inspector-swatch {
    height: 108px;
    position: relative;
    background-image:
      linear-gradient(45deg, var(--checker-a) 25%, transparent 25%),
      linear-gradient(-45deg, var(--checker-a) 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, var(--checker-a) 75%),
      linear-gradient(-45deg, transparent 75%, var(--checker-a) 75%);
    background-size: 14px 14px;
    background-position: 0 0, 0 7px, 7px -7px, -7px 0;
    background-color: var(--checker-b);
  }
  .inspector-swatch > div { position: absolute; inset: 0; }
  .inspector-preview-stage {
    padding: 22px 18px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    min-height: 100px;
  }
  .motion-stage {
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .inspector-curve-wrap {
    display: flex;
    justify-content: center;
  }
  .inspector-curve-wrap .curve-svg {
    width: 116px;
    height: 58px;
    border-radius: 8px;
  }
  .motion-lanes {
    display: flex;
    flex-direction: column;
    gap: 8px;
    cursor: pointer;
  }
  .motion-lane {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .motion-lane-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-family: var(--mono);
    font-size: 10.5px;
    color: var(--muted);
  }
  .motion-stage-track {
    position: relative;
    height: 22px;
    border-radius: 999px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    overflow: hidden;
    display: flex;
    align-items: center;
    padding: 0 4px;
  }
  .motion-live-fill {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 0;
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    pointer-events: none;
  }
  .motion-live-dot,
  .motion-ghost-dot {
    position: relative;
    z-index: 1;
    width: 14px;
    height: 14px;
    border-radius: 999px;
    transform: translateX(0);
    will-change: transform;
  }
  .motion-live-dot {
    background: var(--accent);
    box-shadow: 0 1px 4px color-mix(in srgb, var(--accent) 45%, transparent);
  }
  .motion-stage[data-motion-kind="duration"] .motion-live-dot {
    background: #f59e0b;
    box-shadow: 0 1px 4px rgba(245, 158, 11, 0.45);
  }
  .motion-stage[data-motion-kind="duration"] .motion-live-fill {
    background: rgba(245, 158, 11, 0.16);
  }
  .motion-ghost-dot {
    width: 10px;
    height: 10px;
    background: var(--subtle);
    opacity: 0.7;
  }
  .motion-stage-track-ghost {
    height: 16px;
    background: transparent;
    border-style: dashed;
  }
  .motion-controls {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding-top: 2px;
  }
  .motion-spec {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--muted);
    overflow-wrap: anywhere;
  }
  .motion-meta {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font-family: var(--mono);
    font-size: 11px;
    color: var(--muted);
  }
  .motion-meta b,
  .preview-parts b { color: var(--fg); font-weight: 600; }
  .motion-timeline {
    display: flex;
    height: 8px;
    border-radius: 999px;
    overflow: hidden;
    border: 1px solid var(--border);
  }
  .motion-timeline-delay {
    flex-basis: 0;
    background: repeating-linear-gradient(
      135deg,
      var(--subtle) 0 2px,
      transparent 2px 5px
    );
  }
  .motion-timeline-run { flex-basis: 0; background: var(--accent); }
  .dur-scale { display: flex; flex-direction: column; gap: 4px; }
  .dur-scale-track {
    position: relative;
    height: 8px;
    border-radius: 999px;
    background: var(--bg-muted);
    border: 1px solid var(--border);
    overflow: hidden;
  }
  .dur-scale-track > span {
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    background: #f59e0b;
  }
  .preview-note {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--muted);
    text-align: center;
    overflow-wrap: anywhere;
  }
  .preview-note-pad {
    padding: 10px 14px;
    border-top: 1px solid var(--border);
  }
  .preview-code {
    font-family: var(--mono);
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .preview-parts {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
    padding: 10px 14px;
    border-top: 1px solid var(--border);
    font-family: var(--mono);
    font-size: 11px;
    color: var(--muted);
  }
  .typo-sample {
    color: var(--fg);
    max-height: 240px;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .badge-wrap {
    white-space: normal;
    line-height: 1.35;
    max-width: 100%;
    overflow-wrap: anywhere;
    border-radius: 8px;
  }
  .replay-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 26px;
    padding: 0 10px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    color: var(--fg);
    font-family: inherit;
    font-size: 11.5px;
    font-weight: 550;
    cursor: pointer;
    flex-shrink: 0;
    transition: border-color 120ms ease, background 120ms ease;
  }
  .replay-btn:hover {
    border-color: var(--border-strong);
    background: var(--bg-hover);
  }
  .lh-specimen-box {
    width: 100%;
    padding: 12px 14px;
    border-radius: 8px;
    background: var(--bg-subtle);
    border: 1px solid var(--border);
    font-size: 14px;
    color: var(--fg);
  }
  .lh-specimen-box p {
    margin: 0;
    background-image: repeating-linear-gradient(
      to bottom,
      color-mix(in srgb, var(--accent) 10%, transparent) 0,
      color-mix(in srgb, var(--accent) 10%, transparent) 1em,
      transparent 1em,
      transparent 1lh
    );
  }
  .z-list {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .z-item {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    padding: 4px 9px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg-subtle);
    font-family: var(--mono);
    font-size: 11px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .z-item-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .z-item.below { border-style: dashed; }
  .z-item.current {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--fg);
    font-weight: 600;
  }
  .z-more {
    font-family: var(--mono);
    font-size: 10.5px;
    color: var(--subtle);
    text-align: center;
  }
  .num-hero {
    font-family: var(--mono);
    font-size: 26px;
    font-weight: 650;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
    color: var(--fg);
  }
  @media (prefers-reduced-motion: reduce) {
    .motion-dot,
    .motion-live-dot,
    .motion-ghost-dot,
    .motion-live-fill {
      transition: none !important;
    }
  }

  .contrast-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    border-top: 1px solid var(--border);
  }
  .contrast-cell {
    padding: 10px 11px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .contrast-cell:first-child { border-right: 1px solid var(--border); }
  .contrast-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    font-size: 11.5px;
    font-weight: 500;
    color: var(--fg-secondary);
    white-space: nowrap;
  }
  .contrast-surf {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .surf-dot {
    width: 10px;
    height: 10px;
    border-radius: 999px;
    border: 1px solid var(--border-strong);
    box-shadow: inset 0 0 0 1px rgba(128, 128, 128, 0.25);
    flex-shrink: 0;
  }
  .contrast-ratio {
    font-family: var(--mono);
    font-size: 15px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    color: var(--fg);
  }

  .insp-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .insp-label {
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--muted);
  }
  .insp-desc {
    margin: 0;
    font-size: 13px;
    color: var(--fg-secondary);
    line-height: 1.5;
  }

  /* Multi-platform code tabs inside Inspector (Scalar / Fern style) */
  .code-panel {
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    overflow: hidden;
  }
  .code-tabs {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 3px;
    padding: 5px;
    background: var(--bg-muted);
    border-bottom: 1px solid var(--border);
  }
  .code-tab {
    border: none;
    background: transparent;
    color: var(--muted);
    font-family: var(--mono);
    font-size: 11px;
    font-weight: 500;
    padding: 4px 4px;
    border-radius: 5px;
    cursor: pointer;
    white-space: nowrap;
    text-align: center;
  }
  .ctx-compare-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .ctx-compare-btn {
    width: 100%;
    border: 1px solid var(--border);
    background: var(--bg-elevated);
    border-radius: var(--radius-sm);
    padding: 7px 10px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    cursor: pointer;
    font-family: inherit;
    color: var(--fg);
    transition: border-color 100ms ease, background 100ms ease;
  }
  .ctx-compare-btn:hover { border-color: var(--border-strong); background: var(--bg-hover); }
  .ctx-compare-btn.active { border-color: var(--accent); background: var(--accent-soft); }
  .ctx-compare-left {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-family: var(--mono);
    font-size: 11.5px;
    font-weight: 600;
  }
  .ctx-compare-val {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 150px;
  }
  .code-tab:hover { color: var(--fg); }
  .code-tab.active {
    background: var(--bg-elevated);
    color: var(--fg);
    box-shadow: var(--shadow-sm);
  }
  .code-body {
    padding: 10px 12px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    background: var(--code-bg);
  }
  .code-body code {
    font-family: var(--mono);
    font-size: 12px;
    color: var(--code-fg);
    word-break: break-all;
    line-height: 1.45;
  }
  .copy-btn {
    border: 1px solid var(--border);
    background: var(--bg-elevated);
    color: var(--fg-secondary);
    font-family: inherit;
    font-size: 11px;
    font-weight: 500;
    padding: 4px 8px;
    border-radius: 5px;
    cursor: pointer;
    flex-shrink: 0;
  }
  .copy-btn:hover { border-color: var(--border-strong); color: var(--fg); }

  .kv-list {
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--bg-elevated);
    overflow: hidden;
  }
  .kv-row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 11px;
    font-size: 12px;
    border-bottom: 1px solid var(--border);
  }
  .kv-row:last-child { border-bottom: none; }
  .kv-k { color: var(--muted); flex-shrink: 0; }
  .kv-v {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--fg);
    text-align: right;
    word-break: break-word;
  }

  .lineage-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .lineage-chip {
    border: 1px solid var(--border);
    background: var(--bg-elevated);
    color: var(--fg-secondary);
    font-family: var(--mono);
    font-size: 11.5px;
    padding: 4px 8px;
    border-radius: 6px;
    cursor: pointer;
    transition: border-color 100ms ease, color 100ms ease;
  }
  .lineage-chip:hover {
    border-color: var(--accent);
    color: var(--fg);
  }

  /* ── ⌘K Command Palette Modal (Fumadocs / Mintlify / Scalar) ── */
  .cmd-backdrop {
    position: fixed;
    inset: 0;
    z-index: 80;
    background: rgba(9, 9, 11, 0.52);
    backdrop-filter: blur(4px);
    display: none;
    align-items: flex-start;
    justify-content: center;
    padding: 72px 16px 16px;
  }
  .cmd-backdrop.open { display: flex; }
  .cmd-dialog {
    width: 100%;
    max-width: 560px;
    border-radius: var(--radius-lg);
    border: 1px solid var(--border-strong);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-lg);
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }
  .cmd-input-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 14px;
    border-bottom: 1px solid var(--border);
  }
  .cmd-input-row input {
    flex: 1;
    border: none;
    background: transparent;
    color: var(--fg);
    font-family: inherit;
    font-size: 14px;
    outline: none;
  }
  .cmd-results {
    max-height: 360px;
    overflow-y: auto;
    padding: 6px;
  }
  .cmd-item {
    width: 100%;
    border: none;
    background: transparent;
    color: var(--fg);
    padding: 9px 10px;
    border-radius: var(--radius-sm);
    cursor: pointer;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    text-align: left;
    font-family: inherit;
  }
  .cmd-item:hover, .cmd-item.active { background: var(--bg-hover); }
  .cmd-item-left {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .cmd-item-path {
    font-family: var(--mono);
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cmd-item-val {
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--muted);
    white-space: nowrap;
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cmd-empty {
    padding: 28px 16px;
    text-align: center;
    color: var(--muted);
    font-size: 13px;
  }
  .cmd-foot {
    padding: 8px 14px;
    border-top: 1px solid var(--border);
    background: var(--bg-subtle);
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    color: var(--muted);
  }

  /* Toast */
  .toast {
    position: fixed;
    right: 20px;
    bottom: 20px;
    z-index: 90;
    padding: 8px 13px;
    border-radius: var(--radius-md);
    background: var(--fg);
    color: var(--bg);
    font-family: var(--mono);
    font-size: 12px;
    font-weight: 500;
    box-shadow: var(--shadow-md);
    opacity: 0;
    transform: translateY(8px);
    pointer-events: none;
    transition: opacity 150ms ease, transform 150ms ease;
  }
  .toast.show { opacity: 1; transform: translateY(0); }

  .empty-state {
    border: 1px dashed var(--border-strong);
    border-radius: var(--radius-lg);
    padding: 40px 24px;
    text-align: center;
    color: var(--muted);
    display: none;
  }

  /* ── Responsive Breakpoints (Works in Full Desktop, Tablet, Playground Iframe & Mobile) ── */
  @media (max-width: 1180px) {
    .shell { grid-template-columns: var(--sidebar-w) minmax(0, 1fr); }
    .inspector {
      position: fixed;
      top: var(--header-h);
      bottom: 0;
      right: 0;
      overflow-y: auto;
      width: min(360px, 92vw);
      z-index: 55;
      box-shadow: var(--shadow-lg);
      transform: translateX(100%);
      transition: transform 180ms ease;
    }
    .inspector-inner { position: static; }
    .inspector.open { transform: translateX(0); }
    .inspector-close { display: inline-flex; align-items: center; justify-content: center; }
  }

  @media (max-width: 820px) {
    .shell { grid-template-columns: minmax(0, 1fr); }
    .sidebar {
      position: fixed;
      top: var(--header-h);
      bottom: 0;
      left: 0;
      overflow-y: auto;
      width: min(270px, 84vw);
      z-index: 55;
      box-shadow: var(--shadow-lg);
      transform: translateX(-100%);
      transition: transform 180ms ease;
    }
    .sidebar-inner { position: static; }
    .sidebar.open { transform: translateX(0); }
    .mobile-menu-btn { display: inline-flex; }
    .topbar-center { display: none; }
    .main { padding: 20px 16px 56px; }
    .stats-row { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .brand-sub, .brand-sep { display: none; }
  }

  @media (max-width: 640px) {
    .topbar { padding: 0 12px; gap: 8px; }
    .segmented { display: none; }
    .brand-title { font-size: 13.5px; }
    .icon-btn span#toggle-label { display: none; }
    .token-table thead { display: none; }
    .token-table, .token-table tbody, .token-table tr, .token-table td { display: block; width: 100%; }
    .token-table tr {
      padding: 12px 14px;
      border-bottom: 1px solid var(--border);
      display: grid;
      grid-template-columns: auto minmax(0, 1fr);
      gap: 4px 12px;
      align-items: center;
    }
    .token-table tr:last-child { border-bottom: none; }
    .token-table td { padding: 0; border-bottom: none; }
    .token-table td.preview-cell { width: auto; grid-row: 1 / span 3; align-self: start; padding-top: 2px; }
    .token-table td.col-lineage-cell { margin-top: 4px; display: flex; flex-wrap: wrap; align-items: center; gap: 6px 8px; }
    .token-table td.col-lineage-cell .cell-token-var { margin-top: 0; }
    .color-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 10px; }
  }
"#;
