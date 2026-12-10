//! Built-in static HTML design token catalog generator (`plugin = "docs"` / `kento docs`).

use crate::{format_css_value, to_css_var};
use kento_color::{ColorComponent, ColorSpace, ColorValue};
use kento_core::{TokenDeprecation, TokenGraph, TokenPath, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::ResolvedToken;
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
#[allow(clippy::too_many_lines)]
pub fn render_html_catalog(
    project_name: &str,
    graph: &TokenGraph,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    active_contexts: &BTreeMap<String, String>,
) -> String {
    let title = html_escape(project_name);
    let context_summary = if active_contexts.is_empty() {
        "default".to_owned()
    } else {
        active_contexts
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut rows = String::new();
    let mut types = BTreeSet::new();
    for (path, tok) in resolved {
        types.insert(tok.token_type.map_or("unknown", |t| t.as_dtcg_str()));
        write_token_row(&mut rows, graph, path, tok, None);
    }

    let mut type_pills = String::from(
        "<button class=\"pill active\" data-type=\"all\" type=\"button\">All</button>",
    );
    for t in &types {
        let esc = html_escape(t);
        let _ = write!(
            type_pills,
            "<button class=\"pill\" data-type=\"{esc}\" type=\"button\">{esc}</button>"
        );
    }

    render_catalog_shell(
        &title,
        &context_summary,
        resolved.len(),
        &type_pills,
        "",
        &rows,
    )
}

/// Renders a multi-context static HTML token catalog where users can switch live between
/// resolved modifier contexts (e.g. `light` vs `dark`) inside a single self-contained file.
#[must_use]
pub fn render_multi_context_html_catalog(
    project_name: &str,
    default_context: &str,
    snapshots: &BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)>,
) -> String {
    let title = html_escape(project_name);
    let mut rows = String::new();
    let mut types = BTreeSet::new();
    let mut default_count = 0usize;

    for (ctx_name, (graph, resolved)) in snapshots {
        if ctx_name == default_context || default_count == 0 {
            default_count = resolved.len();
        }
        for (path, tok) in resolved {
            types.insert(tok.token_type.map_or("unknown", |t| t.as_dtcg_str()));
            write_token_row(&mut rows, graph, path, tok, Some(ctx_name));
        }
    }

    let mut type_pills = String::from(
        "<button class=\"pill active\" data-type=\"all\" type=\"button\">All</button>",
    );
    for t in &types {
        let esc = html_escape(t);
        let _ = write!(
            type_pills,
            "<button class=\"pill\" data-type=\"{esc}\" type=\"button\">{esc}</button>"
        );
    }

    let mut ctx_selector = String::from("<select id=\"ctx\" aria-label=\"Token context\">");
    for ctx_name in snapshots.keys() {
        let esc = html_escape(ctx_name);
        let selected = if ctx_name == default_context {
            " selected"
        } else {
            ""
        };
        let _ = write!(
            ctx_selector,
            "<option value=\"{esc}\"{selected}>{esc}</option>"
        );
    }
    ctx_selector.push_str("</select>");

    render_catalog_shell(
        &title,
        default_context,
        default_count,
        &type_pills,
        &ctx_selector,
        &rows,
    )
}

#[allow(clippy::too_many_lines)]
fn render_catalog_shell(
    title: &str,
    context_summary: &str,
    count: usize,
    type_pills: &str,
    ctx_selector: &str,
    rows: &str,
) -> String {
    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>{title} — Kento Token Catalog</title>
<style>
  :root {{
    --bg: #ffffff;
    --surface: #f8fafc;
    --border: #e2e8f0;
    --fg: #0f172a;
    --muted: #64748b;
    --accent: #2563eb;
  }}
  [data-ui="dark"] {{
    --bg: #0b1120;
    --surface: #111827;
    --border: #1e293b;
    --fg: #f8fafc;
    --muted: #94a3b8;
    --accent: #60a5fa;
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    font-family: Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    background: var(--bg);
    color: var(--fg);
    line-height: 1.5;
  }}
  header {{
    padding: 24px 32px;
    border-bottom: 1px solid var(--border);
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
  }}
  h1 {{ margin: 0; font-size: 20px; font-weight: 650; letter-spacing: -0.02em; }}
  .meta {{ color: var(--muted); font-size: 13px; margin-top: 4px; }}
  .controls {{ display: flex; flex-wrap: wrap; gap: 10px; align-items: center; }}
  input[type="search"], select {{
    padding: 8px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    color: var(--fg);
    font-size: 13px;
  }}
  input[type="search"] {{ min-width: 240px; }}
  button {{
    padding: 7px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
    color: var(--fg);
    cursor: pointer;
    font-size: 13px;
  }}
  .pills {{
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 16px;
  }}
  .pill {{
    border-radius: 999px;
    padding: 4px 12px;
    font-size: 12px;
    font-weight: 500;
  }}
  .pill.active {{
    background: var(--accent);
    color: #ffffff;
    border-color: var(--accent);
  }}
  main {{ padding: 24px 32px 48px; max-width: 1200px; margin: 0 auto; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; }}
  th {{
    text-align: left;
    padding: 10px 12px;
    border-bottom: 1px solid var(--border);
    color: var(--muted);
    font-weight: 600;
    font-size: 12px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }}
  td {{
    padding: 12px;
    border-bottom: 1px solid var(--border);
    vertical-align: middle;
  }}
  code {{
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 12px;
    background: var(--surface);
    padding: 2px 6px;
    border-radius: 5px;
    border: 1px solid var(--border);
  }}
  code.copyable {{ cursor: pointer; }}
  code.copyable:hover {{ border-color: var(--accent); }}
  .swatch {{
    width: 36px;
    height: 24px;
    border-radius: 6px;
    border: 1px solid var(--border);
    display: inline-block;
  }}
  .bar {{
    height: 10px;
    border-radius: 4px;
    background: var(--accent);
    max-width: 120px;
  }}
  .shadow-box {{
    width: 44px;
    height: 24px;
    border-radius: 6px;
    background: var(--bg);
    border: 1px solid var(--border);
  }}
  .badge {{
    display: inline-block;
    padding: 2px 7px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--muted);
  }}
  .badge-dep {{ color: #b45309; border-color: #f59e0b; }}
  .desc {{ color: var(--muted); font-size: 12px; margin-top: 4px; }}
</style>
</head>
<body>
<header>
  <div>
    <h1>{title}</h1>
    <div class="meta">Generated by Kento · DTCG 2025.10 · {count} tokens · context: <span id="ctx-label">{ctx}</span></div>
  </div>
  <div class="controls">
    {ctx_selector}
    <input id="q" type="search" placeholder="Filter tokens by name, type, value..." />
    <button id="toggle" type="button">Toggle Dark UI</button>
  </div>
</header>
<main>
  <div class="pills" id="pills">{type_pills}</div>
  <table>
    <thead>
      <tr>
        <th>Preview</th>
        <th>Token</th>
        <th>Type</th>
        <th>Resolved Value</th>
        <th>Lineage &amp; Impact</th>
      </tr>
    </thead>
    <tbody id="rows">
{rows}
    </tbody>
  </table>
</main>
<script>
  const q = document.getElementById("q");
  const ctxSelect = document.getElementById("ctx");
  const ctxLabel = document.getElementById("ctx-label");
  const rows = Array.from(document.querySelectorAll("#rows tr"));
  const pills = Array.from(document.querySelectorAll("#pills .pill"));
  let activeType = "all";

  function applyFilters() {{
    const term = q.value.trim().toLowerCase();
    const activeCtx = ctxSelect ? ctxSelect.value : "";
    if (ctxLabel && activeCtx) ctxLabel.textContent = activeCtx;
    for (const tr of rows) {{
      const ctxOk = !activeCtx || !tr.dataset.ctx || tr.dataset.ctx === activeCtx;
      const typeOk = activeType === "all" || tr.dataset.type === activeType;
      const termOk = !term || tr.dataset.search.includes(term);
      tr.style.display = ctxOk && typeOk && termOk ? "" : "none";
    }}
  }}

  q.addEventListener("input", applyFilters);
  if (ctxSelect) ctxSelect.addEventListener("change", applyFilters);
  for (const pill of pills) {{
    pill.addEventListener("click", () => {{
      activeType = pill.dataset.type;
      for (const p of pills) p.classList.toggle("active", p === pill);
      applyFilters();
    }});
  }}
  document.getElementById("toggle").addEventListener("click", () => {{
    const root = document.documentElement;
    root.dataset.ui = root.dataset.ui === "dark" ? "" : "dark";
  }});
  for (const el of document.querySelectorAll("code.copyable")) {{
    el.addEventListener("click", () => {{
      if (navigator.clipboard) navigator.clipboard.writeText(el.textContent || "");
    }});
  }}
  applyFilters();
</script>
</body>
</html>
"##,
        ctx = html_escape(context_summary),
    )
}

fn write_token_row(
    buf: &mut String,
    graph: &TokenGraph,
    path: &TokenPath,
    tok: &ResolvedToken,
    ctx_name: Option<&str>,
) {
    let css_val = format_css_value(tok);
    let var_name = to_css_var(path);
    let type_name = tok.token_type.map_or("unknown", |t| t.as_dtcg_str());
    let preview = render_preview(tok, &css_val);

    let mut desc_html = String::new();
    if let Some(desc) = &tok.description {
        let _ = write!(desc_html, "<div class=\"desc\">{}</div>", html_escape(desc));
    }
    match &tok.deprecated {
        Some(TokenDeprecation::Flag(true)) => {
            desc_html.push_str("<span class=\"badge badge-dep\">deprecated</span>");
        }
        Some(TokenDeprecation::Reason(msg)) => {
            let _ = write!(
                desc_html,
                "<span class=\"badge badge-dep\">deprecated: {}</span>",
                html_escape(msg)
            );
        }
        _ => {}
    }

    let dependents = graph.transitive_dependents(path).len();
    let mut lineage = String::new();
    if !tok.alias_chain.is_empty() {
        let chain = tok
            .alias_chain
            .iter()
            .map(TokenPath::as_str)
            .collect::<Vec<_>>()
            .join(" → ");
        let _ = write!(lineage, "<div><code>→ {}</code></div>", html_escape(&chain));
    }
    let _ = write!(
        lineage,
        "<div class=\"desc\">{dependents} dependent(s)</div>"
    );

    let search_blob = html_escape(
        &format!(
            "{} {} {} {} {}",
            path.as_str(),
            var_name,
            type_name,
            css_val,
            tok.description.as_deref().unwrap_or("")
        )
        .to_lowercase(),
    );

    let ctx_attr =
        ctx_name.map_or_else(String::new, |c| format!(" data-ctx=\"{}\"", html_escape(c)));
    let safe_type = html_escape(type_name);
    let _ = writeln!(
        buf,
        "      <tr data-search=\"{search_blob}\" data-type=\"{safe_type}\"{ctx_attr}>\
         <td>{preview}</td>\
         <td><code class=\"copyable\" title=\"Click to copy\">{}</code><div class=\"desc\"><code class=\"copyable\" title=\"Click to copy\">{}</code></div>{desc_html}</td>\
         <td><span class=\"badge\">{safe_type}</span></td>\
         <td><code>{}</code></td>\
         <td>{lineage}</td>\
         </tr>",
        html_escape(path.as_str()),
        html_escape(&var_name),
        html_escape(&css_val),
    );
}

fn render_preview(tok: &ResolvedToken, css_val: &str) -> String {
    let safe_css = html_escape(css_val);
    match tok.typed.as_ref() {
        Some(TypedValue::Color(c)) => {
            let contrast_note = contrast_badge(c);
            format!("<span class=\"swatch\" style=\"background:{safe_css}\"></span>{contrast_note}")
        }
        Some(TypedValue::Dimension(d)) => {
            let px = crate::react_native::dimension_to_dp(*d).clamp(2.0, 120.0);
            format!("<div class=\"bar\" style=\"width:{px:.0}px\"></div>")
        }
        Some(TypedValue::Shadow(_)) => {
            format!("<div class=\"shadow-box\" style=\"box-shadow:{safe_css}\"></div>")
        }
        Some(TypedValue::Border(_)) => {
            format!("<div class=\"swatch\" style=\"border:{safe_css}\"></div>")
        }
        Some(TypedValue::Gradient(_)) => {
            format!("<div class=\"swatch\" style=\"background:{safe_css}\"></div>")
        }
        Some(TypedValue::Typography(t)) => {
            let weight = t.font_weight.to_numeric();
            format!("<span style=\"font-weight:{weight};font-size:14px\">Aa</span>")
        }
        _ => "<span class=\"badge\">·</span>".to_owned(),
    }
}

fn contrast_badge(color: &ColorValue) -> String {
    let white = ColorValue {
        color_space: ColorSpace::Srgb,
        components: [
            ColorComponent::Number(1.0),
            ColorComponent::Number(1.0),
            ColorComponent::Number(1.0),
        ],
        alpha: 1.0,
        hex: None,
    };
    let Ok(ratio) = color.contrast_ratio(&white) else {
        return String::new();
    };
    format!("<div class=\"desc\">{ratio:.1}:1 vs #fff</div>")
}
