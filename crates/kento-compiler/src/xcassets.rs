//! Built-in iOS Asset Catalog (`.xcassets`) Color Set target generator (`plugin = "xcassets"`).
//!
//! Emits an Apple `.xcassets` directory tree containing a root `Contents.json` and one
//! `<ColorName>.colorset/Contents.json` per color token, preserving wide-gamut `display-p3`
//! colors natively and combining `light` / `dark` / high-contrast resolver contexts into
//! Apple `appearances` entries.

use crate::ledger::{self, Emit, NameRule, Scope};
use crate::{filter, is_wide_gamut_color};
use kento_color::ColorValue;
use kento_core::{Severity, TargetConfig, TokenPath, TypedValue};
use kento_plugin::{GenerateContext, GeneratedFile, Generator, PluginError};
use kento_resolver::{ResolvedToken, ResolverDocument, ResolverRunOutput};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Built-in iOS Asset Catalog `.xcassets` generator (`plugin = "xcassets"`).
pub struct XcassetsGenerator;

impl Generator for XcassetsGenerator {
    fn name(&self) -> &'static str {
        "xcassets"
    }

    fn generate(&self, ctx: &GenerateContext<'_>) -> Result<Vec<GeneratedFile>, PluginError> {
        Ok(build_xcassets_files(ctx.target, ctx.resolved, &[]))
    }
}

/// Generates a multi-context `.xcassets` catalog combining default (`any`), `dark`
/// (`luminosity: dark`), and high-contrast (`contrast: high`) appearances per color set.
#[must_use]
pub(crate) fn multi_context_xcassets(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Vec<GeneratedFile> {
    let mut slices: Vec<Slice> = Vec::new();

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
            slices.push(Slice {
                assigned: run
                    .context_tokens
                    .get(&mod_name)
                    .cloned()
                    .unwrap_or_default(),
                axis: mod_name.clone(),
                context: ctx_name.clone(),
                tokens: filtered,
            });
        }
    }

    // Entries are written in context-name order (axes in resolver order within a name).
    slices.sort_by(|a, b| a.context.cmp(&b.context));
    build_xcassets_files(base_ctx.target, base_ctx.resolved, &slices)
}

/// One non-default context of one axis, with the target's tokens as resolved for it. Two
/// axes may each have a `dark`: they stay two slices, so each is checked for what it is.
struct Slice {
    axis: String,
    context: String,
    tokens: BTreeMap<TokenPath, ResolvedToken>,
    /// The tokens the context's own sources define, as opposed to inheriting them.
    assigned: BTreeSet<TokenPath>,
}

impl Slice {
    fn label(&self) -> String {
        format!("{}={}", self.axis, self.context)
    }
}

/// How diagnostics name the appearance a set of clauses selects.
fn appearance_place(clauses: &[Value]) -> &'static str {
    let has = |appearance: &str| clauses.iter().any(|c| c["appearance"] == appearance);
    match (has("luminosity"), has("contrast")) {
        (true, true) => "the dark, high-contrast appearance of its color set",
        (true, false) => "the dark appearance of its color set",
        _ => "the high-contrast appearance of its color set",
    }
}

/// A slice's appearance clauses and its color at a path.
type Colored<'a> = (&'a Slice, Vec<Value>, &'a ColorValue);

/// The slices that have an appearance and a color at `path`, each on its own: what one
/// axis's `dark` defines says nothing about another's.
fn colored_slices<'a>(slices: &'a [Slice], path: &TokenPath) -> Vec<Colored<'a>> {
    slices
        .iter()
        .filter_map(|slice| {
            let clauses = appearances_for_context(&slice.context);
            match slice.tokens.get(path).and_then(|t| t.typed.as_ref()) {
                Some(TypedValue::Color(color)) if !clauses.is_empty() => {
                    Some((slice, clauses, color))
                }
                _ => None,
            }
        })
        .collect()
}

/// One appearance of a color set: its clauses, the color written for it, and the contexts
/// that are written as it.
type Appearance<'a> = (Vec<Value>, &'a ColorValue, Vec<&'a Slice>);

/// The appearances of the color set at `path`, with the contexts written as each.
///
/// Two questions are kept apart. Which contexts must agree: a context takes part when its
/// color differs from the default, or when it supplies the token itself (the default color,
/// too: that is a statement about the appearance, unlike a context of some other axis that
/// merely inherits the default). The contexts of one appearance must agree, since a color
/// set has one color for it; one that does not is reported instead of written. Colors are
/// compared as the catalog writes them, so metadata the catalog does not carry (`hex`)
/// cannot make two equal colors disagree.
///
/// What is written, and where: an appearance is written when one of its contexts has a
/// value that is not the default's, with that context's color, at that context's place in
/// the order of contexts. A context that only restates the default neither adds an entry
/// nor moves one.
fn appearance_entries<'a>(
    path: &TokenPath,
    default_color: &ColorValue,
    colored: Vec<Colored<'a>>,
) -> Vec<Appearance<'a>> {
    struct Group<'a> {
        clauses: Vec<Value>,
        /// The first context's color, which the others must agree with.
        agreed: &'a ColorValue,
        /// The first context whose value is not the default's: its position and its color.
        differs: Option<(usize, &'a ColorValue)>,
        owners: Vec<&'a Slice>,
    }
    let mut groups: Vec<Group<'a>> = Vec::new();
    for (position, (slice, clauses, ctx_color)) in colored.into_iter().enumerate() {
        let differs = (ctx_color != default_color).then_some((position, ctx_color));
        if differs.is_none() && !slice.assigned.contains(path) {
            continue;
        }
        match groups.iter_mut().find(|group| group.clauses == clauses) {
            None => groups.push(Group {
                clauses,
                agreed: ctx_color,
                differs,
                owners: vec![slice],
            }),
            Some(group)
                if xcassets_color_object(group.agreed) == xcassets_color_object(ctx_color) =>
            {
                group.differs = group.differs.or(differs);
                group.owners.push(slice);
            }
            Some(group) => ledger::unplaced_because(
                path,
                &slice.label(),
                appearance_place(&clauses),
                ledger::UnplacedWhy::Contested(group.owners[0].label().into()),
            ),
        }
    }
    // An appearance whose contexts all have the default's value adds nothing to the set.
    let mut written: Vec<(usize, Appearance<'a>)> = groups
        .into_iter()
        .filter_map(|group| {
            let (position, color) = group.differs?;
            Some((position, (group.clauses, color, group.owners)))
        })
        .collect();
    written.sort_by_key(|(position, _)| *position);
    written.into_iter().map(|(_, entry)| entry).collect()
}

fn build_xcassets_files(
    target: &TargetConfig,
    base: &BTreeMap<TokenPath, ResolvedToken>,
    slices: &[Slice],
) -> Vec<GeneratedFile> {
    let root = &target.output;
    let mut files = vec![GeneratedFile {
        path: root.join("Contents.json"),
        contents: format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "info": {
                    "author": "kento",
                    "version": 1
                }
            }))
            .unwrap_or_default()
        ),
    }];

    let all_paths: BTreeSet<&TokenPath> = base
        .keys()
        .chain(slices.iter().flat_map(|slice| slice.tokens.keys()))
        .collect();

    for path in all_paths {
        let base_color = base.get(path).and_then(|t| match &t.typed {
            Some(TypedValue::Color(c)) => Some(c),
            _ => None,
        });
        let colored = colored_slices(slices, path);
        let Some(default_color) = base_color else {
            // An appearance overrides a color set's default color. Without one (the default
            // context lacks the token, or has it as something that is not a color) the
            // context's color has no color set to go in. A path that is a color nowhere is
            // not this format's to write.
            if let Some((slice, _, _)) = colored.first() {
                let needs = "default color for its color set";
                if base.contains_key(path) {
                    ledger::unplaced_because(
                        path,
                        &slice.label(),
                        needs,
                        ledger::UnplacedWhy::DefaultType("color"),
                    );
                } else {
                    ledger::unplaced(path, &slice.label(), needs);
                }
            }
            continue;
        };

        let mut color_entries = vec![json!({
            "color": xcassets_color_object(default_color),
            "idiom": "universal"
        })];

        let written = appearance_entries(path, default_color, colored);
        // Contexts that got an appearance entry of their own in this color set.
        let mut written_for: Vec<&str> = Vec::new();
        for (clauses, ctx_color, owners) in written {
            color_entries.push(json!({
                "appearances": clauses,
                "color": xcassets_color_object(ctx_color),
                "idiom": "universal"
            }));
            for owner in owners {
                if !written_for.contains(&owner.context.as_str()) {
                    written_for.push(&owner.context);
                }
            }
        }

        let colorset_name = xcassets_colorset_name(path, target);
        let payload = json!({
            "colors": color_entries,
            "info": {
                "author": "kento",
                "version": 1
            }
        });
        let colorset_path = root
            .join(format!("{colorset_name}.colorset"))
            .join("Contents.json");
        // The name lives in the folder path, and asset catalogs are case-insensitive. Each
        // catalog (one per split group) is its own namespace.
        ledger::in_file(&colorset_path, || {
            let emit = || {
                let catalog = root.file_name().map_or_else(
                    || root.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                Emit::new(
                    Scope::target(format!("asset catalog color sets of {catalog}"))
                        .rule(NameRule::CaseInsensitive),
                    &colorset_name,
                )
                .access(format!("Color(\"{colorset_name}\")"))
            };
            ledger::record(path, emit);
            // The same color set, also written for each appearance it carries.
            for ctx_name in written_for {
                ledger::record(path, || emit().context(ctx_name));
            }
        });
        files.push(GeneratedFile {
            path: colorset_path,
            contents: format!(
                "{}\n",
                serde_json::to_string_pretty(&payload).unwrap_or_default()
            ),
        });
    }

    files
}

fn appearances_for_context(ctx_name: &str) -> Vec<Value> {
    let lower = ctx_name.to_ascii_lowercase();
    let mut clauses = Vec::new();
    let is_dark =
        lower == "dark" || lower.contains("dark") || lower.ends_with("-night") || lower == "night";
    let is_high_contrast = lower.contains("high-contrast")
        || lower.contains("high_contrast")
        || lower == "hc"
        || lower.starts_with("hc-")
        || lower.ends_with("-hc")
        || lower.contains("-hc-");

    if is_dark {
        clauses.push(json!({
            "appearance": "luminosity",
            "value": "dark"
        }));
    }
    if is_high_contrast {
        clauses.push(json!({
            "appearance": "contrast",
            "value": "high"
        }));
    }
    clauses
}

fn xcassets_color_object(color: &ColorValue) -> Value {
    let alpha = format!("{:.4}", color.alpha.clamp(0.0, 1.0));
    if is_wide_gamut_color(color)
        && let Ok([r, g, b]) = to_display_p3(color)
    {
        return json!({
            "color-space": "display-p3",
            "components": {
                "alpha": alpha,
                "blue": format!("{:.4}", b.clamp(0.0, 1.0)),
                "green": format!("{:.4}", g.clamp(0.0, 1.0)),
                "red": format!("{:.4}", r.clamp(0.0, 1.0))
            }
        });
    }

    let [r, g, b] = color.to_srgb_gamut_mapped().unwrap_or([0.0, 0.0, 0.0]);
    json!({
        "color-space": "srgb",
        "components": {
            "alpha": alpha,
            "blue": format!("{:.4}", b.clamp(0.0, 1.0)),
            "green": format!("{:.4}", g.clamp(0.0, 1.0)),
            "red": format!("{:.4}", r.clamp(0.0, 1.0))
        }
    })
}

/// Converts a DTCG color into Display-P3 gamma-encoded RGB via `to_srgb()` -> linear sRGB -> XYZ D65 -> linear P3 -> P3 gamma.
fn to_display_p3(color: &ColorValue) -> Result<[f64; 3], kento_color::ColorError> {
    if color.color_space == kento_color::ColorSpace::DisplayP3 {
        color.validate()?;
        return Ok(color
            .components
            .map(kento_color::ColorComponent::as_f64_or_zero));
    }

    // `to_srgb()` preserves unbounded extended-range sRGB, so wide-gamut colors convert losslessly to Display P3.
    let [sr, sg, sb] = color.to_srgb()?;
    let lr = srgb_to_linear(sr);
    let lg = srgb_to_linear(sg);
    let lb = srgb_to_linear(sb);

    // Linear sRGB -> Linear Display P3 (CSS Color 4 exact matrix product: XYZ_to_P3 * sRGB_to_XYZ)
    let pr = 0.822_462_0 * lr + 0.177_538_0 * lg;
    let pg = 0.033_194_2 * lr + 0.966_805_8 * lg;
    let pb = 0.017_082_6 * lr + 0.072_397_4 * lg + 0.910_520_0 * lb;

    Ok([linear_to_srgb(pr), linear_to_srgb(pg), linear_to_srgb(pb)])
}

fn srgb_to_linear(c: f64) -> f64 {
    let sign = c.signum();
    let abs = c.abs();
    if abs <= 0.04045 {
        c / 12.92
    } else {
        sign * ((abs + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    let sign = c.signum();
    let abs = c.abs();
    if abs <= 0.003_130_8 {
        12.92 * c
    } else {
        sign * (1.055 * abs.powf(1.0 / 2.4) - 0.055)
    }
}

fn xcassets_colorset_name(path: &TokenPath, target: &TargetConfig) -> String {
    let raw = filter::transform_token_path_str(path, target);
    let trimmed = raw.strip_prefix("color.").unwrap_or(&raw);
    let mut out = String::new();
    let mut cap_next = true;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            if cap_next {
                out.push(ch.to_ascii_uppercase());
            } else {
                out.push(ch);
            }
            cap_next = false;
        } else {
            cap_next = true;
        }
    }
    if out.is_empty() {
        "TokenColor".to_owned()
    } else {
        out
    }
}

/// Generates a multi-context `.xcassets` catalog combining default (`any`), `dark`
/// (`luminosity: dark`), and high-contrast (`contrast: high`) appearances per color set.
///
/// # Errors
/// [`CompileError::ContextResolution`](crate::CompileError::ContextResolution) when a modifier
/// context fails to resolve: the output would silently lack it.
pub fn generate_multi_context_xcassets(
    base_ctx: &GenerateContext<'_>,
    doc: &ResolverDocument,
    base_contexts: &BTreeMap<String, String>,
    resolve: impl Fn(&BTreeMap<String, String>) -> ResolverRunOutput,
) -> Result<Vec<GeneratedFile>, crate::CompileError> {
    crate::require_contexts(base_contexts, resolve, |resolve| {
        multi_context_xcassets(base_ctx, doc, base_contexts, resolve)
    })
}
