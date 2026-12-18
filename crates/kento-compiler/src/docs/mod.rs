//! Built-in static HTML design token catalog generator (`plugin = "docs"` / `kento docs`).
//!
//! Renders a zero-dependency, self-contained 3-column interactive documentation portal
//! combining left group/type navigation, visual color & motion previews, `⌘K` command
//! search, multi-context switching, alpha-composited WCAG contrast badges, and a
//! sticky Token Inspector with multi-platform copyable code snippets and clickable lineage.
//!
//! Every preview is drawn here, once, from the token's typed value and role ([`preview`]):
//! the table row directly, the inspector card as an inert `<template>` the page script
//! clones. The script only adds behaviour.

mod markup;
mod preview;
mod script;
mod styles;

pub use markup::html_escape;

use crate::format_css_value;
use crate::ledger::{EmitLedger, EmitRecord, pick_for_context};
use kento_core::{TokenDeprecation, TokenGraph, TokenPath, TokenType, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::ResolvedToken;
use markup::{CssValue, El, Markup, Prop, Style, el, void};
use preview::{Preview, Shown, Size, ZStack};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

/// Built-in static HTML documentation catalog generator (`plugin = "docs"`).
pub struct DocsGenerator;

impl Generator for DocsGenerator {
    fn name(&self) -> &'static str {
        "docs"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let catalog = Catalog::Single {
            graph: ctx.graph,
            resolved: ctx.resolved,
            active_contexts: &BTreeMap::new(),
        };
        let html = render_catalog("Design Tokens", &catalog, None, ctx.target.rem_base);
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

/// Root font size assumed when the caller has no docs target to take `rem_base` from.
const DEFAULT_REM_BASE: f64 = 16.0;

/// The root font size a catalog of this project is drawn at: the `rem_base` of its first
/// docs target (`plugin = "docs"`, or its aliases `documentation` and `html`), or 16 when it
/// configures none.
#[must_use]
pub fn docs_rem_base(config: &kento_core::Config) -> f64 {
    config
        .targets
        .values()
        .find(|target| crate::is_docs_plugin(&target.plugin))
        .map_or(DEFAULT_REM_BASE, |target| target.rem_base)
}

type Snapshots = BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)>;

/// What a catalog shows.
pub(crate) enum Catalog<'a> {
    /// One resolved graph.
    Single {
        graph: &'a TokenGraph,
        resolved: &'a BTreeMap<TokenPath, ResolvedToken>,
        active_contexts: &'a BTreeMap<String, String>,
    },
    /// One snapshot per value of `primary_axis`, switchable in the page.
    Multi {
        primary_axis: &'a str,
        default_context: &'a str,
        snapshots: &'a Snapshots,
    },
}

/// Renders `catalog`. With a `ledger`, platform snippets are what the targets of the same
/// build really emitted; labelled default examples are shown only when the build ran no
/// other target at all. `rem_base` is the docs target's root font size.
pub(crate) fn render_catalog(
    project_name: &str,
    catalog: &Catalog<'_>,
    ledger: Option<&EmitLedger>,
    rem_base: f64,
) -> String {
    let emitted = ledger
        .filter(|ledger| !ledger.targets().is_empty())
        .map(|ledger| SnippetIndex::from_ledger(ledger, false));
    match *catalog {
        Catalog::Single {
            graph,
            resolved,
            active_contexts,
        } => {
            let ctx_label = context_label(active_contexts);
            let mut snapshots = BTreeMap::new();
            snapshots.insert(ctx_label.clone(), (graph.clone(), resolved.clone()));
            let snippets =
                emitted.unwrap_or_else(|| SnippetIndex::default_examples(graph, resolved));
            render_catalog_document(
                project_name,
                &ctx_label,
                &snapshots,
                false,
                &snippets,
                rem_base,
            )
        }
        Catalog::Multi {
            primary_axis,
            default_context,
            snapshots,
        } => {
            let mut snippets = emitted
                .unwrap_or_else(|| SnippetIndex::default_examples_for(default_context, snapshots));
            if ledger.is_some() {
                snippets.primary_axis = Some(primary_axis.to_owned());
            }
            render_catalog_document(
                project_name,
                default_context,
                snapshots,
                true,
                &snippets,
                rem_base,
            )
        }
    }
}

/// Renders a self-contained static HTML token catalog for a resolved Kento token graph, drawn
/// at a 16px root font size. See [`render_html_catalog_with_rem_base`].
#[must_use]
pub fn render_html_catalog(
    project_name: &str,
    graph: &TokenGraph,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    active_contexts: &BTreeMap<String, String>,
) -> String {
    render_html_catalog_with_rem_base(
        project_name,
        graph,
        resolved,
        active_contexts,
        DEFAULT_REM_BASE,
    )
}

/// [`render_html_catalog`] with previews drawn at a root font size of `rem_base` pixels; for a
/// project, [`docs_rem_base`] gives the configured one.
#[must_use]
pub fn render_html_catalog_with_rem_base(
    project_name: &str,
    graph: &TokenGraph,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    active_contexts: &BTreeMap<String, String>,
    rem_base: f64,
) -> String {
    let catalog = Catalog::Single {
        graph,
        resolved,
        active_contexts,
    };
    render_catalog(project_name, &catalog, None, rem_base)
}

/// [`render_html_catalog`] for a project build: platform snippets come from `ledger`, i.e. from
/// what the targets configured in the same build really emitted. A token gets a snippet for a
/// target only if that target emitted it. Labelled default examples are shown only when the
/// build ran no other target at all. `rem_base` is the root font size of the previews.
#[must_use]
pub fn render_html_catalog_from_ledger(
    project_name: &str,
    graph: &TokenGraph,
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    active_contexts: &BTreeMap<String, String>,
    ledger: &EmitLedger,
    rem_base: f64,
) -> String {
    let catalog = Catalog::Single {
        graph,
        resolved,
        active_contexts,
    };
    render_catalog(project_name, &catalog, Some(ledger), rem_base)
}

/// [`render_multi_context_html_catalog`] for a project build; see
/// [`render_html_catalog_from_ledger`]. `snapshots` are keyed by the values of `primary_axis`.
#[must_use]
pub fn render_multi_context_html_catalog_from_ledger(
    project_name: &str,
    primary_axis: &str,
    default_context: &str,
    snapshots: &BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)>,
    ledger: &EmitLedger,
    rem_base: f64,
) -> String {
    let catalog = Catalog::Multi {
        primary_axis,
        default_context,
        snapshots,
    };
    render_catalog(project_name, &catalog, Some(ledger), rem_base)
}

fn context_label(active_contexts: &BTreeMap<String, String>) -> String {
    if active_contexts.is_empty() {
        "default".to_owned()
    } else {
        active_contexts
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Platform snippets per token, read from an [`EmitLedger`].
struct SnippetIndex {
    /// `(tab id, label)` per target, in build order.
    tabs: Vec<(String, String)>,
    /// `true` when the snippets are default examples rather than this build's own targets.
    defaults: bool,
    /// Addressable declarations per token, in emission order.
    records: BTreeMap<TokenPath, Vec<EmitRecord>>,
    /// CSS custom property declarations per token (of the target tooling reads names from).
    css: BTreeMap<TokenPath, Vec<EmitRecord>>,
    /// The axis whose values a multi-context catalog switches between.
    primary_axis: Option<String>,
}

impl SnippetIndex {
    fn from_ledger(ledger: &EmitLedger, defaults: bool) -> Self {
        let mut tabs: Vec<(String, String)> = Vec::new();
        for target in ledger.targets() {
            let shared = ledger
                .targets()
                .iter()
                .filter(|t| t.plugin == target.plugin)
                .count()
                > 1;
            let label = plugin_label(&target.plugin);
            let label = if shared {
                format!("{label} ({})", target.id)
            } else {
                label.to_owned()
            };
            tabs.push((target.id.clone(), label));
        }

        let mut records: BTreeMap<TokenPath, Vec<EmitRecord>> = BTreeMap::new();
        for record in ledger.records() {
            if record.access.is_some() {
                records
                    .entry(record.path.clone())
                    .or_default()
                    .push(record.clone());
            }
        }
        let css_names = ledger.css_names();
        let css = css_names
            .paths()
            .map(|path| {
                let declared = css_names.records(path).iter().map(|r| (*r).clone());
                (path.clone(), declared.collect())
            })
            .collect();

        Self {
            tabs,
            defaults,
            records,
            css,
            primary_axis: None,
        }
    }

    /// The record labels that mean the displayed context. A multi-context catalog shows the
    /// values of one axis, so `dark` is `<axis>=dark` (and bare `dark` for generators that
    /// record bare mode names), never another axis's `dark`. A single-context catalog's
    /// label is already `axis=value, ...`.
    fn wanted(&self, context: &str) -> Vec<String> {
        match &self.primary_axis {
            Some(axis) => vec![format!("{axis}={context}"), context.to_owned()],
            None => context.split(',').map(|p| p.trim().to_owned()).collect(),
        }
    }

    /// One snippet per target for `path` as displayed in `context`: the declaration written
    /// for that context, else the base declaration where the target emits one. A target that
    /// emits neither gets no snippet.
    fn snippets_for(
        &self,
        path: &TokenPath,
        context: &str,
        is_default: bool,
    ) -> BTreeMap<String, String> {
        let wanted = self.wanted(context);
        let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
        let mut out = BTreeMap::new();
        let Some(records) = self.records.get(path) else {
            return out;
        };
        for (tab, _) in &self.tabs {
            let of_target = records.iter().filter(|r| &*r.target == tab.as_str());
            if let Some(access) =
                pick_for_context(of_target, &wanted, is_default).and_then(|r| r.access.clone())
            {
                out.insert(tab.clone(), access);
            }
        }
        out
    }

    /// The custom property `path` is declared as in `context`; empty when none is.
    fn css_var_for(&self, path: &TokenPath, context: &str, is_default: bool) -> String {
        let wanted = self.wanted(context);
        let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
        self.css
            .get(path)
            .and_then(|records| pick_for_context(records.iter(), &wanted, is_default))
            .map_or_else(String::new, |r| r.name.clone())
    }

    /// Default examples for catalogs rendered without a project build: the built-in generators
    /// run in memory with default options, so the examples match what they would really export.
    fn default_examples(graph: &TokenGraph, resolved: &BTreeMap<TokenPath, ResolvedToken>) -> Self {
        let targets = [
            ("1", "css", "tokens.css"),
            ("2", "tailwind", "theme.css"),
            ("3", "typescript", "tokens.ts"),
            ("4", "react-native", "tokens.native.ts"),
            ("5", "swift", "Tokens.swift"),
            ("6", "kotlin", "Tokens.kt"),
            ("7", "flutter", "tokens.dart"),
            ("8", "scss", "_tokens.scss"),
        ]
        .into_iter()
        .map(|(order, plugin, output)| {
            let target = kento_core::TargetConfig {
                plugin: plugin.to_owned(),
                output: output.into(),
                ..kento_core::TargetConfig::default()
            };
            (format!("{order}-{plugin}"), target)
        })
        .collect();
        let config = kento_core::Config {
            project: kento_core::ProjectConfig {
                name: String::new(),
                spec: "2025.10".to_owned(),
                resolver: None,
                sources: Vec::new(),
            },
            targets,
            validation: kento_core::ValidationConfig::default(),
            tests: kento_core::TestsConfig::default(),
            audit: kento_core::AuditConfig::default(),
        };
        let check = crate::CheckOutput {
            loaded_files: 0,
            active_contexts: BTreeMap::new(),
            graph: graph.clone(),
            resolved: resolved.clone(),
            diagnostics: Vec::new(),
            context_origins: BTreeMap::new(),
        };
        let no_resolver =
            |_: &BTreeMap<String, String>| kento_resolver::ResolverRunOutput::default();
        let ledger = crate::run_targets(
            &config,
            &check,
            None,
            None,
            &no_resolver,
            crate::RunMode::Exhaustive {
                tolerate_failures: true,
            },
        )
        .map_or_else(|_| EmitLedger::default(), |out| out.ledger);
        Self::from_ledger(&ledger, true)
    }

    fn default_examples_for(
        default_context: &str,
        snapshots: &BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)>,
    ) -> Self {
        match snapshots
            .get(default_context)
            .or_else(|| snapshots.values().next())
        {
            Some((graph, resolved)) => Self::default_examples(graph, resolved),
            None => Self::from_ledger(&EmitLedger::default(), true),
        }
    }
}

fn plugin_label(plugin: &str) -> &str {
    match plugin {
        "css" => "CSS",
        "tailwind" | "tailwindcss" => "TW v4",
        "tailwind-v3" | "tailwindcss-v3" => "TW v3",
        "typescript" => "TS",
        "react-native" | "react-native-stylesheet" => "RN",
        "swift" | "swiftui" => "Swift",
        "kotlin" | "compose" => "Kotlin",
        "flutter" | "dart" => "Flutter",
        "scss" | "sass" => "SCSS",
        "stylex" => "StyleX",
        "panda" | "pandacss" => "Panda",
        "unocss" | "uno" => "UnoCSS",
        "android-xml" | "xml" => "Android",
        "xcassets" | "ios-xcassets" => "xcassets",
        "lit" | "css-sheet" | "constructable-css" => "Lit",
        other => other,
    }
}

/// Renders a multi-context static HTML token catalog where users can switch live between
/// resolved modifier contexts (e.g. `light` vs `dark`) inside a single self-contained file.
/// Drawn at a 16px root font size; see [`render_multi_context_html_catalog_with_rem_base`].
#[must_use]
pub fn render_multi_context_html_catalog(
    project_name: &str,
    default_context: &str,
    snapshots: &BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)>,
) -> String {
    render_multi_context_html_catalog_with_rem_base(
        project_name,
        default_context,
        snapshots,
        DEFAULT_REM_BASE,
    )
}

/// [`render_multi_context_html_catalog`] with previews drawn at a root font size of `rem_base`
/// pixels.
#[must_use]
pub fn render_multi_context_html_catalog_with_rem_base(
    project_name: &str,
    default_context: &str,
    snapshots: &BTreeMap<String, (TokenGraph, BTreeMap<TokenPath, ResolvedToken>)>,
    rem_base: f64,
) -> String {
    let catalog = Catalog::Multi {
        primary_axis: "",
        default_context,
        snapshots,
    };
    render_catalog(project_name, &catalog, None, rem_base)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogPayload<'a> {
    default_context: &'a str,
    contexts: BTreeMap<&'a str, BTreeMap<&'a str, &'a InspectorToken>>,
    /// `[tab id, label]` for every target that can supply a platform snippet.
    snippet_tabs: &'a [(String, String)],
    /// Snippets are default examples, not the output of this project's own targets.
    snippet_defaults: bool,
}

/// What the page script knows about a token: who it is, what to say about it, and which
/// `<template>` holds its inspector preview. Nothing here describes how to draw it.
#[derive(Serialize, Default)]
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
    /// Number of the `<template id="pv-N">` with the inspector preview.
    preview: usize,
    alias_chain: Vec<String>,
    dependents: Vec<String>,
    snippets: BTreeMap<String, String>,
    /// Per-tab caveat, e.g. a token only emitted for one context.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    snippet_notes: BTreeMap<String, String>,
}

/// A token of one context as the page shows it.
struct Entry {
    token: InspectorToken,
    preview: Preview,
    /// The preview cell of its table row.
    row: Markup,
}

/// Inspector previews, each stored once however many tokens and contexts share it.
#[derive(Default)]
struct Templates {
    ids: HashMap<Markup, usize>,
    list: Vec<Markup>,
}

impl Templates {
    fn intern(&mut self, preview: Markup) -> usize {
        if let Some(id) = self.ids.get(&preview) {
            return *id;
        }
        let id = self.list.len();
        self.list.push(preview.clone());
        self.ids.insert(preview, id);
        id
    }

    fn render(&self) -> Markup {
        self.list
            .iter()
            .enumerate()
            .map(|(id, preview)| {
                el("template")
                    .attr("id", &format!("pv-{id}"))
                    .child(preview.clone())
                    .finish()
            })
            .collect()
    }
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
    snapshots: &Snapshots,
    multi_context: bool,
    snippets: &SnippetIndex,
    rem_base: f64,
) -> String {
    let title = html_escape(project_name);

    let mut contexts: BTreeMap<String, BTreeMap<String, Entry>> = BTreeMap::new();
    let mut templates = Templates::default();
    let mut all_groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut all_types: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for (ctx_name, (graph, resolved)) in snapshots {
        let shown = (ctx_name.as_str(), ctx_name == default_context);
        let tokens: Vec<(InspectorToken, Preview)> = resolved
            .iter()
            .map(|(path, tok)| {
                (
                    build_inspector_token(graph, path, tok, snippets, shown),
                    preview::prepare(tok, rem_base),
                )
            })
            .collect();
        let stack = ZStack::of(
            tokens
                .iter()
                .map(|(token, preview)| (token.path.as_str(), token.css_value.as_str(), preview)),
        );
        let mut ctx_map = BTreeMap::new();
        for (mut token, preview) in tokens {
            let shown = Shown {
                path: &token.path,
                label: &token.css_value,
                stack: &stack,
            };
            let row = preview::layout(&preview, Size::Row, shown);
            let template = templates.intern(preview::layout(&preview, Size::Inspector, shown));
            token.preview = template;
            all_groups
                .entry(token.group.clone())
                .or_default()
                .insert(token.path.clone());
            all_types
                .entry(token.token_type.clone())
                .or_default()
                .insert(token.path.clone());
            ctx_map.insert(
                token.path.clone(),
                Entry {
                    token,
                    preview,
                    row,
                },
            );
        }
        contexts.insert(ctx_name.clone(), ctx_map);
    }

    let baseline_map = contexts
        .get(default_context)
        .or_else(|| contexts.values().next());
    let total_tokens = baseline_map.map_or(0, BTreeMap::len);
    let total_aliases = baseline_map.map_or(0, |m| {
        m.values()
            .filter(|t| !t.token.alias_chain.is_empty())
            .count()
    });
    let metrics = CatalogMetrics {
        tokens: total_tokens,
        groups: all_groups.len(),
        aliases: total_aliases,
        contexts: snapshots.len().max(1),
    };

    let group_nav_html = render_group_nav(&all_groups, total_tokens);
    let type_nav_html = render_type_nav(&all_types, total_tokens);
    let sections_html = render_grouped_sections(&all_groups, &contexts, multi_context);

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
        default_context,
        contexts: contexts
            .iter()
            .map(|(name, map)| {
                let tokens = map
                    .iter()
                    .map(|(path, entry)| (path.as_str(), &entry.token))
                    .collect();
                (name.as_str(), tokens)
            })
            .collect(),
        snippet_tabs: &snippets.tabs,
        snippet_defaults: snippets.defaults,
    };
    let json_data = serde_json::to_string(&payload)
        .unwrap_or_else(|_| "{}".to_owned())
        // `<` never appears raw: `<!--` followed by `<script` would otherwise put the HTML
        // parser in a state where the block swallows the page script.
        .replace('<', "\\u003c");
    let templates_html = templates.render().into_string();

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

{templates_html}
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
    contexts: &BTreeMap<String, BTreeMap<String, Entry>>,
    multi_context: bool,
) -> String {
    let mut html = String::new();

    for (group, paths) in groups {
        let safe_group = html_escape(group);
        let mut color_cards = String::new();
        let mut color_rows = String::new();
        let mut other_rows = String::new();

        for (ctx_name, map) in contexts {
            let context = multi_context.then_some(ctx_name.as_str());

            for path in paths {
                let Some(entry) = map.get(path) else {
                    continue;
                };
                if entry.token.token_type == "color" {
                    color_cards.push_str(color_card(entry, context).as_str());
                    color_cards.push('\n');
                    color_rows.push_str(table_row(entry, context).as_str());
                    color_rows.push('\n');
                } else {
                    other_rows.push_str(table_row(entry, context).as_str());
                    other_rows.push('\n');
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

/// The attributes filtering, search and selection read from a card or a row.
fn token_item(item: El, tok: &InspectorToken, context: Option<&str>) -> El {
    let item = item
        .attr("data-token-item", "1")
        .attr("data-path", &tok.path)
        .attr("data-group", &tok.group)
        .attr("data-type", &tok.token_type)
        .attr("data-search", &token_search_text(tok));
    match context {
        Some(context) => item.attr("data-ctx", context),
        None => item,
    }
}

fn deprecated_badge() -> El {
    el("span").class("badge badge-dep")
}

fn color_card(entry: &Entry, context: Option<&str>) -> Markup {
    let tok = &entry.token;
    let wcag_chip = preview::contrast_on_white(&entry.preview).map(|ratio| {
        let grade = if ratio >= 7.0 {
            "AAA "
        } else if ratio >= 4.5 {
            "AA "
        } else {
            ""
        };
        el("span")
            .class("wcag-chip")
            .text(&format!("{grade}{ratio:.1}:1"))
    });
    let alias_hint = tok.alias_chain.first().map_or_else(
        || {
            let n = tok.dependents.len();
            format!("{n} dep{}", if n == 1 { "" } else { "s" })
        },
        |alias| format!("→ {alias}"),
    );
    let name = el("div").class("token-path").attr("title", &tok.path);
    let name = match tok.path.strip_prefix(&format!("{}.", tok.group)) {
        Some(rest) => name
            .child(
                el("span")
                    .class("token-path-prefix")
                    .text(&format!("{}.", tok.group))
                    .child(void("wbr")),
            )
            .child(breakable_path(rest)),
        None => name.child(breakable_path(&tok.path)),
    };
    let fill = preview::card_fill(&entry.preview).unwrap_or_default();

    token_item(
        el("button").attr("type", "button").class("color-card"),
        tok,
        context,
    )
    .child(
        el("div")
            .class("swatch-hero")
            .child(el("div").class("swatch-fill").style(&fill))
            .child(el("div").class("swatch-badges").child(wcag_chip)),
    )
    .child(
        el("div")
            .class("color-card-body")
            .child(name)
            .child(
                el("div")
                    .class("token-val-mono")
                    .text(tok.hex.as_deref().unwrap_or(&tok.css_value)),
            )
            .child(
                el("div")
                    .class("token-sub-meta")
                    .child(el("span").text(&alias_hint))
                    .child(
                        tok.deprecated
                            .is_some()
                            .then(|| deprecated_badge().text("deprecated")),
                    ),
            ),
    )
    .finish()
}

fn table_row(entry: &Entry, context: Option<&str>) -> Markup {
    let tok = &entry.token;
    let copyable = |text: &str| {
        el("code")
            .class("copyable")
            .attr("title", "Click to copy")
            .text(text)
    };
    let badge_gap = Style::new().set(Prop::MarginTop, &CssValue::px_fixed(4.0, 0));
    let deprecated = match &tok.deprecated {
        Some(serde_json::Value::Bool(true)) => {
            Some(deprecated_badge().style(&badge_gap).text("deprecated"))
        }
        Some(serde_json::Value::String(msg)) => Some(
            deprecated_badge()
                .style(&badge_gap)
                .text(&format!("deprecated: {msg}")),
        ),
        _ => None,
    };
    let dep_count = tok.dependents.len();
    let dependents = el("div").class("cell-token-var").text(&format!(
        "{dep_count} dependent{}",
        if dep_count == 1 { "" } else { "s" }
    ));
    let lineage = tok.alias_chain.first().map_or_else(
        || el("span").class("badge").text(&tok.token_type),
        |alias| {
            let alias = format!("→ {alias}");
            el("span")
                .class("alias-pill")
                .attr("title", &alias)
                .text(&alias)
        },
    );

    token_item(el("tr").class("token-row"), tok, context)
        .child(el("td").class("preview-cell").child(entry.row.clone()))
        .child(
            el("td")
                .child(
                    el("div")
                        .class("cell-token-name")
                        .child(copyable(&tok.path)),
                )
                .child((!tok.css_var.is_empty()).then(|| {
                    el("div")
                        .class("cell-token-var")
                        .child(copyable(&tok.css_var))
                }))
                .child(
                    tok.description
                        .as_deref()
                        .map(|text| el("div").class("cell-desc").text(text)),
                )
                .child(deprecated),
        )
        .child(el("td").class("cell-val").text(&tok.css_value))
        .child(
            el("td")
                .class("col-lineage-cell")
                .child(lineage)
                .child(dependents),
        )
        .finish()
}

/// `a.b.c` with a line-break opportunity after every dot.
fn breakable_path(raw: &str) -> Markup {
    let mut out = Markup::default();
    for (index, segment) in raw.split('.').enumerate() {
        if index > 0 {
            out.push(Markup::text("."));
            out.push(void("wbr"));
        }
        out.push(Markup::text(segment));
    }
    out
}

fn token_search_text(tok: &InspectorToken) -> String {
    format!(
        "{} {} {} {} {}",
        tok.path,
        tok.css_var,
        tok.token_type,
        tok.css_value,
        tok.description.as_deref().unwrap_or("")
    )
    .to_lowercase()
}

fn build_inspector_token(
    graph: &TokenGraph,
    path: &TokenPath,
    tok: &ResolvedToken,
    index: &SnippetIndex,
    (context, is_default): (&str, bool),
) -> InspectorToken {
    let css_value = format_css_value(tok);
    // Empty when no target in this build declares a custom property for the token here.
    let css_var = index.css_var_for(path, context, is_default);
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

    let (hex, color_space) = match &tok.typed {
        Some(TypedValue::Color(c)) => {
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
            (hex_str, Some(c.color_space.as_str().to_owned()))
        }
        _ => (None, None),
    };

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
        preview: 0,
        alias_chain: tok
            .alias_chain
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect(),
        dependents: graph
            .transitive_dependents(path)
            .into_iter()
            .map(|p| p.as_str().to_owned())
            .collect(),
        snippets: index.snippets_for(path, context, is_default),
        snippet_notes: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests;
