//! Built-in static HTML design token catalog generator (`plugin = "docs"` / `kento docs`).
//!
//! Renders a zero-dependency, self-contained 3-column interactive documentation portal
//! combining left group/type navigation, visual color & motion previews, `⌘K` command
//! search, multi-context switching, alpha-composited WCAG 2.1 contrast badges, and a
//! sticky Token Inspector with multi-platform copyable code snippets and clickable lineage.

mod script;
mod styles;

use crate::react_native::to_style_key;
use crate::tailwind::to_tailwind_var;
use crate::{format_css_value, to_css_var};
use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_core::{FontFamilyValue, TokenDeprecation, TokenGraph, TokenPath, TokenType, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::ResolvedToken;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Built-in static HTML documentation catalog generator (`plugin = "docs"`).
pub struct DocsGenerator;

impl Generator for DocsGenerator {
    fn name(&self) -> &'static str {
        "docs"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let html = render_html_catalog("Design Tokens", ctx.graph, ctx.resolved, &BTreeMap::new());
        let mut out_path = ctx.target.output.clone();
        if out_path.extension().is_none() {
            out_path.push("index.html");
        }
        Ok(vec![GeneratedFile {
            path: out_path,
            contents: html,
        }])
    }
}

/// Escapes special HTML characters (`&`, `<`, `>`, `"`, `'`) to prevent markup injection.
#[must_use]
pub fn html_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Renders a self-contained static HTML token catalog for a resolved Kento token graph.
#[must_use]
pub fn render_html_catalog(
    project_name: &str,
    graph: &TokenGraph,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    active_contexts: &BTreeMap<String, String>,
) -> String {
    let ctx_label = if active_contexts.is_empty() {
        "default".to_owned()
    } else {
        active_contexts
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut snapshots = BTreeMap::new();
    snapshots.insert(ctx_label.clone(), (graph.clone(), resolved.clone()));
    render_catalog_document(project_name, &ctx_label, &snapshots, false)
}

/// Renders a multi-context static HTML token catalog where users can switch live between
/// resolved modifier contexts (e.g. `light` vs `dark`) inside a single self-contained file.
#[must_use]
pub fn render_multi_context_html_catalog(
    project_name: &str,
    default_context: &str,
    snapshots: &BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)>,
) -> String {
    render_catalog_document(project_name, default_context, snapshots, true)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogPayload {
    default_context: String,
    contexts: BTreeMap<String, BTreeMap<String, InspectorToken>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InspectorToken {
    path: String,
    group: String,
    #[serde(rename = "type")]
    token_type: String,
    css_var: String,
    css_value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deprecated: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hex: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color_space: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    contrast_white: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    contrast_black: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dimension_px: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    specimen_style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bezier_svg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    delay_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timing_function: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    number_value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    number_kind: Option<String>,
    alias_chain: Vec<String>,
    dependents: Vec<String>,
    snippets: BTreeMap<String, String>,
}

struct CatalogMetrics {
    tokens: usize,
    groups: usize,
    aliases: usize,
    contexts: usize,
}

#[allow(clippy::too_many_lines)]
fn render_catalog_document(
    project_name: &str,
    default_context: &str,
    snapshots: &BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)>,
    multi_context: bool,
) -> String {
    let title = html_escape(project_name);

    let mut payload_contexts: BTreeMap<String, BTreeMap<String, InspectorToken>> = BTreeMap::new();
    let mut all_groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut all_types: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for (ctx_name, (graph, resolved)) in snapshots {
        let mut ctx_map = BTreeMap::new();
        for (path, tok) in resolved {
            let info = build_inspector_token(graph, path, tok);
            all_groups
                .entry(info.group.clone())
                .or_default()
                .insert(info.path.clone());
            all_types
                .entry(info.token_type.clone())
                .or_default()
                .insert(info.path.clone());
            ctx_map.insert(info.path.clone(), info);
        }
        payload_contexts.insert(ctx_name.clone(), ctx_map);
    }

    let baseline_map = payload_contexts
        .get(default_context)
        .or_else(|| payload_contexts.values().next());
    let total_tokens = baseline_map.map_or(0, BTreeMap::len);
    let total_aliases = baseline_map.map_or(0, |m| {
        m.values().filter(|t| !t.alias_chain.is_empty()).count()
    });
    let metrics = CatalogMetrics {
        tokens: total_tokens,
        groups: all_groups.len(),
        aliases: total_aliases,
        contexts: snapshots.len().max(1),
    };

    let group_nav_html = render_group_nav(&all_groups, total_tokens);
    let type_nav_html = render_type_nav(&all_types, total_tokens);
    let sections_html = render_grouped_sections(&all_groups, &payload_contexts, multi_context);

    let ctx_selector = if multi_context && snapshots.len() > 1 {
        let mut sel = String::from(
            "<div class=\"ctx-select-wrap\"><select id=\"ctx\" aria-label=\"Token context\">",
        );
        for ctx_name in snapshots.keys() {
            let esc = html_escape(ctx_name);
            let selected = if ctx_name == default_context {
                " selected"
            } else {
                ""
            };
            let _ = write!(sel, "<option value=\"{esc}\"{selected}>{esc}</option>");
        }
        sel.push_str("</select></div>");
        sel
    } else {
        String::new()
    };

    let payload = CatalogPayload {
        default_context: default_context.to_owned(),
        contexts: payload_contexts,
    };
    let json_data = serde_json::to_string(&payload)
        .unwrap_or_else(|_| "{}".to_owned())
        .replace("</", "<\\/");

    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{title} — Kento Token Catalog</title>
<style>{css}</style>
</head>
<body data-view="visual">
<header class="topbar">
  <div class="brand">
    <button type="button" class="icon-btn mobile-menu-btn" id="mobile-menu" aria-label="Toggle navigation">☰</button>
    <span class="brand-mark" aria-hidden="true">
      <svg width="14" height="14" viewBox="0 0 64 64" fill="none">
        <rect x="11" y="10" width="10" height="15" rx="1.5" fill="#F8FAFC"/>
        <rect x="11" y="28" width="10" height="8" rx="1.5" fill="#F05249"/>
        <rect x="11" y="39" width="10" height="15" rx="1.5" fill="#F8FAFC"/>
        <path d="M25 30L42 10H53L36 30H25Z" fill="#F8FAFC"/>
        <path d="M25 34H36L53 54H42L25 34Z" fill="#F8FAFC"/>
      </svg>
    </span>
    <span class="brand-title">{title}</span>
    <span class="brand-sep">/</span>
    <span class="brand-sub">DTCG 2025.10</span>
  </div>

  <div class="topbar-center">
    <button type="button" class="search-trigger" id="cmd-trigger">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>
      <span class="placeholder">Search tokens…</span>
      <span class="kbd">⌘K</span>
    </button>
  </div>

  <div class="topbar-actions">
    {ctx_selector}
    <div class="segmented" role="group" aria-label="Display mode">
      <button type="button" class="active" data-set-view="visual">Visual</button>
      <button type="button" data-set-view="table">Table</button>
    </div>
    <button id="toggle" class="icon-btn" type="button" aria-label="Toggle Dark UI" title="Toggle Dark UI">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>
      <span id="toggle-label">Dark</span>
    </button>
  </div>
</header>

<div class="shell">
  <aside class="sidebar" id="sidebar" aria-label="Token navigation">
    <div class="sidebar-inner">
      <div>
        <div class="nav-section-title">Groups</div>
        <ul class="nav-list">{group_nav_html}</ul>
      </div>
      <div>
        <div class="nav-section-title">Token Types</div>
        <ul class="nav-list">{type_nav_html}</ul>
      </div>
      <div class="sidebar-footer">
        <div><strong>Kento</strong> Token Catalog</div>
        <div>Press <span class="kbd">⌘K</span> or <span class="kbd">/</span> to search</div>
      </div>
    </div>
  </aside>

  <main class="main">
    <div class="hero-head">
      <h1>{title}</h1>
      <p class="hero-sub">
        Specification-first DTCG 2025.10 reference · active context <code id="ctx-label">{ctx_esc}</code> · click any token to inspect platform code &amp; lineage.
      </p>
      <div class="stats-row">
        <div class="stat-card"><div class="stat-val">{total_tokens}</div><div class="stat-lbl">Resolved tokens</div></div>
        <div class="stat-card"><div class="stat-val">{total_groups}</div><div class="stat-lbl">Token groups</div></div>
        <div class="stat-card"><div class="stat-val">{total_aliases}</div><div class="stat-lbl">Semantic aliases</div></div>
        <div class="stat-card"><div class="stat-val">{total_contexts}</div><div class="stat-lbl">Context{ctx_plural}</div></div>
      </div>
    </div>

    <div class="filter-bar">
      <div class="filter-input-wrap">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>
        <input id="q" type="search" placeholder="Filter by token path, CSS var, value…" aria-label="Filter tokens" />
      </div>
      <div class="result-meta" id="result-meta">{total_tokens} tokens</div>
    </div>

    {sections_html}

    <div class="empty-state" id="empty-state">
      No tokens match the current filter. Press <strong>Esc</strong> or clear your search query.
    </div>
  </main>

  <aside class="inspector" id="inspector" aria-label="Token inspector"><div class="inspector-inner" id="inspector-inner"></div></aside>
</div>

<div class="cmd-backdrop" id="cmd-backdrop" role="dialog" aria-modal="true" aria-label="Search tokens">
  <div class="cmd-dialog">
    <div class="cmd-input-row">
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg>
      <input id="cmd-input" type="text" placeholder="Jump to any token by path, value, or type…" autocomplete="off" />
      <span class="kbd">ESC</span>
    </div>
    <div class="cmd-results" id="cmd-results"></div>
    <div class="cmd-foot">
      <span><span class="kbd">↑</span> <span class="kbd">↓</span> navigate · <span class="kbd">↵</span> inspect</span>
      <span>Kento DTCG 2025.10</span>
    </div>
  </div>
</div>

<div class="toast" id="toast" role="status" aria-live="polite"></div>

<script id="kento-catalog-data" type="application/json">{json_data}</script>
<script>{js}</script>
</body>
</html>
"##,
        css = styles::CATALOG_CSS,
        js = script::CATALOG_JS,
        ctx_esc = html_escape(default_context),
        total_tokens = metrics.tokens,
        total_groups = metrics.groups,
        total_aliases = metrics.aliases,
        total_contexts = metrics.contexts,
        ctx_plural = if metrics.contexts == 1 { "" } else { "s" },
    )
}

fn render_group_nav(groups: &BTreeMap<String, BTreeSet<String>>, total: usize) -> String {
    let mut html = format!(
        "<li><button type=\"button\" class=\"nav-item active\" data-nav-group=\"all\"><span class=\"nav-item-label\">All groups</span><span class=\"nav-count\">{total}</span></button></li>"
    );
    for (group, paths) in groups {
        let esc = html_escape(group);
        let _ = write!(
            html,
            "<li><button type=\"button\" class=\"nav-item\" data-nav-group=\"{esc}\"><span class=\"nav-item-label\">{esc}</span><span class=\"nav-count\">{}</span></button></li>",
            paths.len()
        );
    }
    html
}

fn render_type_nav(types: &BTreeMap<String, BTreeSet<String>>, total: usize) -> String {
    let mut html = format!(
        "<li><button type=\"button\" class=\"nav-item active\" data-filter-type=\"all\"><span class=\"nav-item-label\"><span class=\"type-dot dot-all\"></span>All types</span><span class=\"nav-count\">{total}</span></button></li>"
    );
    for (ty, paths) in types {
        let esc = html_escape(ty);
        let _ = write!(
            html,
            "<li><button type=\"button\" class=\"nav-item\" data-filter-type=\"{esc}\"><span class=\"nav-item-label\"><span class=\"type-dot dot-{esc}\"></span>{esc}</span><span class=\"nav-count\">{}</span></button></li>",
            paths.len()
        );
    }
    html
}

fn render_grouped_sections(
    groups: &BTreeMap<String, BTreeSet<String>>,
    contexts: &BTreeMap<String, BTreeMap<String, InspectorToken>>,
    multi_context: bool,
) -> String {
    let mut html = String::new();

    for (group, paths) in groups {
        let safe_group = html_escape(group);
        let mut color_cards = String::new();
        let mut color_rows = String::new();
        let mut other_rows = String::new();

        for (ctx_name, map) in contexts {
            let ctx_attr = if multi_context {
                format!(" data-ctx=\"{}\"", html_escape(ctx_name))
            } else {
                String::new()
            };

            for path in paths {
                let Some(tok) = map.get(path) else {
                    continue;
                };
                if tok.token_type == "color" {
                    write_color_card(&mut color_cards, tok, &ctx_attr);
                    write_table_row(&mut color_rows, tok, &ctx_attr);
                } else {
                    write_table_row(&mut other_rows, tok, &ctx_attr);
                }
            }
        }

        let _ = write!(
            html,
            "<section class=\"group-section\" id=\"group-{safe_group}\">\
             <div class=\"group-head\"><h2>{safe_group} <a class=\"group-anchor\" href=\"#group-{safe_group}\">#</a></h2>\
             <span class=\"group-count\">{} token{}</span></div>",
            paths.len(),
            if paths.len() == 1 { "" } else { "s" }
        );

        if !color_cards.is_empty() {
            let _ = write!(html, "<div class=\"color-grid\">{color_cards}</div>");
            let _ = write!(
                html,
                "<div class=\"color-table-wrap\"><div class=\"table-card\"><table class=\"token-table\">\
                 <thead><tr><th class=\"col-preview\">Preview</th><th class=\"col-token\">Token</th><th class=\"col-value\">Value</th><th class=\"col-lineage\">Lineage</th></tr></thead>\
                 <tbody>{color_rows}</tbody></table></div></div>"
            );
        }

        if !other_rows.is_empty() {
            let margin = if color_cards.is_empty() {
                ""
            } else {
                " style=\"margin-top:14px\""
            };
            let _ = write!(
                html,
                "<div class=\"table-card\"{margin}><table class=\"token-table\">\
                 <thead><tr><th class=\"col-preview\">Preview</th><th class=\"col-token\">Token</th><th class=\"col-value\">Value</th><th class=\"col-lineage\">Lineage</th></tr></thead>\
                 <tbody>{other_rows}</tbody></table></div>"
            );
        }

        html.push_str("</section>\n");
    }

    html
}

fn write_color_card(buf: &mut String, tok: &InspectorToken, ctx_attr: &str) {
    let search = token_search_blob(tok);
    let safe_path = html_escape(&tok.path);
    let safe_group = html_escape(&tok.group);
    let safe_val = html_escape(&tok.css_value);
    let display_val = tok.hex.as_deref().unwrap_or(&tok.css_value);
    let wcag_chip = tok.contrast_white.map_or_else(String::new, |r| {
        let grade = if r >= 7.0 {
            "AAA"
        } else if r >= 4.5 {
            "AA"
        } else {
            ""
        };
        if grade.is_empty() {
            format!("<span class=\"wcag-chip\">{r:.1}:1</span>")
        } else {
            format!("<span class=\"wcag-chip\">{grade} {r:.1}:1</span>")
        }
    });
    let dep_tag = if tok.deprecated.is_some() {
        "<span class=\"badge badge-dep\">deprecated</span>"
    } else {
        ""
    };
    let alias_hint = tok.alias_chain.first().map_or_else(
        || {
            let n = tok.dependents.len();
            format!("{n} dep{}", if n == 1 { "" } else { "s" })
        },
        |a| format!("→ {}", html_escape(a)),
    );
    let display_name_html = tok
        .path
        .strip_prefix(&format!("{}.", tok.group))
        .map_or_else(
            || breakable_path(&tok.path),
            |rest| {
                format!(
                    "<span class=\"token-path-prefix\">{safe_group}.<wbr></span>{}",
                    breakable_path(rest)
                )
            },
        );

    let _ = writeln!(
        buf,
        "<button type=\"button\" class=\"color-card\" data-token-item=\"1\" data-path=\"{safe_path}\" data-group=\"{safe_group}\" data-type=\"color\" data-search=\"{search}\"{ctx_attr}>\
         <div class=\"swatch-hero\"><div class=\"swatch-fill\" style=\"background:{safe_val}\"></div><div class=\"swatch-badges\">{wcag_chip}</div></div>\
         <div class=\"color-card-body\">\
           <div class=\"token-path\" title=\"{safe_path}\">{display_name_html}</div>\
           <div class=\"token-val-mono\">{}</div>\
           <div class=\"token-sub-meta\"><span>{alias_hint}</span>{dep_tag}</div>\
         </div>\
         </button>",
        html_escape(display_val)
    );
}

fn write_table_row(buf: &mut String, tok: &InspectorToken, ctx_attr: &str) {
    let search = token_search_blob(tok);
    let safe_path = html_escape(&tok.path);
    let safe_group = html_escape(&tok.group);
    let safe_type = html_escape(&tok.token_type);
    let safe_css_var = html_escape(&tok.css_var);
    let safe_value = html_escape(&tok.css_value);
    let preview = render_inline_preview(tok);

    let desc_html = tok.description.as_deref().map_or_else(String::new, |d| {
        format!("<div class=\"cell-desc\">{}</div>", html_escape(d))
    });
    let dep_html = match &tok.deprecated {
        Some(serde_json::Value::Bool(true)) => {
            "<span class=\"badge badge-dep\" style=\"margin-top:4px\">deprecated</span>".to_owned()
        }
        Some(serde_json::Value::String(msg)) => format!(
            "<span class=\"badge badge-dep\" style=\"margin-top:4px\">deprecated: {}</span>",
            html_escape(msg)
        ),
        _ => String::new(),
    };
    let dep_count = tok.dependents.len();
    let dep_label = format!(
        "{dep_count} dependent{}",
        if dep_count == 1 { "" } else { "s" }
    );
    let lineage_html = if let Some(first_alias) = tok.alias_chain.first() {
        let esc_alias = html_escape(first_alias);
        format!(
            "<span class=\"alias-pill\" title=\"→ {esc_alias}\">→ {esc_alias}</span><div class=\"cell-token-var\">{dep_label}</div>"
        )
    } else {
        format!(
            "<span class=\"badge\">{safe_type}</span><div class=\"cell-token-var\">{dep_label}</div>"
        )
    };

    let _ = writeln!(
        buf,
        "<tr class=\"token-row\" data-token-item=\"1\" data-path=\"{safe_path}\" data-group=\"{safe_group}\" data-type=\"{safe_type}\" data-search=\"{search}\"{ctx_attr}>\
         <td class=\"preview-cell\">{preview}</td>\
         <td><div class=\"cell-token-name\"><code class=\"copyable\" title=\"Click to copy\">{safe_path}</code></div>\
             <div class=\"cell-token-var\"><code class=\"copyable\" title=\"Click to copy\">{safe_css_var}</code></div>{desc_html}{dep_html}</td>\
         <td class=\"cell-val\">{safe_value}</td>\
         <td class=\"col-lineage-cell\">{lineage_html}</td>\
         </tr>"
    );
}

fn render_inline_preview(tok: &InspectorToken) -> String {
    let safe_val = html_escape(&tok.css_value);
    match tok.token_type.as_str() {
        "color" | "gradient" => format!(
            "<div class=\"mini-swatch\"><span style=\"background:{safe_val}\"></span></div>"
        ),
        "dimension" => {
            let px = tok.dimension_px.unwrap_or(16.0).clamp(3.0, 72.0);
            format!(
                "<div class=\"dim-ruler\"><div class=\"dim-bar\" style=\"width:{px:.0}px\"></div></div>"
            )
        }
        "shadow" => format!(
            "<div class=\"shadow-stage\"><div class=\"shadow-preview\" style=\"box-shadow:{safe_val}\"></div></div>"
        ),
        "border" => format!("<div class=\"shadow-preview\" style=\"border:{safe_val}\"></div>"),
        "typography" | "fontFamily" | "fontWeight" => {
            let style = tok
                .specimen_style
                .as_deref()
                .unwrap_or("font-size:14px;font-weight:600");
            format!(
                "<span class=\"typo-specimen\" style=\"{}\">Aa</span>",
                html_escape(style)
            )
        }
        "cubicBezier" | "transition" => {
            let svg = tok
                .bezier_svg
                .clone()
                .unwrap_or_else(|| "<span class=\"num-pill\">~</span>".to_owned());
            let dur_ms = tok.duration_ms.unwrap_or(700.0).max(1.0);
            let delay_ms = tok.delay_ms.unwrap_or(0.0).max(0.0);
            let ease = tok.timing_function.as_deref().unwrap_or("ease-in-out");
            let safe_ease = html_escape(ease);
            format!(
                "<div class=\"bezier-inline\" style=\"--motion-dur:{dur_ms:.0}ms;--motion-delay:{delay_ms:.0}ms;--motion-ease:{safe_ease}\" title=\"Hover row to preview {safe_val}\">\
                 {svg}\
                 <div class=\"motion-rail motion-rail-sm\"><span class=\"motion-dot\"></span></div>\
                 </div>"
            )
        }
        "duration" => {
            let pct = tok.dimension_px.unwrap_or(40.0).clamp(10.0, 100.0);
            let dur_ms = tok.duration_ms.unwrap_or(200.0).max(1.0);
            format!(
                "<div class=\"motion-inline\" style=\"--motion-dur:{dur_ms:.0}ms;--motion-delay:0ms;--motion-ease:linear\" title=\"Hover row to preview {safe_val}\">\
                 <div class=\"motion-rail\"><span class=\"motion-fill\" style=\"width:{pct:.0}%\"></span><span class=\"motion-dot\"></span></div>\
                 </div>"
            )
        }
        "number" => render_number_inline_preview(tok, &safe_val),
        _ => format!("<span class=\"num-pill\" title=\"{safe_val}\">{safe_val}</span>"),
    }
}

fn render_number_inline_preview(tok: &InspectorToken, safe_val: &str) -> String {
    let val = tok.number_value.unwrap_or(0.0);
    match tok.number_kind.as_deref() {
        Some("lineHeight") => {
            // Map line-height ratio (typically 1.0..2.2) to a clear visual bar gap (2px..7px)
            let gap = ((val - 0.9) * 4.5).clamp(1.5, 7.5);
            format!(
                "<div class=\"lh-preview\" style=\"gap:{gap:.1}px\" title=\"Line height {safe_val}\">\
                 <span style=\"width:78%\"></span><span style=\"width:100%\"></span><span style=\"width:62%\"></span>\
                 </div>"
            )
        }
        Some("opacity") => {
            let alpha = val.clamp(0.0, 1.0);
            format!(
                "<div class=\"mini-swatch\" title=\"Opacity {safe_val}\"><span style=\"background:var(--accent);opacity:{alpha:.3}\"></span></div>"
            )
        }
        Some("zIndex") => format!(
            "<div class=\"z-preview\" title=\"z-index {safe_val}\">\
             <svg width=\"14\" height=\"14\" viewBox=\"0 0 16 16\" fill=\"none\" aria-hidden=\"true\">\
               <path d=\"M8 2.2 14 5.5 8 8.8 2 5.5 8 2.2Z\" fill=\"var(--accent)\" fill-opacity=\"0.28\" stroke=\"var(--accent)\" stroke-width=\"1.2\" stroke-linejoin=\"round\"/>\
               <path d=\"M2.5 8.6 8 11.6 13.5 8.6\" stroke=\"currentColor\" stroke-opacity=\"0.55\" stroke-width=\"1.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
               <path d=\"M2.5 11.4 8 14.3 13.5 11.4\" stroke=\"currentColor\" stroke-opacity=\"0.35\" stroke-width=\"1.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
             </svg>\
             <span>{safe_val}</span>\
             </div>"
        ),
        _ => format!("<span class=\"num-pill\" title=\"{safe_val}\">{safe_val}</span>"),
    }
}

fn classify_number_kind(path: &str, value: f64) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.contains("lineheight")
        || lower.contains("line-height")
        || lower.contains("line_height")
        || lower.contains("leading")
    {
        "lineHeight"
    } else if (lower.contains("opacity") || lower.contains("alpha")) && (0.0..=1.0).contains(&value)
    {
        "opacity"
    } else if lower.contains("zindex")
        || lower.contains("z-index")
        || lower.contains("z_index")
        || lower.starts_with("z.")
    {
        "zIndex"
    } else {
        "number"
    }
}

fn breakable_path(raw: &str) -> String {
    html_escape(raw).replace('.', ".<wbr>")
}

fn token_search_blob(tok: &InspectorToken) -> String {
    html_escape(
        &format!(
            "{} {} {} {} {}",
            tok.path,
            tok.css_var,
            tok.token_type,
            tok.css_value,
            tok.description.as_deref().unwrap_or("")
        )
        .to_lowercase(),
    )
}

#[allow(clippy::too_many_lines)]
fn build_inspector_token(
    graph: &TokenGraph,
    path: &TokenPath,
    tok: &ResolvedToken,
) -> InspectorToken {
    let css_value = format_css_value(tok);
    let css_var = to_css_var(path);
    let token_type = tok
        .token_type
        .as_ref()
        .map_or("unknown", TokenType::as_dtcg_str)
        .to_owned();
    let group = path
        .as_str()
        .split('.')
        .next()
        .unwrap_or("tokens")
        .to_owned();

    let deprecated = match &tok.deprecated {
        Some(TokenDeprecation::Flag(true)) => Some(serde_json::Value::Bool(true)),
        Some(TokenDeprecation::Reason(msg)) => Some(serde_json::Value::String(msg.clone())),
        _ => None,
    };

    let (hex, color_space, contrast_white, contrast_black) = match &tok.typed {
        Some(TypedValue::Color(c)) => {
            let white = solid_srgb(1.0, 1.0, 1.0);
            let black = solid_srgb(0.0, 0.0, 0.0);
            let hex_str = if c.is_opaque() {
                c.to_hex().ok()
            } else {
                let [r, g, b] = c.to_srgb_gamut_mapped().unwrap_or([0.0, 0.0, 0.0]);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let out = format!(
                    "#{:02x}{:02x}{:02x}{:02x}",
                    (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (b.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (c.alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
                );
                Some(out)
            };
            (
                hex_str,
                Some(c.color_space.as_str().to_owned()),
                c.contrast_ratio_over(&white).ok(),
                c.contrast_ratio_over(&black).ok(),
            )
        }
        _ => (None, None, None, None),
    };

    let dimension_px = match &tok.typed {
        Some(TypedValue::Dimension(d)) => Some(crate::react_native::dimension_to_dp(*d)),
        Some(TypedValue::Duration(d)) => {
            let ms = crate::react_native::duration_to_ms(*d);
            Some((ms / 500.0 * 100.0).clamp(10.0, 100.0))
        }
        _ => None,
    };

    let specimen_style = match &tok.typed {
        Some(TypedValue::Typography(t)) => {
            let fam = font_family_css(&t.font_family);
            let wt = t.font_weight.to_numeric();
            Some(format!("font-family:{fam};font-weight:{wt};font-size:15px"))
        }
        Some(TypedValue::FontFamily(ff)) => Some(format!(
            "font-family:{};font-size:15px",
            font_family_css(ff)
        )),
        Some(TypedValue::FontWeight(fw)) => {
            Some(format!("font-weight:{};font-size:15px", fw.to_numeric()))
        }
        _ => None,
    };

    let bezier_svg = match &tok.typed {
        Some(TypedValue::CubicBezier(pts)) => Some(render_bezier_svg(*pts)),
        Some(TypedValue::Transition(t)) => Some(render_bezier_svg(t.timing_function)),
        _ => None,
    };

    let (duration_ms, delay_ms, timing_function) = match &tok.typed {
        Some(TypedValue::Duration(d)) => {
            (Some(crate::react_native::duration_to_ms(*d)), None, None)
        }
        Some(TypedValue::CubicBezier([x1, y1, x2, y2])) => (
            None,
            None,
            Some(format!("cubic-bezier({x1}, {y1}, {x2}, {y2})")),
        ),
        Some(TypedValue::Transition(t)) => {
            let [x1, y1, x2, y2] = t.timing_function;
            (
                Some(crate::react_native::duration_to_ms(t.duration)),
                Some(crate::react_native::duration_to_ms(t.delay)),
                Some(format!("cubic-bezier({x1}, {y1}, {x2}, {y2})")),
            )
        }
        _ => (None, None, None),
    };

    let (number_value, number_kind) = match &tok.typed {
        Some(TypedValue::Number(n)) => (
            Some(*n),
            Some(classify_number_kind(path.as_str(), *n).to_owned()),
        ),
        _ => (None, None),
    };

    let dependents: Vec<String> = graph
        .transitive_dependents(path)
        .into_iter()
        .map(|p| p.as_str().to_owned())
        .collect();

    let snippets = build_platform_snippets(path, tok, &css_var);

    InspectorToken {
        path: path.as_str().to_owned(),
        group,
        token_type,
        css_var,
        css_value,
        description: tok.description.clone(),
        deprecated,
        hex,
        color_space,
        contrast_white,
        contrast_black,
        dimension_px,
        specimen_style,
        bezier_svg,
        duration_ms,
        delay_ms,
        timing_function,
        number_value,
        number_kind,
        alias_chain: tok
            .alias_chain
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect(),
        dependents,
        snippets,
    }
}

fn build_platform_snippets(
    path: &TokenPath,
    tok: &ResolvedToken,
    css_var: &str,
) -> BTreeMap<String, String> {
    let tw_var = to_tailwind_var(path, tok.token_type);
    let camel = to_style_key(path);
    let scss_name = path
        .as_str()
        .strip_suffix(".$root")
        .unwrap_or(path.as_str())
        .replace('.', "-");
    let ts_access = path
        .as_str()
        .strip_suffix(".$root")
        .unwrap_or(path.as_str())
        .split('.')
        .map(|seg| {
            if seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !seg.starts_with(|c: char| c.is_ascii_digit())
            {
                format!(".{seg}")
            } else {
                format!("[\"{seg}\"]")
            }
        })
        .collect::<String>();

    BTreeMap::from([
        ("css".to_owned(), format!("var({css_var})")),
        ("tailwind".to_owned(), format!("var({tw_var})")),
        ("ts".to_owned(), format!("tokens{ts_access}")),
        ("rn".to_owned(), format!("tokens.{camel}")),
        ("swift".to_owned(), format!("KentoTokens.{camel}")),
        ("kotlin".to_owned(), format!("KentoTokens.{camel}")),
        ("flutter".to_owned(), format!("KentoTokens.{camel}")),
        ("scss".to_owned(), format!("${scss_name}")),
    ])
}

fn render_bezier_svg([x1, y1, x2, y2]: [f64; 4]) -> String {
    let sx = |x: f64| 6.0 + x.clamp(0.0, 1.0) * 40.0;
    let sy = |y: f64| 22.0 - y.clamp(-0.3, 1.3) * 18.0;
    let cx1 = sx(x1);
    let cy1 = sy(y1);
    let cx2 = sx(x2);
    let cy2 = sy(y2);
    format!(
        "<svg class=\"curve-svg\" viewBox=\"0 0 52 26\" fill=\"none\" aria-hidden=\"true\">\
         <line x1=\"6\" y1=\"22\" x2=\"{cx1:.1}\" y2=\"{cy1:.1}\" stroke=\"currentColor\" stroke-opacity=\"0.28\" stroke-width=\"1\"/>\
         <line x1=\"46\" y1=\"4\" x2=\"{cx2:.1}\" y2=\"{cy2:.1}\" stroke=\"currentColor\" stroke-opacity=\"0.28\" stroke-width=\"1\"/>\
         <path d=\"M 6 22 C {cx1:.1} {cy1:.1}, {cx2:.1} {cy2:.1}, 46 4\" stroke=\"var(--accent)\" stroke-width=\"2\" stroke-linecap=\"round\"/>\
         <circle cx=\"{cx1:.1}\" cy=\"{cy1:.1}\" r=\"1.8\" fill=\"var(--accent)\"/>\
         <circle cx=\"{cx2:.1}\" cy=\"{cy2:.1}\" r=\"1.8\" fill=\"var(--accent)\"/>\
         </svg>"
    )
}

fn font_family_css(ff: &FontFamilyValue) -> String {
    match ff {
        FontFamilyValue::Single(s) => s.clone(),
        FontFamilyValue::Stack(v) => v.join(", "),
    }
}

const fn solid_srgb(r: f64, g: f64, b: f64) -> ColorValue {
    ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(r),
            ColorComponent::Number(g),
            ColorComponent::Number(b),
        ],
        alpha: 1.0,
        hex: None,
    }
}
