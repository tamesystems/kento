//! Portable, zero-filesystem-I/O JSON API and `wasm-bindgen` exports for Kento —
//! runs identically in browsers, Figma plugins, edge runtimes, and Node.js.

pub mod project;

pub use project::{
    audit_project_json, build_project_json, check_build_project_json, check_project_json,
    diff_projects_json, export_audit_manifest_json, export_project_json,
    inspect_project_token_json, lint_project_json, resolve_project_json, test_project_json,
};

use kento_color::ColorValue;
use kento_compiler::{
    AndroidXmlGenerator, AuditReport, CssGenerator, DocsGenerator, DtcgBundleGenerator,
    FigmaGenerator, FixChange, FlutterGenerator, ImportOptions, KotlinGenerator, LitGenerator,
    PandaGenerator, ReactNativeGenerator, RootKey, ScssGenerator, StylexGenerator, SwiftGenerator,
    TailwindGenerator, TailwindV3Generator, TokensStudioGenerator, TypeScriptGenerator,
    UnoCssGenerator, VanillaExtractGenerator, diff_snapshots, fix_dtcg_str, format_dtcg_str,
    import_css_variables_with, import_figma_variables_with, import_style_dictionary,
    import_tokens_studio_with, render_audit_markdown, render_audit_sarif, render_audit_text,
    render_diff_markdown, render_lint_markdown, render_test_markdown,
};
use kento_core::{Diagnostic, Severity, TargetConfig, TokenPath};
use kento_parser::parse_str;
use kento_plugin::{GenerateContext, Generator};
use kento_resolver::{ResolvedToken, resolve_graph};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use wasm_bindgen::prelude::wasm_bindgen;

#[derive(Serialize)]
struct ResolveResponse {
    ok: bool,
    tokens: BTreeMap<TokenPath, ResolvedToken>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct FormatResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    formatted: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct FixResponse {
    ok: bool,
    changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    formatted: Option<String>,
    changes: Vec<FixChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct CompileTextResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    output: Option<String>,
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize)]
struct ContrastResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ratio: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aa_normal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aa_large: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aaa_normal: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    aaa_large: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Parses, resolves, and validates a DTCG 2025.10 JSON string, returning a JSON report.
#[must_use]
#[wasm_bindgen(js_name = parseAndResolve)]
pub fn parse_and_resolve_json(tokens_json: &str, strict: bool) -> String {
    let parsed = parse_str(tokens_json, None);
    let resolved = resolve_graph(&parsed.graph, strict);
    let mut diagnostics = parsed.diagnostics;
    if !strict {
        for diag in &mut diagnostics {
            if diag.code == kento_core::DiagnosticCode::UnknownType {
                diag.severity = Severity::Warning;
            }
        }
    }
    diagnostics.extend(resolved.diagnostics);

    let ok = !diagnostics.iter().any(|d| d.severity == Severity::Error);
    let resp = ResolveResponse {
        ok,
        tokens: resolved.tokens,
        diagnostics,
    };
    serde_json::to_string(&resp).unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Computes a semantic diff + `SemVer` bump between two DTCG JSON strings.
#[must_use]
#[wasm_bindgen(js_name = diffDocuments)]
pub fn diff_documents_json(base_json: &str, head_json: &str) -> String {
    let base_parsed = parse_str(base_json, None);
    let head_parsed = parse_str(head_json, None);
    let base_res = resolve_graph(&base_parsed.graph, false);
    let head_res = resolve_graph(&head_parsed.graph, false);
    let diff = diff_snapshots(&base_parsed.graph, &base_res.tokens, &head_res.tokens);
    serde_json::to_string(&diff).unwrap_or_else(|_| "{}".to_owned())
}

/// Canonically formats a DTCG JSON string.
#[must_use]
#[wasm_bindgen(js_name = formatDocument)]
pub fn format_document_json(tokens_json: &str) -> String {
    let resp = match format_dtcg_str(tokens_json) {
        Ok(formatted) => FormatResponse {
            ok: true,
            formatted: Some(formatted),
            error: None,
        },
        Err(err) => FormatResponse {
            ok: false,
            formatted: None,
            error: Some(err.to_string()),
        },
    };
    serde_json::to_string(&resp).unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Mechanically autofixes common real-world DTCG spec deviations in a token JSON document.
#[must_use]
#[wasm_bindgen(js_name = fixDocument)]
pub fn fix_document_json(tokens_json: &str) -> String {
    let resp = match fix_dtcg_str(tokens_json) {
        Ok(res) => FixResponse {
            ok: true,
            changed: res.changed,
            formatted: Some(res.formatted),
            changes: res.changes,
            error: None,
        },
        Err(err) => FixResponse {
            ok: false,
            changed: false,
            formatted: None,
            changes: Vec::new(),
            error: Some(err.to_string()),
        },
    };
    serde_json::to_string(&resp).unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

fn downgrade_lenient_unknown_type(diagnostics: &mut [Diagnostic]) {
    for diag in diagnostics {
        if diag.code == kento_core::DiagnosticCode::UnknownType {
            diag.severity = Severity::Warning;
        }
    }
}

/// Compiles a DTCG JSON string directly to CSS custom properties.
#[must_use]
#[wasm_bindgen(js_name = compileCss)]
pub fn compile_css_json(tokens_json: &str, preserve_references: bool) -> String {
    let parsed = parse_str(tokens_json, None);
    let resolved = resolve_graph(&parsed.graph, false);
    let mut diagnostics = parsed.diagnostics;
    downgrade_lenient_unknown_type(&mut diagnostics);
    diagnostics.extend(resolved.diagnostics);

    let has_err = diagnostics.iter().any(|d| d.severity == Severity::Error);
    if has_err {
        return serde_json::to_string(&CompileTextResponse {
            ok: false,
            output: None,
            diagnostics,
        })
        .unwrap_or_else(|_| "{\"ok\":false}".to_owned());
    }

    let target = TargetConfig {
        plugin: "css".to_owned(),
        output: PathBuf::from("tokens.css"),
        preserve_references,
        ..TargetConfig::default()
    };
    let ctx = GenerateContext {
        graph: &parsed.graph,
        resolved: &resolved.tokens,
        target: &target,
    };
    let output = CssGenerator
        .generate(&ctx)
        .ok()
        .and_then(|mut v| v.pop())
        .map(|f| f.contents);

    serde_json::to_string(&CompileTextResponse {
        ok: output.is_some(),
        output,
        diagnostics,
    })
    .unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Compiles a DTCG JSON string directly to a typed TypeScript module.
#[must_use]
#[wasm_bindgen(js_name = compileTypeScript)]
pub fn compile_typescript_json(tokens_json: &str) -> String {
    let parsed = parse_str(tokens_json, None);
    let resolved = resolve_graph(&parsed.graph, false);
    let mut diagnostics = parsed.diagnostics;
    downgrade_lenient_unknown_type(&mut diagnostics);
    diagnostics.extend(resolved.diagnostics);

    let has_err = diagnostics.iter().any(|d| d.severity == Severity::Error);
    if has_err {
        return serde_json::to_string(&CompileTextResponse {
            ok: false,
            output: None,
            diagnostics,
        })
        .unwrap_or_else(|_| "{\"ok\":false}".to_owned());
    }

    let target = TargetConfig {
        plugin: "typescript".to_owned(),
        output: PathBuf::from("tokens.ts"),
        ..TargetConfig::default()
    };
    let ctx = GenerateContext {
        graph: &parsed.graph,
        resolved: &resolved.tokens,
        target: &target,
    };
    let output = TypeScriptGenerator
        .generate(&ctx)
        .ok()
        .and_then(|mut v| v.pop())
        .map(|f| f.contents);

    serde_json::to_string(&CompileTextResponse {
        ok: output.is_some(),
        output,
        diagnostics,
    })
    .unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

/// Compiles a DTCG JSON string directly to a React Native `StyleSheet` TypeScript module.
#[must_use]
#[wasm_bindgen(js_name = compileReactNative)]
pub fn compile_react_native_json(tokens_json: &str) -> String {
    compile_single_target(
        tokens_json,
        "react-native",
        "tokens.rn.ts",
        false,
        &ReactNativeGenerator,
    )
}

/// Compiles a DTCG JSON string directly to Tailwind CSS v4 `@theme` custom properties.
#[must_use]
#[wasm_bindgen(js_name = compileTailwind)]
pub fn compile_tailwind_json(tokens_json: &str, preserve_references: bool) -> String {
    compile_single_target(
        tokens_json,
        "tailwind",
        "tokens.tailwind.css",
        preserve_references,
        &TailwindGenerator,
    )
}

/// Compiles a DTCG JSON string directly to `SwiftUI` `Color`/`CGFloat`/`Font` tokens.
#[must_use]
#[wasm_bindgen(js_name = compileSwift)]
pub fn compile_swift_json(tokens_json: &str) -> String {
    compile_single_target(
        tokens_json,
        "swift",
        "KentoTokens.swift",
        false,
        &SwiftGenerator,
    )
}

/// Compiles a DTCG JSON string directly to Kotlin / Jetpack Compose tokens.
#[must_use]
#[wasm_bindgen(js_name = compileKotlin)]
pub fn compile_kotlin_json(tokens_json: &str) -> String {
    compile_single_target(
        tokens_json,
        "kotlin",
        "KentoTokens.kt",
        false,
        &KotlinGenerator,
    )
}

/// Compiles a DTCG JSON string directly to a self-contained static HTML token catalog.
#[must_use]
#[wasm_bindgen(js_name = compileDocs)]
pub fn compile_docs_json(tokens_json: &str) -> String {
    compile_single_target(tokens_json, "docs", "index.html", false, &DocsGenerator)
}

/// Exports a DTCG JSON string to Figma Variables REST API JSON (`meta.variableCollections` + `meta.variables`).
#[must_use]
#[wasm_bindgen(js_name = exportFigma)]
pub fn export_figma_json(tokens_json: &str, preserve_references: bool) -> String {
    compile_single_target(
        tokens_json,
        "figma",
        "figma-variables.json",
        preserve_references,
        &FigmaGenerator,
    )
}

/// Compiles a DTCG JSON string directly to Flutter / Dart constants.
#[must_use]
#[wasm_bindgen(js_name = compileFlutter)]
pub fn compile_flutter_json(tokens_json: &str) -> String {
    compile_single_target(
        tokens_json,
        "flutter",
        "kento_tokens.dart",
        false,
        &FlutterGenerator,
    )
}

/// Compiles a DTCG JSON string directly to SCSS / Sass `!default` variables and `$kento-tokens` map.
#[must_use]
#[wasm_bindgen(js_name = compileScss)]
pub fn compile_scss_json(tokens_json: &str, preserve_references: bool) -> String {
    compile_single_target(
        tokens_json,
        "scss",
        "tokens.scss",
        preserve_references,
        &ScssGenerator,
    )
}

/// Compiles a DTCG JSON string directly to Android XML `<resources>`.
#[must_use]
#[wasm_bindgen(js_name = compileAndroidXml)]
pub fn compile_android_xml_json(tokens_json: &str) -> String {
    compile_single_target(
        tokens_json,
        "android-xml",
        "tokens.xml",
        false,
        &AndroidXmlGenerator,
    )
}

/// Compiles a DTCG JSON string directly to a Tailwind CSS v3 TypeScript preset.
#[must_use]
#[wasm_bindgen(js_name = compileTailwindV3)]
pub fn compile_tailwind_v3_json(tokens_json: &str, preserve_references: bool) -> String {
    compile_single_target(
        tokens_json,
        "tailwind-v3",
        "tailwind.preset.ts",
        preserve_references,
        &TailwindV3Generator,
    )
}

/// Compiles a DTCG JSON string directly to Meta `StyleX` `defineVars` tokens.
#[must_use]
#[wasm_bindgen(js_name = compileStylex)]
pub fn compile_stylex_json(tokens_json: &str) -> String {
    compile_single_target(
        tokens_json,
        "stylex",
        "tokens.stylex.ts",
        false,
        &StylexGenerator,
    )
}

/// Compiles a DTCG JSON string directly to vanilla-extract `createThemeContract` + `createTheme`.
#[must_use]
#[wasm_bindgen(js_name = compileVanillaExtract)]
pub fn compile_vanilla_extract_json(tokens_json: &str) -> String {
    compile_single_target(
        tokens_json,
        "vanilla-extract",
        "tokens.css.ts",
        false,
        &VanillaExtractGenerator,
    )
}

/// Exports a DTCG JSON string to Tokens Studio JSON (`global` + `$metadata.tokenSetOrder`).
#[must_use]
pub fn export_tokens_studio_json(tokens_json: &str, preserve_references: bool) -> String {
    export_tokens_studio_json_with(tokens_json, preserve_references, None)
}

/// [`export_tokens_studio_json`] with a root key, and the `exportTokensStudio` of the
/// JavaScript API: `root_key` (`None`, or omitted from JavaScript, for no key) writes every
/// `$root` token as that child key of its group.
#[must_use]
#[wasm_bindgen(js_name = exportTokensStudio)]
// An optional string argument reaches a wasm-bindgen export owned.
#[allow(clippy::needless_pass_by_value)]
pub fn export_tokens_studio_json_with(
    tokens_json: &str,
    preserve_references: bool,
    root_key: Option<String>,
) -> String {
    let target = TargetConfig {
        plugin: "tokens-studio".to_owned(),
        output: PathBuf::from("tokens-studio.json"),
        preserve_references,
        root_key,
        ..TargetConfig::default()
    };
    compile_single(tokens_json, &target, &TokensStudioGenerator)
}

/// Compiles a DTCG JSON string to a Web Components / Lit Constructable `CSSStyleSheet` ES module.
#[must_use]
#[wasm_bindgen(js_name = compileLit)]
pub fn compile_lit_json(tokens_json: &str, preserve_references: bool) -> String {
    compile_single_target(
        tokens_json,
        "lit",
        "tokens.sheet.js",
        preserve_references,
        &LitGenerator,
    )
}

/// Compiles a DTCG JSON string into a canonical standalone DTCG 2025.10 single-file bundle.
#[must_use]
#[wasm_bindgen(js_name = compileDtcgBundle)]
pub fn compile_dtcg_bundle_json(tokens_json: &str, preserve_references: bool) -> String {
    compile_single_target(
        tokens_json,
        "dtcg-bundle",
        "tokens.bundle.json",
        preserve_references,
        &DtcgBundleGenerator,
    )
}

/// Compiles a DTCG JSON string to a Panda CSS `tokens` + `semanticTokens` preset module.
#[must_use]
#[wasm_bindgen(js_name = compilePanda)]
pub fn compile_panda_json(tokens_json: &str) -> String {
    compile_single_target(
        tokens_json,
        "panda",
        "tokens.panda.ts",
        false,
        &PandaGenerator,
    )
}

/// Compiles a DTCG JSON string to a typed `UnoCSS` preset module.
#[must_use]
#[wasm_bindgen(js_name = compileUnoCss)]
pub fn compile_unocss_json(tokens_json: &str, preserve_references: bool) -> String {
    compile_single_target(
        tokens_json,
        "unocss",
        "unocss.preset.ts",
        preserve_references,
        &UnoCssGenerator,
    )
}

#[derive(Serialize)]
struct ImportResponse {
    ok: bool,
    token_count: usize,
    sets_imported: usize,
    modes_imported: usize,
    files: BTreeMap<String, String>,
    /// What the import left for `kento check` to report (see `ImportedProject::warnings`).
    warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// Imports a Figma Variables REST API JSON export into canonical DTCG 2025.10 virtual project files.
///
/// `roles` (off when `None`, or omitted from JavaScript) reads variable names as whole
/// words, lets scopes decide a type before the name, and gives aliased variables one type.
/// Rust callers of earlier versions pass `None`.
#[must_use]
#[wasm_bindgen(js_name = importFigma)]
pub fn import_figma_json(figma_json: &str, roles: Option<bool>) -> String {
    encode_import_result(import_figma_variables_with(
        figma_json,
        ImportOptions::with_roles(roles.unwrap_or(false)),
    ))
}

/// Imports a legacy or mixed Tokens Studio JSON export into canonical DTCG 2025.10 virtual project files.
///
/// `root_key` (`None`, or omitted from JavaScript, for the previous behaviour) is the child
/// key that stands for a group's `$root` token, as an export with the same key wrote it.
#[must_use]
#[wasm_bindgen(js_name = importTokensStudio)]
// An optional string argument reaches a wasm-bindgen export owned.
#[allow(clippy::needless_pass_by_value)]
pub fn import_tokens_studio_json(tokens_studio_json: &str, root_key: Option<String>) -> String {
    let root_key = match root_key.as_deref().map(RootKey::new).transpose() {
        Ok(root_key) => root_key,
        Err(err) => return encode_import_result(Err(err)),
    };
    encode_import_result(import_tokens_studio_with(
        tokens_studio_json,
        root_key.as_ref(),
    ))
}

/// Imports CSS custom properties (`--*`) into canonical DTCG 2025.10 virtual project files.
///
/// `roles` (off when `None`, or omitted from JavaScript) reads property names as whole
/// words. Rust callers of earlier versions pass `None`.
#[must_use]
#[wasm_bindgen(js_name = importCss)]
pub fn import_css_json(raw_css: &str, roles: Option<bool>) -> String {
    encode_import_result(import_css_variables_with(
        raw_css,
        ImportOptions::with_roles(roles.unwrap_or(false)),
    ))
}

/// Imports a Style Dictionary v3/v4 JSON document into canonical DTCG 2025.10 virtual project files.
#[must_use]
#[wasm_bindgen(js_name = importStyleDictionary)]
pub fn import_style_dictionary_json(sd_json: &str) -> String {
    encode_import_result(import_style_dictionary(sd_json))
}

fn encode_import_result(
    res: Result<kento_compiler::ImportedProject, kento_compiler::InteropError>,
) -> String {
    match res {
        Ok(imported) => serde_json::to_string(&ImportResponse {
            ok: true,
            token_count: imported.token_count,
            sets_imported: imported.sets_imported,
            modes_imported: imported.modes_imported,
            files: imported
                .files
                .into_iter()
                .map(|(p, c)| (p.to_string_lossy().into_owned(), c))
                .collect(),
            warnings: imported.warnings,
            error: None,
        })
        .unwrap_or_default(),
        Err(err) => serde_json::to_string(&ImportResponse {
            ok: false,
            token_count: 0,
            sets_imported: 0,
            modes_imported: 0,
            files: BTreeMap::new(),
            warnings: Vec::new(),
            error: Some(err.to_string()),
        })
        .unwrap_or_default(),
    }
}

fn compile_single_target<G: Generator>(
    tokens_json: &str,
    plugin: &str,
    output_name: &str,
    preserve_references: bool,
    generator: &G,
) -> String {
    let target = TargetConfig {
        plugin: plugin.to_owned(),
        output: PathBuf::from(output_name),
        preserve_references,
        ..TargetConfig::default()
    };
    compile_single(tokens_json, &target, generator)
}

fn compile_single<G: Generator>(tokens_json: &str, target: &TargetConfig, generator: &G) -> String {
    let plugin = target.plugin.as_str();
    let parsed = parse_str(tokens_json, None);
    let resolved = resolve_graph(&parsed.graph, false);
    let mut diagnostics = parsed.diagnostics;
    downgrade_lenient_unknown_type(&mut diagnostics);
    diagnostics.extend(resolved.diagnostics);

    let has_err = diagnostics.iter().any(|d| d.severity == Severity::Error);
    if has_err {
        return serde_json::to_string(&CompileTextResponse {
            ok: false,
            output: None,
            diagnostics,
        })
        .unwrap_or_else(|_| "{\"ok\":false}".to_owned());
    }

    let ctx = GenerateContext {
        graph: &parsed.graph,
        resolved: &resolved.tokens,
        target,
    };
    // Interop exports are the whole deliverable, so they are checked like a build target:
    // two tokens that would overwrite each other in the document fail instead.
    let generated = if matches!(plugin, "figma" | "tokens-studio") {
        match kento_compiler::ledger::checked_export("export", plugin, &target.output, || {
            generator.generate(&ctx)
        }) {
            Ok(generated) => generated,
            Err(report) => {
                diagnostics.push(Diagnostic::error(
                    kento_core::DiagnosticCode::DuplicateToken,
                    report.for_standalone_export().to_string(),
                ));
                return serde_json::to_string(&CompileTextResponse {
                    ok: false,
                    output: None,
                    diagnostics,
                })
                .unwrap_or_else(|_| "{\"ok\":false}".to_owned());
            }
        }
    } else {
        generator.generate(&ctx)
    };
    let output = match generated {
        Ok(mut files) => files.pop().map(|f| f.contents),
        Err(err) => {
            diagnostics.push(Diagnostic::error(
                kento_core::DiagnosticCode::InvalidResolver,
                err.to_string(),
            ));
            None
        }
    };

    serde_json::to_string(&CompileTextResponse {
        ok: output.is_some(),
        output,
        diagnostics,
    })
    .unwrap_or_else(|_| "{\"ok\":false}".to_owned())
}

#[derive(Serialize)]
struct CompositeColorResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    css: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn contrast_error_json(msg: String) -> String {
    serde_json::to_string(&ContrastResponse {
        ok: false,
        ratio: None,
        aa_normal: None,
        aa_large: None,
        aaa_normal: None,
        aaa_large: None,
        error: Some(msg),
    })
    .unwrap_or_default()
}

fn eval_contrast_colors(fg: &ColorValue, bg: &ColorValue, over: Option<&ColorValue>) -> String {
    let effective_bg = if let Some(backdrop) = over {
        match bg.composite_over(backdrop) {
            Ok(c) => c,
            Err(err) => return contrast_error_json(err.to_string()),
        }
    } else {
        bg.clone()
    };

    let resp = match fg.contrast_ratio_over(&effective_bg) {
        Ok(ratio) => ContrastResponse {
            ok: true,
            ratio: Some(ratio),
            aa_normal: Some(ratio >= 4.5),
            aa_large: Some(ratio >= 3.0),
            aaa_normal: Some(ratio >= 7.0),
            aaa_large: Some(ratio >= 4.5),
            error: None,
        },
        Err(err) => ContrastResponse {
            ok: false,
            ratio: None,
            aa_normal: None,
            aa_large: None,
            aaa_normal: None,
            aaa_large: None,
            error: Some(err.to_string()),
        },
    };
    serde_json::to_string(&resp).unwrap_or_default()
}

/// Evaluates WCAG contrast ratio and AA/AAA compliance between two DTCG color objects,
/// automatically alpha-compositing translucent foregrounds over the background.
#[must_use]
#[wasm_bindgen(js_name = checkColorContrast)]
pub fn check_color_contrast_json(fg_color_json: &str, bg_color_json: &str) -> String {
    let fg: ColorValue = match serde_json::from_str(fg_color_json) {
        Ok(c) => c,
        Err(err) => return contrast_error_json(format!("invalid foreground color: {err}")),
    };
    let bg: ColorValue = match serde_json::from_str(bg_color_json) {
        Ok(c) => c,
        Err(err) => return contrast_error_json(format!("invalid background color: {err}")),
    };
    eval_contrast_colors(&fg, &bg, None)
}

/// Evaluates WCAG contrast ratio of `fg` over a (possibly translucent) `bg` fill
/// painted onto an opaque `over` backdrop surface.
#[must_use]
#[wasm_bindgen(js_name = checkColorContrastOver)]
pub fn check_color_contrast_over_json(
    fg_color_json: &str,
    bg_color_json: &str,
    over_color_json: &str,
) -> String {
    let fg: ColorValue = match serde_json::from_str(fg_color_json) {
        Ok(c) => c,
        Err(err) => return contrast_error_json(format!("invalid foreground color: {err}")),
    };
    let bg: ColorValue = match serde_json::from_str(bg_color_json) {
        Ok(c) => c,
        Err(err) => return contrast_error_json(format!("invalid background color: {err}")),
    };
    let over: ColorValue = match serde_json::from_str(over_color_json) {
        Ok(c) => c,
        Err(err) => return contrast_error_json(format!("invalid backdrop color: {err}")),
    };
    eval_contrast_colors(&fg, &bg, Some(&over))
}

/// Alpha-composites a source DTCG color over a backdrop color in sRGB (`source-over`).
#[must_use]
#[wasm_bindgen(js_name = compositeColor)]
pub fn composite_color_json(fg_color_json: &str, bg_color_json: &str) -> String {
    let fg: ColorValue = match serde_json::from_str(fg_color_json) {
        Ok(c) => c,
        Err(err) => {
            return serde_json::to_string(&CompositeColorResponse {
                ok: false,
                color: None,
                css: None,
                error: Some(format!("invalid foreground color: {err}")),
            })
            .unwrap_or_default();
        }
    };
    let bg: ColorValue = match serde_json::from_str(bg_color_json) {
        Ok(c) => c,
        Err(err) => {
            return serde_json::to_string(&CompositeColorResponse {
                ok: false,
                color: None,
                css: None,
                error: Some(format!("invalid background color: {err}")),
            })
            .unwrap_or_default();
        }
    };

    let resp = match fg.composite_over(&bg) {
        Ok(color) => {
            let css = color.to_css();
            CompositeColorResponse {
                ok: true,
                color: Some(color),
                css: Some(css),
                error: None,
            }
        }
        Err(err) => CompositeColorResponse {
            ok: false,
            color: None,
            css: None,
            error: Some(err.to_string()),
        },
    };
    serde_json::to_string(&resp).unwrap_or_default()
}

/// Validates and resolves an entire Kento project (`kento.toml` + virtual JSON file map).
#[must_use]
#[wasm_bindgen(js_name = checkProject)]
pub fn check_project_wasm(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    project::check_project_json(manifest_toml, files_json, contexts_json)
}

/// Resolves an entire Kento project for a context map and returns all resolved tokens.
#[must_use]
#[wasm_bindgen(js_name = resolveProject)]
pub fn resolve_project_wasm(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    project::resolve_project_json(manifest_toml, files_json, contexts_json)
}

/// Compiles all targets configured in `kento.toml` using an in-memory virtual file map.
#[must_use]
#[wasm_bindgen(js_name = buildProject)]
pub fn build_project_wasm(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    project::build_project_json(manifest_toml, files_json, contexts_json)
}

/// Builds one checked interop document (`figma` or `tokens-studio`) for the project. The
/// project's configured targets do not run; the response's only file is the document.
///
/// `root_key` (`tokens-studio` only, `None` or omitted for the previous behaviour) writes
/// every `$root` token as that child key of its group.
#[must_use]
#[wasm_bindgen(js_name = exportProject)]
// An optional string argument reaches a wasm-bindgen export owned.
#[allow(clippy::needless_pass_by_value)]
pub fn export_project_wasm(
    manifest_toml: &str,
    files_json: &str,
    contexts_json: &str,
    format: &str,
    root_key: Option<String>,
) -> String {
    project::export_project_json(
        manifest_toml,
        files_json,
        contexts_json,
        format,
        root_key.as_deref(),
    )
}

/// Inspects a single token's resolved value, provenance, and transitive dependents.
#[must_use]
#[wasm_bindgen(js_name = inspectProjectToken)]
pub fn inspect_project_token_wasm(
    manifest_toml: &str,
    files_json: &str,
    token_path: &str,
    contexts_json: &str,
) -> String {
    project::inspect_project_token_json(manifest_toml, files_json, token_path, contexts_json)
}

/// Runs validation and built-in policy lints against an in-memory Kento project.
#[must_use]
#[wasm_bindgen(js_name = lintProject)]
pub fn lint_project_wasm(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    project::lint_project_json(manifest_toml, files_json, contexts_json)
}

/// Computes a semantic diff and `SemVer` bump between two virtual Kento projects.
#[must_use]
#[wasm_bindgen(js_name = diffProjects)]
pub fn diff_projects_wasm(
    base_manifest_toml: &str,
    base_files_json: &str,
    head_manifest_toml: &str,
    head_files_json: &str,
    base_contexts_json: &str,
    head_contexts_json: &str,
) -> String {
    project::diff_projects_json(
        base_manifest_toml,
        base_files_json,
        head_manifest_toml,
        head_files_json,
        base_contexts_json,
        head_contexts_json,
    )
}

/// Runs declarative `[tests]` assertions against an in-memory Kento project.
#[must_use]
#[wasm_bindgen(js_name = testProject)]
pub fn test_project_wasm(manifest_toml: &str, files_json: &str, contexts_json: &str) -> String {
    project::test_project_json(manifest_toml, files_json, contexts_json)
}

/// Renders a `SemanticDiff` JSON payload as a GitHub-Flavored Markdown PR impact report.
#[must_use]
#[wasm_bindgen(js_name = renderDiffMarkdown)]
pub fn render_diff_markdown_wasm(base_label: &str, head_label: &str, diff_json: &str) -> String {
    serde_json::from_str::<kento_compiler::SemanticDiff>(diff_json).map_or_else(
        |e| format!("<!-- invalid diff JSON: {e} -->"),
        |d| render_diff_markdown(base_label, head_label, &d),
    )
}

/// Renders a `TestReport` JSON payload as a GitHub-Flavored Markdown summary table.
#[must_use]
#[wasm_bindgen(js_name = renderTestMarkdown)]
pub fn render_test_markdown_wasm(report_json: &str) -> String {
    serde_json::from_str::<kento_compiler::TestReport>(report_json).map_or_else(
        |e| format!("<!-- invalid test report JSON: {e} -->"),
        |r| render_test_markdown(&r),
    )
}

/// Renders a `Diagnostic[]` JSON payload as a GitHub-Flavored Markdown lint table.
#[must_use]
#[wasm_bindgen(js_name = renderLintMarkdown)]
pub fn render_lint_markdown_wasm(diagnostics_json: &str) -> String {
    serde_json::from_str::<Vec<Diagnostic>>(diagnostics_json).map_or_else(
        |e| format!("<!-- invalid diagnostics JSON: {e} -->"),
        |d| render_lint_markdown(&d),
    )
}

/// Checks generated outputs against an existing virtual file map without mutating anything.
#[must_use]
#[wasm_bindgen(js_name = checkBuildProject)]
pub fn check_build_project_wasm(
    manifest_toml: &str,
    files_json: &str,
    existing_outputs_json: &str,
    contexts_json: &str,
) -> String {
    project::check_build_project_json(
        manifest_toml,
        files_json,
        existing_outputs_json,
        contexts_json,
    )
}

/// Exports the resolved `AuditManifest` JSON for a virtual Kento project.
#[must_use]
#[wasm_bindgen(js_name = exportAuditManifest)]
pub fn export_audit_manifest_wasm(
    manifest_toml: &str,
    files_json: &str,
    contexts_json: &str,
) -> String {
    project::export_audit_manifest_json(manifest_toml, files_json, contexts_json)
}

/// Audits a virtual map of source files against a virtual Kento project.
#[must_use]
#[wasm_bindgen(js_name = auditProject)]
pub fn audit_project_wasm(
    manifest_toml: &str,
    files_json: &str,
    source_files_json: &str,
    options_json: &str,
) -> String {
    project::audit_project_json(manifest_toml, files_json, source_files_json, options_json)
}

/// Renders an `AuditReport` JSON payload as human-readable text.
#[must_use]
#[wasm_bindgen(js_name = renderAuditText)]
pub fn render_audit_text_wasm(report_json: &str) -> String {
    serde_json::from_str::<AuditReport>(report_json).map_or_else(
        |e| format!("invalid audit report JSON: {e}"),
        |r| render_audit_text(&r),
    )
}

/// Renders an `AuditReport` JSON payload as a GitHub-Flavored Markdown table.
#[must_use]
#[wasm_bindgen(js_name = renderAuditMarkdown)]
pub fn render_audit_markdown_wasm(report_json: &str) -> String {
    serde_json::from_str::<AuditReport>(report_json).map_or_else(
        |e| format!("<!-- invalid audit report JSON: {e} -->"),
        |r| render_audit_markdown(&r),
    )
}

/// Renders an `AuditReport` JSON payload as SARIF 2.1.0 JSON.
#[must_use]
#[wasm_bindgen(js_name = renderAuditSarif)]
pub fn render_audit_sarif_wasm(report_json: &str) -> String {
    serde_json::from_str::<AuditReport>(report_json).map_or_else(
        |e| {
            format!(
                "{{\"error\":{}}}",
                serde_json::to_string(&e.to_string()).unwrap_or_default()
            )
        },
        |r| serde_json::to_string_pretty(&render_audit_sarif(&r)).unwrap_or_default(),
    )
}
