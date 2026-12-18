//! Built-in Android XML Resources target generator (`plugin = "android-xml"`).
//!
//! Emits Android `<resources>` XML (`<color>`, `<dimen>`, `<integer>`, `<string>`)
//! and, when `contexts = true` on a resolver project, generates qualifier resource
//! files (e.g. `values-night/tokens.xml` for `dark`) containing only context overrides.

use crate::filter;
use crate::ledger::{self, Emit, Scope};
use crate::react_native::{dimension_to_dp_with_base, duration_to_ms};
use kento_color::ColorValue;
use kento_core::{FontFamilyValue, Severity, TargetConfig, TokenPath, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{ResolvedToken, ResolverDocument, ResolverRunOutput};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Built-in Android XML Resources generator (`plugin = "android-xml"`).
pub struct AndroidXmlGenerator;

impl Generator for AndroidXmlGenerator {
    fn name(&self) -> &'static str {
        "android-xml"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        let entries = collect_android_xml_entries(ctx.resolved, ctx.target);
        Ok(vec![GeneratedFile {
            path: ctx.target.output.clone(),
            contents: render_xml_document(&entries),
        }])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct XmlEntry {
    tag: &'static str,
    extra_attrs: &'static str,
    value: String,
}

fn collect_android_xml_entries(
    resolved: &BTreeMap<TokenPath, ResolvedToken>,
    target: &TargetConfig,
) -> BTreeMap<String, XmlEntry> {
    let mut entries = BTreeMap::new();
    for (path, token) in resolved {
        let name = android_res_name(path, target);
        if let Some(entry) = token_to_xml_entry(path, token, target.rem_base, target.roles) {
            // Android namespaces resources by type across the whole target, but each generated
            // file is one name-keyed map, so both scopes are recorded.
            let res_type = if entry.tag == "item" {
                "dimen"
            } else {
                entry.tag
            };
            ledger::record(path, || {
                Emit::new(
                    Scope::target(format!("Android @{res_type} resources")),
                    &name,
                )
                .access(format!("@{res_type}/{name}"))
                .role(
                    token.token_type,
                    token.role,
                    !target.roles && roles_change(path, token),
                )
            });
            ledger::record(path, || {
                Emit::new(Scope::file("Android resource file entries"), &name)
            });
            entries.insert(name, entry);
        }
    }
    entries
}

fn token_to_xml_entry(
    path: &TokenPath,
    token: &ResolvedToken,
    rem_base: f64,
    roles: bool,
) -> Option<XmlEntry> {
    let typed = token.typed.as_ref()?;
    match typed {
        TypedValue::Color(c) => Some(XmlEntry {
            tag: "color",
            extra_attrs: "",
            value: android_hex_color(c),
        }),
        TypedValue::Dimension(d) => {
            let dp = dimension_to_dp_with_base(*d, rem_base);
            let unit = if is_text_measure(path, token, roles) {
                "sp"
            } else {
                "dp"
            };
            Some(XmlEntry {
                tag: "dimen",
                extra_attrs: "",
                value: format!("{}{unit}", format_xml_number(dp)),
            })
        }
        TypedValue::Duration(d) => {
            #[allow(clippy::cast_possible_truncation)]
            let ms = duration_to_ms(*d).round() as i64;
            Some(XmlEntry {
                tag: "integer",
                extra_attrs: "",
                value: ms.to_string(),
            })
        }
        TypedValue::FontWeight(fw) => Some(XmlEntry {
            tag: "integer",
            extra_attrs: "",
            value: fw.to_numeric().clamp(1, 1000).to_string(),
        }),
        TypedValue::FontFamily(ff) => {
            let primary = match ff {
                FontFamilyValue::Single(s) => s.as_str(),
                FontFamilyValue::Stack(v) => v.first().map_or("sans-serif", String::as_str),
            };
            Some(XmlEntry {
                tag: "string",
                extra_attrs: "",
                value: xml_escape(primary),
            })
        }
        TypedValue::Number(n) => {
            if n.is_finite() && (*n - n.round()).abs() < f64::EPSILON {
                #[allow(clippy::cast_possible_truncation)]
                let i = n.round() as i64;
                Some(XmlEntry {
                    tag: "integer",
                    extra_attrs: "",
                    value: i.to_string(),
                })
            } else {
                Some(XmlEntry {
                    tag: "item",
                    extra_attrs: " format=\"float\" type=\"dimen\"",
                    value: format_xml_number(*n),
                })
            }
        }
        TypedValue::Typography(t) => Some(XmlEntry {
            tag: "dimen",
            extra_attrs: "",
            value: format!(
                "{}sp",
                format_xml_number(dimension_to_dp_with_base(t.font_size, rem_base))
            ),
        }),
        _ => None,
    }
}

fn render_xml_document(entries: &BTreeMap<String, XmlEntry>) -> String {
    let mut buf = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <!-- Generated by Kento (Android XML Resources) — do not edit manually -->\n\
         <resources>\n",
    );
    for (name, entry) in entries {
        let _ = writeln!(
            buf,
            "    <{} name=\"{name}\"{}>{}</{}>",
            entry.tag, entry.extra_attrs, entry.value, entry.tag
        );
    }
    buf.push_str("</resources>\n");
    buf
}

/// Generates base Android XML resources plus qualified override files (e.g. `values-night/tokens.xml`).
#[must_use]
pub(crate) fn multi_context_android_xml(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Vec<GeneratedFile> {
    let base_entries = collect_android_xml_entries(base_ctx.resolved, base_ctx.target);
    let mut files = vec![GeneratedFile {
        path: base_ctx.target.output.clone(),
        contents: render_xml_document(&base_entries),
    }];

    for (mod_name, modifier) in doc.modifiers_in_order() {
        let active_default = base_contexts
            .get(&mod_name)
            .or(modifier.default.as_ref())
            .cloned();

        for ctx_name in modifier.contexts.keys() {
            if active_default.as_deref() == Some(ctx_name.as_str()) {
                continue;
            }
            let mut inputs = base_contexts.clone();
            inputs.insert(mod_name.clone(), ctx_name.clone());
            let run = resolve(&inputs);
            if run
                .diagnostics
                .iter()
                .any(|d| d.severity == Severity::Error)
            {
                continue;
            }
            let filtered = filter::filter_resolved(&run.resolution.tokens, base_ctx.target);
            // Only the entries that differ from the base file are written to the qualifier file.
            let (ctx_entries, held) =
                ledger::hold(|| collect_android_xml_entries(&filtered, base_ctx.target));
            let diffs: BTreeMap<String, XmlEntry> = ctx_entries
                .into_iter()
                .filter(|(k, v)| base_entries.get(k) != Some(v))
                .collect();

            // Two tokens of this context that asked for one resource name: the map kept one,
            // and the survivor may equal the base and drop out of the diff. Those attempts are
            // recorded either way; unchanged entries nobody contested stay out of the ledger.
            let contested = held.contested();
            let qualifier_path = android_qualifier_path(&base_ctx.target.output, ctx_name);
            ledger::in_file(&qualifier_path, || {
                ledger::in_context(&format!("{mod_name}={ctx_name}"), || {
                    ledger::commit(held, |name| {
                        diffs.contains_key(name) || contested.contains(name)
                    });
                });
            });
            if !diffs.is_empty() {
                files.push(GeneratedFile {
                    path: qualifier_path,
                    contents: render_xml_document(&diffs),
                });
            }
        }
    }

    files
}

fn android_qualifier_path(base_output: &Path, ctx_name: &str) -> PathBuf {
    let qualifier = if ctx_name.eq_ignore_ascii_case("dark") {
        "night".to_owned()
    } else {
        ctx_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect()
    };

    let file_name = base_output
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("tokens.xml");

    if let Some(parent) = base_output.parent() {
        let parent_name = parent.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if parent_name == "values" {
            let grand = parent.parent().unwrap_or_else(|| Path::new(""));
            return grand.join(format!("values-{qualifier}")).join(file_name);
        }
        return parent.join(format!("values-{qualifier}")).join(file_name);
    }

    PathBuf::from(format!("values-{qualifier}")).join(file_name)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn android_hex_color(color: &ColorValue) -> String {
    let [r, g, b] = color.to_srgb_gamut_mapped().unwrap_or([0.0, 0.0, 0.0]);
    let a8 = (color.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let r8 = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g8 = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b8 = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
    if a8 == 255 {
        format!("#{r8:02X}{g8:02X}{b8:02X}")
    } else {
        format!("#{a8:02X}{r8:02X}{g8:02X}{b8:02X}")
    }
}

fn android_res_name(path: &TokenPath, target: &TargetConfig) -> String {
    let raw = filter::transform_token_path_str(path, target);
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            if out.is_empty() && ch.is_ascii_digit() {
                out.push_str("token_");
            }
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    let trimmed = out.trim_end_matches('_');
    if trimmed.is_empty() {
        "token".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Text measures are written in `sp`: by role with `roles = true`, otherwise by the frozen
/// path-substring guess.
fn is_text_measure(path: &TokenPath, token: &ResolvedToken, roles: bool) -> bool {
    if roles {
        token.role.is_text_measure()
    } else {
        is_text_dimension(path)
    }
}

/// Whether `roles = true` would change this token's unit.
pub(crate) fn roles_change(path: &TokenPath, token: &ResolvedToken) -> bool {
    matches!(token.typed, Some(TypedValue::Dimension(_)))
        && is_text_measure(path, token, true) != is_text_measure(path, token, false)
}

fn is_text_dimension(path: &TokenPath) -> bool {
    let lower = path.as_str().to_ascii_lowercase();
    lower.contains("font.size")
        || lower.contains("fontsize")
        || lower.contains("font-size")
        || lower.contains("text.size")
        || lower.contains("letter")
        || lower.contains("lineheight")
        || lower.contains("line-height")
}

fn format_xml_number(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_owned();
    }
    let rounded = (v * 1000.0).round() / 1000.0;
    if (rounded - rounded.round()).abs() < f64::EPSILON {
        format!("{rounded:.0}")
    } else {
        format!("{rounded}")
    }
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("\\'"),
            _ => out.push(ch),
        }
    }
    out
}

/// Generates base Android XML resources plus qualified override files (e.g. `values-night/tokens.xml`).
///
/// # Errors
/// [`CompileError::ContextResolution`](crate::CompileError::ContextResolution) when a modifier
/// context fails to resolve: the output would silently lack it.
pub fn generate_multi_context_android_xml(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<Vec<GeneratedFile>, crate::CompileError> {
    crate::require_contexts(base_contexts, resolve, |resolve| {
        multi_context_android_xml(base_ctx, doc, base_contexts, resolve)
    })
}
