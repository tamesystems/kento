//! Line heights of an imported Tokens Studio document that depend on other tokens.
//!
//! Tokens Studio represents standalone `lineHeights` tokens as either percentages (`"150%"`,
//! upgraded directly to DTCG `number: 1.5` during import) or fixed pixel lengths (`24` /
//! `"24px"`, upgraded honestly to DTCG `dimension: { value: 24, unit: "px" }`).
//!
//! In strict W3C DTCG 2025.10, `typography.lineHeight` must be a unitless `number`
//! multiplier. A typography whose `lineHeight` is a reference to a `dimension` token (or
//! inline pixels beside a referenced `fontSize`) can only be converted to a static multiple
//! once every set is merged in context order:
//!
//! - Where every context that uses a declaration agrees on one multiple, that multiple is
//!   written on the declaration so strict `kento check` passes out of the box.
//! - Where contexts disagree on two `dimension` values (e.g., `24px / 16px = 1.5` in light
//!   and `20px / 16px = 1.25` in dark), the live alias (`"{lh}"`) is left intact and import
//!   warns: strict `kento check` reports `K202` (never silently `2400%`), while lenient mode
//!   (`strict = false`) resolves the pixel ratio dynamically per theme with the alias intact.
//! - Where a plain `number` collides with a `dimension` across themes (where leaving the
//!   reference untouched would silently compile as a huge multiple in the `number` theme),
//!   the declaration is written as `"{lh}px"` so strict `kento check` catches it in every theme.
//!
//! References to ordinary `number` tokens (including converted percentage `lineHeights`) are
//! already DTCG multiples and stay untouched aliases with zero context merges.

use crate::tokens_studio_values::{NativeHeight, dimension_parts, native_height, parse_percentage};
use kento_core::token::parse_inline_ref;
use kento_core::{TokenGraph, TokenPath, TokenType, TokenValue};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Where a token is: the file of its document, and its keys from the root.
pub(crate) type Place = (String, Vec<String>);

/// One resolver context: its optional theme name and ordered document file paths.
pub(crate) type ContextSources = (Option<String>, Vec<String>);

/// The one `$extensions` key of a token in a private copy: the index of its candidate use.
const MARK: &str = "org.kento.import.mark";

/// The token `value` refers to as a whole, as the parser reads one: `{a.b}`, or a `$ref`
/// pointer to a token or to its `$value`.
fn reference_of(value: &Value) -> Option<TokenPath> {
    match parse_inline_ref(value)? {
        Ok(reference) => Some(reference.target().clone()),
        Err(_) => None,
    }
}

/// Parses a DTCG dimension object `{ "value": N, "unit": "..." }`.
fn dimension_object(value: &Value) -> Option<(f64, &str)> {
    let obj = value.as_object()?;
    let unit = obj.get("unit")?.as_str()?;
    let number = obj.get("value")?.as_f64()?;
    number.is_finite().then_some((number, unit))
}

/// What a declaration's line height resolves to in one context.
#[derive(Clone, Debug, PartialEq)]
enum Height {
    /// Leave the declaration as written.
    AsWritten,
    Multiple(f64),
}

impl Height {
    fn value(&self, written: &Value) -> Value {
        match self {
            Self::AsWritten => written.clone(),
            Self::Multiple(multiple) => json!(multiple),
        }
    }
}

/// Why a line height came to its [`Height`] in one context (used for warnings).
#[derive(Clone, Debug, PartialEq)]
enum Why {
    /// Dimension divided by matching-unit font size, or a percentage.
    Converted,
    /// The reference resolves to an ordinary number (already a DTCG multiple).
    Already,
    /// The reference leads to no token, or forms a cycle.
    Unresolved,
    /// Not a readable dimension or percentage.
    Unreadable,
    /// A dimension length with no matching positive font size to divide by.
    Size(f64, String, SizeFault),
}

/// What prevented dividing a dimension line height by its font size.
#[derive(Clone, Debug, PartialEq)]
enum SizeFault {
    Missing,
    Unresolved(String),
    Incompatible(String),
}

/// The line height of a typography in one context, and why.
#[derive(Clone, Debug, PartialEq)]
struct Outcome {
    height: Height,
    why: Why,
}

impl Outcome {
    fn new(height: Height, why: Why) -> Self {
        Self { height, why }
    }

    fn told(&self) -> String {
        let unknown = |reason: String| format!("multiple cannot be determined ({reason})");
        match (&self.height, &self.why) {
            (Height::Multiple(multiple), Why::Already) => {
                format!("{multiple} (a number that is a multiple already)")
            }
            (Height::Multiple(multiple), _) => format!("{multiple}"),
            (_, Why::Already) => "not a dimension line height".to_owned(),
            (_, Why::Unresolved) => unknown("the line height reference does not resolve".into()),
            (_, Why::Size(val, unit, SizeFault::Missing)) => {
                unknown(format!("{val}{unit} with no font size"))
            }
            (_, Why::Size(val, unit, SizeFault::Unresolved(size))) => unknown(format!(
                "{val}{unit}, and font size {size} does not resolve"
            )),
            (_, Why::Size(val, unit, SizeFault::Incompatible(size))) => unknown(format!(
                "{val}{unit}, and font size {size} is not a positive {unit} size"
            )),
            (_, Why::Unreadable | Why::Converted) => {
                unknown("the line height is not a dimension or percentage".into())
            }
        }
    }
}

/// A value formatted for warning text: text verbatim, a dimension as `1rem`, else JSON.
fn shown(value: &Value) -> String {
    if let Some((number, unit)) = dimension_object(value) {
        return format!("{number}{unit}");
    }
    value
        .as_str()
        .map_or_else(|| value.to_string(), ToOwned::to_owned)
}

/// What settling the line heights came to.
#[derive(Default)]
pub(crate) struct Settled {
    /// Distinct source lists merged and parsed (asserted by unit tests).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) contexts: usize,
    /// One for each declaration whose themes disagree on a single multiple.
    pub(crate) warnings: Vec<String>,
}

/// Whether `key` of a group is a token or child group (`$root` is a token).
fn is_child(key: &str) -> bool {
    key == "$root" || !key.starts_with('$')
}

/// Settles every typography line height in `documents` that references a `dimension` token
/// (or writes inline pixels beside a referenced `fontSize`), across `context_sources`.
pub(crate) fn settle(
    documents: &mut BTreeMap<String, Value>,
    context_sources: &[ContextSources],
) -> Settled {
    let Some((uses, kept)) = candidates(documents) else {
        return Settled::default();
    };
    let marks = Marks::new(&uses, kept);
    let contexts = contexts_read(documents, &marks, context_sources, &uses);
    let mut heights: Vec<Vec<Found<'_, '_>>> = vec![Vec::new(); uses.len()];
    for context in &contexts {
        for (index, at, outcome) in &context.found {
            heights[*index].push((context, at, outcome));
        }
    }
    let mut warnings = Vec::new();
    for ((file, path), found) in uses.iter().zip(&heights) {
        let Some((_, _, first)) = found.first() else {
            continue;
        };
        let written = documents
            .get(file)
            .and_then(|document| token_at(document, path))
            .and_then(|token| token.pointer("/$value/lineHeight"))
            .cloned();
        let Some(written) = written else {
            continue;
        };
        // Where no context resolves a dimension behind the reference, leave it untouched.
        if found
            .iter()
            .all(|(_, _, outcome)| matches!(outcome.why, Why::Already | Why::Unresolved))
        {
            continue;
        }
        let agree = found
            .iter()
            .all(|(_, _, outcome)| outcome.height == first.height);
        let line_height = if agree {
            first.height.value(&written)
        } else {
            // If every disagreeing theme resolves a dimension, leaving the alias intact
            // fails strict `kento check` (K202) and works dynamically in lenient mode.
            // Only when a plain `number` theme would silently accept a huge multiple do we
            // qualify the reference with `px` so strict `kento check` flags every theme.
            let has_plain_number = found
                .iter()
                .any(|(_, _, outcome)| matches!(outcome.why, Why::Already));
            let left = if has_plain_number {
                match reference_of(&written) {
                    Some(target) => Value::String(format!("{{{target}}}px")),
                    None => written.clone(),
                }
            } else {
                written.clone()
            };
            warnings.push(disagreement(
                file,
                path,
                &written,
                &left,
                found,
                !has_plain_number,
            ));
            left
        };
        if let Some(fields) = documents
            .get_mut(file)
            .and_then(|document| token_at_mut(document, path))
            .and_then(|token| token.get_mut("$value"))
            .and_then(Value::as_object_mut)
        {
            fields.insert("lineHeight".to_owned(), line_height);
        }
    }
    Settled {
        contexts: contexts.len(),
        warnings,
    }
}

fn disagreement(
    file: &str,
    path: &[String],
    written: &Value,
    left: &Value,
    found: &[Found<'_, '_>],
    lenient_capable: bool,
) -> String {
    let token = path.join(".");
    let mut told: Vec<(String, Vec<String>)> = Vec::new();
    for (context, at, outcome) in found {
        let outcome = outcome.told();
        for theme in &context.themes {
            let mut place = theme.unwrap_or("the document").to_owned();
            if **at != token {
                place = format!("{place} (as {at})");
            }
            match told.iter_mut().find(|(known, _)| *known == outcome) {
                Some((_, places)) => places.push(place),
                None => told.push((outcome.clone(), vec![place])),
            }
        }
    }
    let told: Vec<String> = told
        .into_iter()
        .map(|(outcome, places)| format!("{outcome} in {}", places.join(", ")))
        .collect();
    let (written, left) = (shown(written), shown(left));
    let now = if written == left {
        format!("It is left as written ({left})")
    } else {
        format!("It is written as the reference in pixels ({left})")
    };
    let hint = if lenient_capable {
        "Give each theme its own typography, use percentage lineHeights (e.g. `150%`), \
         or set `strict = false` under `[validation]` to resolve pixel line heights per theme"
    } else {
        "Give each theme its own typography, or write the multiple by hand"
    };
    format!(
        "typography '{token}' ({file}): line height {written} was not converted, because the \
         themes that share this declaration do not come to one multiple of the font size: \
         {}. {now}, which is not a strict DTCG line height, so strict `kento check` reports the \
         typography (K202, or first an unresolved reference). {hint}",
        told.join("; ")
    )
}

/// Finds candidate typography declarations and the set of dotted paths reachable from them.
/// Returns `None` when no typography depends on a dimension line height or referenced font size.
fn candidates(
    documents: &BTreeMap<String, Value>,
) -> Option<(Vec<Place>, Option<HashSet<String>>)> {
    let mut uses: Vec<Place> = Vec::new();
    for (file, document) in documents {
        find_uses(document, &mut Vec::new(), file, &mut uses);
    }
    if uses.is_empty() {
        return None;
    }
    let reach = Reach::new(documents);
    let field = |(file, path): &Place, name: &str| {
        token_at(&documents[file], path)
            .and_then(|token| token.get("$value"))
            .and_then(|fields| fields.get(name))
            .and_then(reference_of)
            .map(|target| target.as_str().to_owned())
    };
    // Keep inline pixel heights beside a referenced font size, plus references that can reach
    // a dimension token/group.
    let mut leads: HashMap<String, bool> = HashMap::new();
    uses.retain(|place| {
        field(place, "lineHeight").is_none_or(|target| {
            let entry = leads.entry(target);
            let target = entry.key().clone();
            *entry.or_insert_with(|| reach.dimension_from(&target))
        })
    });
    if uses.is_empty() {
        return None;
    }
    let starts = uses.iter().flat_map(|place| {
        let size_target = token_at(&documents[&place.0], &place.1)
            .and_then(|token| token.get("$value"))
            .and_then(|fields| fields.get("fontSize"))
            .and_then(|value| {
                reference_of(value)
                    .or_else(|| kento_parser::parse_property_ref(value).map(|(target, _)| target))
                    .map(|target| target.as_str().to_owned())
            });
        [field(place, "lineHeight"), size_target]
            .into_iter()
            .flatten()
            .chain([place.1.join(".")])
    });
    let kept = reach.kept(starts);
    Some((uses, kept))
}

fn find_uses(node: &Value, path: &mut Vec<String>, file: &str, uses: &mut Vec<Place>) {
    let Some(object) = node.as_object() else {
        return;
    };
    if let Some(value) = object.get("$value") {
        let typed_otherwise = object
            .get("$type")
            .is_some_and(|token_type| token_type != "typography");
        let depends = !typed_otherwise
            && value.as_object().is_some_and(|fields| {
                let height = fields.get("lineHeight");
                let size_is_reference = fields.get("fontSize").is_some_and(|v| {
                    reference_of(v).is_some() || kento_parser::parse_property_ref(v).is_some()
                });
                height.and_then(reference_of).is_some()
                    || (size_is_reference
                        && matches!(
                            height
                                .filter(|height| height.is_string())
                                .and_then(native_height),
                            Some(NativeHeight::Pixels(_))
                        ))
            });
        if depends {
            uses.push((file.to_owned(), path.clone()));
        }
        return;
    }
    for (key, child) in object {
        if is_child(key) {
            path.push(key.clone());
            find_uses(child, path, file, uses);
            path.pop();
        }
    }
}

/// Conservative cross-document reachability graph used only to prune unrelated tokens before
/// merging and parsing contexts.
struct Reach {
    next: HashMap<String, Vec<String>>,
    dimensions: HashSet<String>,
    dimension_groups: HashSet<String>,
    /// A document has `$extends` or a non-token `$ref`, so pruning is disabled.
    any: bool,
}

impl Reach {
    fn new(documents: &BTreeMap<String, Value>) -> Self {
        let mut reach = Self {
            next: HashMap::new(),
            dimensions: HashSet::new(),
            dimension_groups: HashSet::new(),
            any: false,
        };
        for document in documents.values() {
            reach.read(document, &mut String::new());
        }
        reach
    }

    fn read(&mut self, node: &Value, path: &mut String) {
        let Some(object) = node.as_object() else {
            return;
        };
        if object.contains_key("$extends") || object.contains_key("$ref") {
            self.any = true;
        }
        let is_dim_type = object.get("$type").and_then(Value::as_str) == Some("dimension");
        if let Some(value) = object.get("$value") {
            if is_dim_type || dimension_object(value).is_some() {
                self.dimensions.insert(path.clone());
            }
            if let Some(target) = reference_of(value) {
                self.next
                    .entry(path.clone())
                    .or_default()
                    .push(target.as_str().to_owned());
            } else if value.get("$ref").is_some()
                || value
                    .get("fontSize")
                    .and_then(kento_parser::parse_property_ref)
                    .is_some()
            {
                self.any = true;
            }
            return;
        }
        if is_dim_type {
            if path.is_empty() {
                self.any = true;
            } else {
                self.dimension_groups.insert(path.clone());
            }
        }
        for (key, child) in object {
            if is_child(key) {
                let length = path.len();
                if length > 0 {
                    path.push('.');
                }
                path.push_str(key);
                self.read(child, path);
                path.truncate(length);
            }
        }
    }

    fn from(&self, starts: impl IntoIterator<Item = String>) -> HashSet<String> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut ahead: Vec<String> = starts.into_iter().collect();
        while let Some(path) = ahead.pop() {
            if !seen.contains(&path) {
                ahead.extend(self.next.get(&path).into_iter().flatten().cloned());
                seen.insert(path);
            }
        }
        seen
    }

    fn dimension_from(&self, target: &str) -> bool {
        self.any
            || self.from([target.to_owned()]).iter().any(|path| {
                self.dimensions.contains(path)
                    || path
                        .match_indices('.')
                        .any(|(at, _)| self.dimension_groups.contains(&path[..at]))
            })
    }

    fn kept(&self, starts: impl IntoIterator<Item = String>) -> Option<HashSet<String>> {
        if self.any {
            return None;
        }
        let mut kept = self.from(starts);
        let above: Vec<String> = kept
            .iter()
            .flat_map(|path| path.match_indices('.').map(|(at, _)| path[..at].to_owned()))
            .collect();
        kept.extend(above);
        Some(kept)
    }
}

/// Marks candidate typography declarations on private document copies without touching input
/// `$extensions` or rewriting any `$type`.
struct Marks {
    uses: HashMap<Place, u64>,
    kept: Option<HashSet<String>>,
}

impl Marks {
    fn new(uses: &[Place], kept: Option<HashSet<String>>) -> Self {
        Self {
            uses: uses
                .iter()
                .enumerate()
                .map(|(index, place)| (place.clone(), index as u64))
                .collect(),
            kept,
        }
    }

    fn use_of(extensions: &BTreeMap<String, Value>) -> Option<usize> {
        usize::try_from(extensions.get(MARK)?.as_u64()?).ok()
    }

    fn copy(&self, file: &str, document: &Value) -> Value {
        let mut place = (file.to_owned(), Vec::new());
        self.copy_of(document, &mut place, &mut String::new())
            .unwrap_or_else(|| Value::Object(Map::new()))
    }

    fn copy_of(&self, node: &Value, place: &mut Place, dotted: &mut String) -> Option<Value> {
        let Some(object) = node.as_object() else {
            return Some(node.clone());
        };
        let is_token = object.contains_key("$value");
        if is_token
            && self
                .kept
                .as_ref()
                .is_some_and(|kept| !kept.contains(dotted.as_str()))
        {
            return None;
        }
        let mut copy = Map::new();
        for (key, child) in object {
            if key == "$extensions" || key == "$description" {
                continue;
            }
            if is_token || !is_child(key) {
                copy.insert(key.clone(), child.clone());
                continue;
            }
            let length = dotted.len();
            if length > 0 {
                dotted.push('.');
            }
            dotted.push_str(key);
            place.1.push(key.clone());
            if let Some(child) = self.copy_of(child, place, dotted) {
                copy.insert(key.clone(), child);
            }
            place.1.pop();
            dotted.truncate(length);
        }
        if is_token && let Some(number) = self.uses.get(place) {
            copy.insert("$extensions".to_owned(), json!({ MARK: number }));
        }
        Some(Value::Object(copy))
    }
}

/// Evaluates candidate line heights in one merged context graph.
struct Context<'g> {
    graph: &'g TokenGraph,
    ends: HashMap<TokenPath, Option<(Option<TokenType>, &'g Value)>>,
}

impl<'g> Context<'g> {
    /// Follows an alias chain to its leaf value and effective `$type` (nearest explicit or
    /// inherited type wins, matching `kento-resolver`).
    fn end_of(&mut self, target: TokenPath) -> Option<(Option<TokenType>, &'g Value)> {
        let mut path = target;
        let mut chain: Vec<(TokenPath, Option<TokenType>)> = Vec::new();
        let mut rest = loop {
            if let Some(known) = self.ends.get(&path) {
                break *known;
            }
            if chain.iter().any(|(passed, _)| *passed == path) {
                break None;
            }
            let Some(token) = self.graph.get(&path) else {
                break None;
            };
            chain.push((path, token.token_type));
            match &token.value {
                TokenValue::Alias(next) => path = next.clone(),
                TokenValue::Raw(value) => break Some((None, value)),
            }
        };
        for (link, own) in chain.into_iter().rev() {
            if let Some((ty, value)) = rest {
                rest = Some((own.or(ty), value));
            }
            self.ends.insert(link, rest);
        }
        rest
    }

    /// Follows whole-token references and property pointers (`#/base/$value/fontSize`) to
    /// the concrete font-size value, matching `kento-resolver`.
    fn resolve_size(&self, mut current: &'g Value) -> Option<&'g Value> {
        const MAX_DEPTH: usize = 256;
        let mut visiting: HashSet<(TokenPath, String)> = HashSet::new();
        let mut alias_target: Option<TokenPath> = None;
        for _ in 0..=MAX_DEPTH {
            if let Some(target) = alias_target.take().or_else(|| reference_of(current)) {
                if !visiting.insert((target.clone(), String::new())) {
                    return None;
                }
                match &self.graph.get(&target)?.value {
                    TokenValue::Alias(next) => alias_target = Some(next.clone()),
                    TokenValue::Raw(raw) => current = raw,
                }
            } else if let Some((target, pointer)) = kento_parser::parse_property_ref(current) {
                if !visiting.insert((target.clone(), pointer.clone())) {
                    return None;
                }
                let TokenValue::Raw(raw) = &self.graph.get(&target)?.value else {
                    return None;
                };
                current = raw.pointer(&pointer)?;
            } else {
                return Some(current);
            }
        }
        None
    }

    fn height(&mut self, fields: &'g Map<String, Value>) -> Outcome {
        let Some(written) = fields.get("lineHeight") else {
            return Outcome::new(Height::AsWritten, Why::Unreadable);
        };
        let (lh_val, lh_unit) = if let Some(target) = reference_of(written) {
            match self.end_of(target) {
                None => return Outcome::new(Height::AsWritten, Why::Unresolved),
                Some((ty, value)) => {
                    let is_dimension =
                        ty == Some(TokenType::Dimension) || dimension_object(value).is_some();
                    if !is_dimension {
                        let height = value.as_f64().map_or(Height::AsWritten, Height::Multiple);
                        return Outcome::new(height, Why::Already);
                    }
                    if let Some(multiple) = parse_percentage(value) {
                        return Outcome::new(Height::Multiple(multiple), Why::Converted);
                    }
                    let Some((val, unit)) = dimension_parts(value) else {
                        return Outcome::new(Height::AsWritten, Why::Unreadable);
                    };
                    (val, unit.to_owned())
                }
            }
        } else {
            match native_height(written) {
                Some(NativeHeight::Pixels(pixels)) => (pixels, "px".to_owned()),
                _ => return Outcome::new(Height::AsWritten, Why::Unreadable),
            }
        };

        let size = match fields.get("fontSize") {
            None => Err(SizeFault::Missing),
            Some(font_size) => {
                let resolved = if reference_of(font_size).is_some()
                    || kento_parser::parse_property_ref(font_size).is_some()
                {
                    self.resolve_size(font_size)
                        .ok_or_else(|| SizeFault::Unresolved(shown(font_size)))
                } else {
                    Ok(font_size)
                };
                resolved.and_then(|value| {
                    dimension_parts(value)
                        .filter(|&(v, unit)| unit == lh_unit && v > 0.0)
                        .map(|(v, _)| v)
                        .ok_or_else(|| SizeFault::Incompatible(shown(value)))
                })
            }
        };
        match size {
            Ok(fs_val) => Outcome::new(Height::Multiple(lh_val / fs_val), Why::Converted),
            Err(fault) => Outcome::new(Height::AsWritten, Why::Size(lh_val, lh_unit, fault)),
        }
    }
}

struct Read<'t> {
    themes: Vec<Option<&'t str>>,
    found: Vec<(usize, String, Outcome)>,
}

type Found<'r, 't> = (&'r Read<'t>, &'r String, &'r Outcome);

#[derive(Default)]
struct Copies<'d> {
    shared: HashSet<&'d str>,
    made: HashMap<&'d str, Value>,
}

fn contexts_read<'t>(
    documents: &BTreeMap<String, Value>,
    marks: &Marks,
    context_sources: &'t [ContextSources],
    uses: &[Place],
) -> Vec<Read<'t>> {
    let files: HashSet<&str> = uses.iter().map(|(file, _)| file.as_str()).collect();
    let mut lists: Vec<(Vec<&str>, Vec<Option<&str>>)> = Vec::new();
    let mut known: HashMap<Vec<&str>, usize> = HashMap::new();
    for (theme, sources) in context_sources {
        let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
        if !sources.iter().any(|file| files.contains(file)) {
            continue;
        }
        let theme = theme.as_deref();
        if let Some(index) = known.get(&sources) {
            lists[*index].1.push(theme);
        } else {
            known.insert(sources.clone(), lists.len());
            lists.push((sources, vec![theme]));
        }
    }
    let mut times: HashMap<&str, usize> = HashMap::new();
    for (sources, _) in &lists {
        for file in sources {
            if let Some((file, _)) = documents.get_key_value(*file) {
                *times.entry(file.as_str()).or_default() += 1;
            }
        }
    }
    let mut copies = Copies {
        shared: times
            .into_iter()
            .filter_map(|(file, times)| (times > 1).then_some(file))
            .collect(),
        made: HashMap::new(),
    };
    lists
        .into_iter()
        .map(|(sources, themes)| Read {
            themes,
            found: read_context(documents, &sources, marks, &mut copies),
        })
        .collect()
}

fn read_context<'d>(
    documents: &'d BTreeMap<String, Value>,
    sources: &[&str],
    marks: &Marks,
    copies: &mut Copies<'d>,
) -> Vec<(usize, String, Outcome)> {
    let mut merged: Option<Value> = None;
    for (file, document) in sources
        .iter()
        .filter_map(|file| documents.get_key_value(*file))
    {
        let own;
        let copy = if copies.shared.contains(file.as_str()) {
            &*copies
                .made
                .entry(file.as_str())
                .or_insert_with(|| marks.copy(file, document))
        } else if merged.is_none() {
            merged = Some(marks.copy(file, document));
            continue;
        } else {
            own = marks.copy(file, document);
            &own
        };
        let base = merged.get_or_insert_with(|| Value::Object(Map::new()));
        kento_parser::merge_token_documents(base, copy);
    }
    let mut merged = merged.unwrap_or_else(|| Value::Object(Map::new()));
    let mut graph = TokenGraph::new();
    kento_parser::parse_value_into(&mut merged, None, &mut graph, &mut Vec::new());
    heights_in(&graph)
}

fn heights_in(graph: &TokenGraph) -> Vec<(usize, String, Outcome)> {
    let mut here = Context {
        graph,
        ends: HashMap::new(),
    };
    let mut found = Vec::new();
    for (path, token) in graph.iter() {
        if token.token_type == Some(TokenType::Typography)
            && let Some(index) = Marks::use_of(&token.extensions)
            && let TokenValue::Raw(Value::Object(fields)) = &token.value
        {
            found.push((index, path.as_str().to_owned(), here.height(fields)));
        }
    }
    found
}

fn token_at<'d>(document: &'d Value, path: &[String]) -> Option<&'d Value> {
    path.iter()
        .try_fold(document, |node, key| node.get(key.as_str()))
}

fn token_at_mut<'d>(document: &'d mut Value, path: &[String]) -> Option<&'d mut Value> {
    path.iter()
        .try_fold(document, |node, key| node.get_mut(key.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn themed(themes: &[(&str, &[&str])]) -> Vec<ContextSources> {
        themes
            .iter()
            .map(|(theme, files)| {
                (
                    Some((*theme).to_owned()),
                    files.iter().map(|file| (*file).to_owned()).collect(),
                )
            })
            .collect()
    }

    fn body(line_height: &str) -> Value {
        json!({ "$type": "typography", "$value": {
            "fontFamily": "Inter", "fontSize": { "value": 16, "unit": "px" },
            "fontWeight": 400, "lineHeight": line_height
        } })
    }

    fn dim_px(pixels: u32) -> Value {
        json!({ "$type": "dimension", "$value": { "value": pixels, "unit": "px" } })
    }

    fn place(file: &str, path: &[&str]) -> Place {
        (
            file.to_owned(),
            path.iter().map(|key| (*key).to_owned()).collect(),
        )
    }

    #[test]
    fn contexts_are_read_only_when_needed_and_once_for_each_list_of_sources() {
        let forty: Vec<(String, &[&str])> = (0..40)
            .map(|n| (format!("t{n}"), &["a.json"][..]))
            .collect();
        let forty: Vec<(&str, &[&str])> = forty
            .iter()
            .map(|(name, files)| (name.as_str(), *files))
            .collect();

        // No typography depending on a reference: 0 contexts merged.
        let plain = json!({
            "lh": dim_px(24),
            "n": { "$type": "number", "$value": 1.5 },
            "body": { "$type": "typography", "$value": { "fontSize": { "value": 16, "unit": "px" }, "lineHeight": 1.5 } }
        });
        let mut documents = BTreeMap::from([("a.json".to_owned(), plain.clone())]);
        let contexts = themed(&forty);
        let settled = settle(&mut documents, &contexts);
        assert_eq!(settled.contexts, 0);
        assert_eq!(documents["a.json"], plain);

        // Reference to a number (e.g., converted 150% lineHeight): 0 contexts merged.
        let alias = json!({ "n": { "$type": "number", "$value": 1.5 }, "body": body("{n}") });
        let mut documents = BTreeMap::from([("a.json".to_owned(), alias.clone())]);
        let settled = settle(&mut documents, &contexts);
        assert_eq!(settled.contexts, 0);
        assert_eq!(documents["a.json"], alias);

        // Forty themes over one list of sources: one merge.
        let used = json!({ "lh": dim_px(24), "body": body("{lh}") });
        let mut documents = BTreeMap::from([("a.json".to_owned(), used)]);
        let settled = settle(&mut documents, &contexts);
        assert_eq!(settled.contexts, 1);
        assert_eq!(settled.warnings.len(), 0);
        assert_eq!(
            documents["a.json"]["body"]["$value"]["lineHeight"],
            json!(1.5)
        );

        // Disagreement between two dimension values preserves the live alias `{lh}`.
        let shared = json!({ "lh": dim_px(24), "body": body("{lh}") });
        let mut documents = BTreeMap::from([
            ("a.json".to_owned(), shared.clone()),
            ("b.json".to_owned(), json!({ "lh": dim_px(20) })),
        ]);
        let contexts = themed(&[
            ("one", &["a.json", "b.json"]),
            ("two", &["b.json", "a.json"]),
            ("three", &["a.json", "b.json"]),
            ("four", &["b.json", "a.json"]),
            ("five", &["b.json"]),
        ]);
        let settled = settle(&mut documents, &contexts);
        assert_eq!(settled.contexts, 2);
        assert_eq!(documents["a.json"], shared);
        assert_eq!(settled.warnings.len(), 1, "{:?}", settled.warnings);
        let warning = &settled.warnings[0];
        assert!(warning.contains("'body' (a.json)"), "{warning}");
        assert!(
            warning.contains("1.25 in one, three; 1.5 in two, four"),
            "{warning}"
        );
    }

    #[test]
    fn a_reference_that_reaches_no_dimension_reads_no_context() {
        let common = json!({
            "body": { "$type": "typography", "$value": { "lineHeight": "{multiple}" } },
            "multiple": { "$type": "number", "$value": "{factor}" },
            "factor": { "$type": "number", "$value": 1.5 }
        });
        let mut documents = BTreeMap::from([("common".to_owned(), common.clone())]);
        let names: Vec<String> = (0..40).map(|n| format!("t{n}")).collect();
        let lists: Vec<[&str; 2]> = names.iter().map(|name| ["common", name]).collect();
        let themes: Vec<(&str, &[&str])> = names
            .iter()
            .zip(&lists)
            .map(|(name, list)| (name.as_str(), &list[..]))
            .collect();
        for name in &names {
            documents.insert(name.clone(), json!({ "unused": dim_px(24) }));
        }
        let contexts = themed(&themes);
        let settled = settle(&mut documents, &contexts);
        assert_eq!(settled.contexts, 0);
        assert_eq!(documents["common"], common);

        // One theme redirects the chain to its dimension token.
        documents.insert(
            "t7".to_owned(),
            json!({ "unused": dim_px(24), "factor": { "$value": "{unused}" } }),
        );
        let settled = settle(&mut documents, &contexts);
        assert_eq!(settled.contexts, 40);
        assert_eq!(settled.warnings.len(), 1);

        // `$extends` disables pruning and lets the parser expand it.
        let mut documents = BTreeMap::from([(
            "common".to_owned(),
            json!({ "base": { "lh": dim_px(24) }, "alt": { "$extends": "{base}" },
                    "body": body("{alt.lh}") }),
        )]);
        let contexts = themed(&[("one", &["common"])]);
        let settled = settle(&mut documents, &contexts);
        assert_eq!(settled.contexts, 1);
        assert_eq!(
            documents["common"]["body"]["$value"]["lineHeight"],
            json!(1.5)
        );
    }

    #[test]
    fn a_copy_has_only_the_marks_given_here() {
        let forged = json!({ MARK: 0, "other": true });
        let document = json!({
            "$extensions": forged,
            "lh": { "$type": "dimension", "$value": { "value": 24, "unit": "px" }, "$extensions": forged },
            "fake": { "$type": "number", "$value": 30, "$extensions": forged },
            "body": body("{fake}")
        });
        let uses = vec![place("a.json", &["body"])];
        let marks = Marks::new(&uses, None);
        let copy = marks.copy("a.json", &document);
        assert_eq!(copy.get("$extensions"), None);
        assert_eq!(
            copy["lh"],
            json!({ "$type": "dimension", "$value": { "value": 24, "unit": "px" } })
        );
        assert_eq!(copy["fake"], json!({ "$type": "number", "$value": 30 }));
        assert_eq!(copy["body"]["$extensions"], json!({ MARK: 0 }));

        let mut documents = BTreeMap::from([("a.json".to_owned(), document.clone())]);
        let contexts = themed(&[("one", &["a.json"])]);
        let settled = settle(&mut documents, &contexts);
        assert_eq!(settled.contexts, 0);
        assert_eq!(documents["a.json"], document);
        let documents = BTreeMap::from([("a.json".to_owned(), document)]);
        let found = read_context(&documents, &["a.json"], &marks, &mut Copies::default());
        let multiple = Outcome::new(Height::Multiple(30.0), Why::Already);
        assert_eq!(found, [(0, "body".to_owned(), multiple)]);
    }

    #[test]
    fn a_context_without_the_tokens_out_of_reach_reads_the_same() {
        let number = |n: f64| json!({ "$type": "number", "$value": n });
        let alias = |to: &str| json!({ "$value": format!("{{{to}}}") });
        let untyped = |line_height: &str| json!({ "$value": body(line_height)["$value"] });
        let documents = BTreeMap::from([
            (
                "a".to_owned(),
                json!({
                    "lh": dim_px(24), "size": { "$type": "dimension", "$value": { "value": 16, "unit": "px" } },
                    "body": body("{lh}"),
                    "text": { "$type": "typography", "body": untyped("{heights.tight}") },
                    "sized": { "$type": "typography", "$value": { "fontSize": "{size}", "lineHeight": "24px" } },
                    "heights": { "tight": alias("lh"), "loose": dim_px(32) },
                    "plain": number(1.0), "group": { "plain": number(2.0), "deep": { "plain": number(3.0) } }
                }),
            ),
            (
                "b".to_owned(),
                json!({
                    "heights": number(9.0), "plain": { "inner": number(4.0) },
                    "sized": number(5.0), "group": { "deep": number(6.0) },
                    "size": { "$type": "dimension", "$value": { "value": 20, "unit": "px" } }
                }),
            ),
            (
                "c".to_owned(),
                json!({
                    "lh": { "inner": dim_px(30) }, "body": { "inner": number(7.0) },
                    "text": { "body": untyped("{lh.inner}"), "other": number(8.0) },
                    "heights": { "tight": alias("plain") }
                }),
            ),
            (
                "d".to_owned(),
                json!({ "heights": { "loose": alias("group.deep.plain") }, "text": number(1.0) }),
            ),
        ]);
        let (uses, kept) = candidates(&documents).unwrap();
        assert_eq!(uses.len(), 4);
        let kept = kept.expect("no document has `$extends`");
        assert!(kept.contains("heights") && kept.contains("lh.inner") && kept.contains("plain"));
        assert!(!kept.contains("group.plain") && !kept.contains("heights.loose"));
        let pruned = Marks::new(&uses, Some(kept));
        let whole = Marks::new(&uses, None);
        let files = ["a", "b", "c", "d"];
        let mut lists: Vec<Vec<&str>> = Vec::new();
        for first in files {
            lists.push(vec![first]);
            for second in files {
                lists.push(vec![first, second]);
                for third in files {
                    lists.push(vec![first, second, third]);
                    for fourth in files {
                        lists.push(vec![first, second, third, fourth]);
                    }
                }
            }
        }
        let mut converted = 0;
        for list in lists {
            let with_all = read_context(&documents, &list, &whole, &mut Copies::default());
            let without = read_context(&documents, &list, &pruned, &mut Copies::default());
            assert_eq!(without, with_all, "{list:?}");
            converted += with_all
                .iter()
                .filter(|(_, _, outcome)| outcome.why == Why::Converted)
                .count();
        }
        assert!(converted > 100, "{converted}");
    }

    #[test]
    fn every_list_of_five_of_six_documents_reads_the_same_without_the_tokens_out_of_reach() {
        let documents = BTreeMap::from([
            (
                "a".to_owned(),
                json!({ "text": { "$type": "typography", "noise": { "$value": 9 } },
                        "h": { "$type": "number", "other": { "$value": "{out}" } },
                        "out": { "$value": 0 } }),
            ),
            (
                "b".to_owned(),
                json!({ "text": { "$root": { "$value": { "lineHeight": "{h.$root}", "fontSize": "{s}" } } },
                        "h": { "$root": { "$value": "{hop}" } }, "dead": { "$value": "{s}" } }),
            ),
            (
                "c".to_owned(),
                json!({ "hop": { "$value": { "$ref": "#/end/$value" } },
                        "s": { "$value": "{size.$root}" }, "unused": { "$value": 42 } }),
            ),
            (
                "d".to_owned(),
                json!({ "end": dim_px(24),
                        "size": { "$root": { "$type": "dimension", "$value": { "value": 16, "unit": "px" } } } }),
            ),
            (
                "e".to_owned(),
                json!({ "h": { "$value": 1 }, "text": { "$value": 2 }, "size": { "$value": 0 },
                        "hop": { "$value": "{out}" } }),
            ),
            (
                "f".to_owned(),
                json!({ "text": { "$type": "number" }, "h": { "$root": { "$value": "{end}" } },
                        "s": { "$value": 20 }, "out": { "$value": "{h.$root}" } }),
            ),
        ]);
        let (uses, kept) = candidates(&documents).unwrap();
        assert!(!kept.as_ref().unwrap().contains("dead"));
        let pruned = Marks::new(&uses, kept);
        let whole = Marks::new(&uses, None);
        let files = ["a", "b", "c", "d", "e", "f"];
        let mut converted = 0;
        for mut number in 0..7776 {
            let list: Vec<&str> = (0..5)
                .map(|_| {
                    let file = files[number % 6];
                    number /= 6;
                    file
                })
                .collect();
            let with_all = read_context(&documents, &list, &whole, &mut Copies::default());
            let without = read_context(&documents, &list, &pruned, &mut Copies::default());
            assert_eq!(without, with_all, "{list:?}");
            if with_all
                .iter()
                .any(|(_, _, outcome)| outcome.why == Why::Converted)
            {
                converted += 1;
            }
        }
        assert!(converted > 300, "{converted}");
    }

    #[test]
    fn the_type_of_a_group_makes_its_untyped_tokens_dimension_in_the_context() {
        let typed = |group_type: &str| json!({ "heights": { "$type": group_type } });
        let documents = BTreeMap::from([
            (
                "use".to_owned(),
                json!({ "body": body("{heights.tight}"), "heights": { "tight": { "$value": 24 } } }),
            ),
            ("dim".to_owned(), typed("dimension")),
            ("plain".to_owned(), typed("number")),
            (
                "own".to_owned(),
                json!({ "heights": { "tight": { "$type": "number", "$value": 24 } } }),
            ),
            (
                "nested".to_owned(),
                json!({ "$type": "color", "heights": { "$type": "dimension" } }),
            ),
        ]);
        let (uses, kept) = candidates(&documents).unwrap();
        let marks = Marks::new(&uses, kept);
        let read = |list: &[&str]| {
            let found = read_context(&documents, list, &marks, &mut Copies::default());
            assert_eq!(found.len(), 1, "{list:?}");
            found[0].2.clone()
        };
        let pixels = Outcome::new(Height::Multiple(1.5), Why::Converted);
        let multiple = Outcome::new(Height::Multiple(24.0), Why::Already);
        assert_eq!(read(&["use", "dim"]), pixels);
        assert_eq!(read(&["dim", "use"]), pixels);
        assert_eq!(read(&["use", "plain"]), multiple);
        assert_eq!(read(&["use", "dim", "plain"]), multiple);
        assert_eq!(read(&["use", "plain", "dim"]), pixels);
        assert_eq!(read(&["use", "dim", "own"]), multiple);
        assert_eq!(read(&["use", "nested"]), pixels);
    }
}
