//! Line heights of an imported Tokens Studio document that depend on other tokens.
//!
//! Tokens Studio reads a line height as pixels unless it says percent, and a `lineHeights`
//! token the same way. DTCG reads a number as a multiple of the font size. A typography
//! that writes both its line height and its font size in place is converted where it is
//! read ([`crate::tokens_studio_values`]). One that refers to another token for either
//! cannot be: what the reference comes to depends on which sets are enabled, and the same
//! 24 pixels is 1.5 times a 16px font and 1.2 times a 20px one.
//!
//! So those are settled here, once every set has been read into a token document and the
//! resolver document says which of them each theme takes, in which order. A context is
//! read the way a build reads it: its documents merged by the parser's own merge, and the
//! result parsed by the parser into a token graph, so that group `$extends`, a `$type`
//! that a group of another set supplies, and what is and is not a token path are the
//! parser's answers and not a second opinion. In that graph, for every typography that
//! comes from a candidate declaration, the line height is worked out from what its
//! references come to.
//!
//! Where every context that uses a declaration comes to the same line height, that is
//! written in the declaration. Where they differ, nothing is converted and nothing is
//! generated: one declaration cannot hold two multiples. Its line height is written as
//! the reference in pixels (`"{lh}px"`), which is what Tokens Studio means by it and is
//! not a DTCG line height, so `kento check` reports the token in every theme; and the
//! import warns, naming the token, the themes and what each comes to, or why it comes to
//! nothing.
//!
//! Nothing is guessed. A reference that leads nowhere, or round in a circle, is left as it
//! is (and `kento check` reports it); pixels with no pixel font size to divide by are
//! written as text (`"24px"`), which is reported too. A reference to a token that is not
//! a `lineHeights` token is a multiple already, and stays a reference.
//!
//! Whether a token is a `lineHeights` token is a matter of its type in the context, and a
//! type may come from a group, of the same set or another, or from the group a group
//! extends; and one theme's set may say `lineHeights` where another's says `number`. So it
//! is asked of the merged graph too. The import writes `number` for `lineHeights`, since
//! that is the DTCG type; the caller keeps the places, tokens and groups, where a set
//! says `lineHeights`, and a private copy has a stand-in type there ([`NATIVE`]) that the
//! parser inherits and overrides like any type. The import also writes on every token the
//! type it has from a group of its own set; a copy leaves those out, so that the type is
//! still the group's to give, and another set's to replace.
//!
//! A reference is only rewritten where pixels are behind it in some context. Where every
//! context comes to an ordinary number, or to nothing, the declaration is left alone,
//! whatever `lineHeights` tokens a set that no theme enables may have at the same path.
//!
//! A reference is whatever the parser reads as a reference to a whole token: `{lh}`, or a
//! `$ref` pointer to the token or its `$value` ([`reference_of`]). A pointer into a
//! value is left to the build.
//!
//! The cost is that of the line heights there are to settle. The documents are walked
//! once for candidates: a line height that is a reference, or pixels beside a font size
//! that is one. A reference counts only if following references, through any set, can
//! reach a `lineHeights` token at all. With no candidate left nothing is copied, merged
//! or parsed. Otherwise only the lists of sources that have a candidate's file are read,
//! and each distinct list once however many themes have it; and what is merged and parsed
//! of a document is the tokens a candidate's references can come to and whatever any
//! document has at the same places, with every group. The other tokens are left out: no
//! reference followed here can reach them, and they decide nothing about the ones kept
//! (see [`Reach::kept`]). A document with a group `$extends` is taken whole.
//!
//! The documents are only ever read, and written where a line height is settled. To know,
//! in a merged graph, which declaration a typography came from, the merge is made of
//! private copies whose tokens carry no `$extensions` but a number this module puts
//! there; nothing a document says about itself is read for this, or changed.

use crate::tokens_studio_values::{NativeHeight, font_size_px, native_height};
use kento_core::token::parse_inline_ref;
use kento_core::{TokenGraph, TokenPath, TokenType, TokenValue};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Where a token is: the file of its document, and its keys from the root.
pub(crate) type Place = (String, Vec<String>);

/// The one `$extensions` key of a token in a private copy: the number of its use.
const MARK: &str = "org.kento.import.mark";

/// The type a private copy has where the import wrote `number` for `lineHeights`. It is a
/// DTCG type, so the parser hands it down from a group and lets a nearer type replace it
/// exactly as it does `number`; and no other token of a copy has it, since every other
/// DTCG type but `typography` is written as `number` there ([`Marks::copy`]). Only the
/// type of a token is read from a copy's graph, never a value by its type.
const NATIVE: TokenType = TokenType::Duration;

/// The token `value` refers to as a whole, as the parser reads one: `{a.b}`, or a `$ref`
/// pointer to a token or to its `$value`. A pointer into a value (`#/a/$value/x`) is not
/// one, and neither is text with a reference in it.
fn reference_of(value: &Value) -> Option<TokenPath> {
    match parse_inline_ref(value)? {
        Ok(reference) => Some(reference.target().clone()),
        Err(_) => None,
    }
}

/// A `$ref` JSON Pointer into a property of another token's `$value`, such as
/// `{ "$ref": "#/base/$value/fontSize" }`.
fn property_ref_of(value: &Value) -> Option<(TokenPath, String)> {
    let obj = value.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    let reference = obj.get("$ref")?.as_str()?;
    let pointer = reference.strip_prefix('#')?;
    if !pointer.starts_with('/') || !kento_parser::is_valid_json_pointer(pointer) {
        return None;
    }
    let (token, property) = reference.split_once("/$value/")?;
    if token == "#" {
        return None;
    }
    let target = TokenPath::from_json_pointer(token).ok()?;
    Some((target, format!("/{property}")))
}

/// What a declaration's line height is in one context: what the contexts have to agree
/// on.
#[derive(Clone, Debug, PartialEq)]
enum Height {
    /// As the declaration is written.
    AsWritten,
    Multiple(f64),
    /// Pixels from a reference, with no pixel font size to divide by.
    Pixels(f64),
}

impl Height {
    /// The value to write for this height; `written` is what the declaration has.
    fn value(&self, written: &Value) -> Value {
        match self {
            Self::AsWritten => written.clone(),
            Self::Multiple(multiple) => json!(multiple),
            Self::Pixels(pixels) => Value::String(format!("{pixels}px")),
        }
    }
}

/// Why a line height is what it is in one context: what a warning says of it.
#[derive(Clone, Debug, PartialEq)]
enum Why {
    /// Pixels over a pixel font size, or a percentage.
    Converted,
    /// The reference comes to a token that is not a `lineHeights` token: a multiple
    /// already.
    Already,
    /// The reference leads to no token, or round in a circle.
    Unresolved,
    /// Not pixels and not a percentage.
    Unreadable,
    /// So many pixels, and no pixel font size to divide them by.
    Size(f64, SizeFault),
}

/// What is wrong with a font size that pixels cannot be divided by.
#[derive(Clone, Debug, PartialEq)]
enum SizeFault {
    Missing,
    /// A reference, as text, that leads to no token.
    Unresolved(String),
    /// A value, as text, that is not pixels, or not more than none.
    NotPixels(String),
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

    /// How a warning names it.
    fn told(&self) -> String {
        let unknown = |reason: String| format!("multiple cannot be determined ({reason})");
        match (&self.height, &self.why) {
            (Height::Multiple(multiple), Why::Already) => {
                format!("{multiple} (a number that is a multiple already)")
            }
            (Height::Multiple(multiple), _) => format!("{multiple}"),
            (_, Why::Already) => "not a `lineHeights` value".to_owned(),
            (_, Why::Unresolved) => unknown("the line height reference does not resolve".into()),
            (_, Why::Size(pixels, SizeFault::Missing)) => {
                unknown(format!("{pixels}px with no font size"))
            }
            (_, Why::Size(pixels, SizeFault::Unresolved(size))) => {
                unknown(format!("{pixels}px, and font size {size} does not resolve"))
            }
            (_, Why::Size(pixels, SizeFault::NotPixels(size))) => unknown(format!(
                "{pixels}px, and font size {size} is not a positive pixel size"
            )),
            (_, Why::Unreadable | Why::Converted) => {
                unknown("the line height is not pixels or a percentage".into())
            }
        }
    }
}

/// A value as a warning shows it: text as it is, a dimension as `1rem`, anything else as
/// JSON.
fn shown(value: &Value) -> String {
    if let (Some(number), Some(unit)) = (
        value.get("value").and_then(Value::as_f64),
        value.get("unit").and_then(Value::as_str),
    ) {
        return format!("{number}{unit}");
    }
    value
        .as_str()
        .map_or_else(|| value.to_string(), ToOwned::to_owned)
}

/// What settling the line heights came to.
#[derive(Default)]
pub(crate) struct Settled {
    /// How many contexts were merged and parsed: none when no line height can depend on a
    /// `lineHeights` token or a referenced font size, and otherwise one for each distinct
    /// list of sources that has such a declaration. (Read by the tests, which hold the
    /// pass to that.)
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) contexts: usize,
    /// One for each declaration that could not be converted because themes disagree.
    pub(crate) warnings: Vec<String>,
}

/// Whether `key` of a group is a token or a group (`$root` is a token).
fn is_child(key: &str) -> bool {
    key == "$root" || !key.starts_with('$')
}

/// Settles every line height of `documents` (token documents by file path) that depends on
/// a reference. `natives` are the places among them, tokens and groups, where the set
/// itself says the Tokens Studio type `lineHeights`; `inherited` are the tokens whose
/// `$type` the set does not say, and the import wrote from a group above them in the same
/// set; `resolver` is the resolver document that names those files; `themes` are the
/// contexts of its `theme` modifier, the default first, or empty when it has none.
pub(crate) fn settle(
    documents: &mut BTreeMap<String, Value>,
    natives: &BTreeSet<Place>,
    inherited: impl FnOnce(Option<&HashSet<String>>) -> HashSet<Place>,
    resolver: &Value,
    themes: &[String],
) -> Settled {
    let Some((uses, kept)) = candidates(documents, natives) else {
        return Settled::default();
    };
    let inherited = inherited(kept.as_ref());
    let marks = Marks::new(natives, &uses, kept).without_types_at(inherited);
    let contexts = contexts_read(documents, &marks, resolver, themes, &uses);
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
        // Where no context has Tokens Studio's pixels behind the reference, there is
        // nothing to convert: a reference to a number is a multiple, the same or another
        // in each theme, and one that does not resolve is the check's to report.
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
            // The reference, in pixels: what it means, and not a DTCG line height.
            let left = match reference_of(&written) {
                Some(target) => Value::String(format!("{{{target}}}px")),
                None => written.clone(),
            };
            warnings.push(disagreement(file, path, &written, &left, found));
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

/// The warning for a declaration whose contexts come to different line heights. `written`
/// is the line height the input has and `left` the one the import writes.
fn disagreement(
    file: &str,
    path: &[String],
    written: &Value,
    left: &Value,
    found: &[Found<'_, '_>],
) -> String {
    let token = path.join(".");
    // Each outcome once, in the order it is first met, with everything that has it.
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
    format!(
        "typography '{token}' ({file}): line height {written} was not converted, because the \
         themes that share this declaration do not come to one multiple of the font size: \
         {}. {now}, which is not a DTCG line height, so `kento check` reports the typography \
         in every theme (K202, or first a reference of it that does not resolve). Give each \
         theme its own typography, or write the multiple by hand",
        told.join("; ")
    )
}

/// The declarations whose line height has to be read in the merged contexts, and the
/// places whose tokens that takes (`None` for every place). `None` when there is no such
/// declaration.
fn candidates(
    documents: &BTreeMap<String, Value>,
    natives: &BTreeSet<Place>,
) -> Option<(Vec<Place>, Option<HashSet<String>>)> {
    let mut uses: Vec<Place> = Vec::new();
    for (file, document) in documents {
        // Without a `lineHeights` token no reference is to one.
        let references = !natives.is_empty();
        find_uses(document, &mut Vec::new(), file, references, &mut uses);
    }
    if uses.is_empty() {
        return None;
    }
    let reach = Reach::new(documents, natives);
    let field = |(file, path): &Place, name: &str| {
        token_at(&documents[file], path)
            .and_then(|token| token.get("$value"))
            .and_then(|fields| fields.get(name))
            .and_then(reference_of)
            .map(|target| target.as_str().to_owned())
    };
    // Pixels beside a referenced font size stay; a reference has to lead somewhere.
    let mut leads: HashMap<String, bool> = HashMap::new();
    uses.retain(|place| {
        field(place, "lineHeight").is_none_or(|target| {
            let leads = leads.entry(target);
            let target = leads.key().clone();
            *leads.or_insert_with(|| reach.native_from(&target))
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
                    .or_else(|| property_ref_of(value).map(|(target, _)| target))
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

/// Lists every token of `node` that could be a typography whose line height depends on a
/// reference: one that is a reference (looked for only with `references`), or pixels
/// beside a font size that is one. A token that says it is of another type is not one; a
/// token that says nothing may get its type from a group of any set, which only the merged
/// context can tell.
fn find_uses(
    node: &Value,
    path: &mut Vec<String>,
    file: &str,
    references: bool,
    uses: &mut Vec<Place>,
) {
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
                let size_is_reference = fields
                    .get("fontSize")
                    .is_some_and(|v| reference_of(v).is_some() || property_ref_of(v).is_some());
                (references && height.and_then(reference_of).is_some())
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
            find_uses(child, path, file, references, uses);
            path.pop();
        }
    }
}

/// Which tokens a reference could come to in some context: every reference from one token
/// to another that any document has, whichever sets a theme enables. It errs on the side
/// of more, and only ever saves work: what a reference does come to is read in the merged
/// context.
struct Reach {
    /// The targets of the tokens at a dotted path whose whole value is a reference, as the
    /// parser reads one.
    next: HashMap<String, Vec<String>>,
    /// The dotted paths of the tokens some document types as `lineHeights`.
    natives: HashSet<String>,
    /// The dotted paths of the groups some document types as `lineHeights`: a token
    /// beneath one, in any document, may have the type from it.
    native_groups: HashSet<String>,
    /// A document has a group `$extends`, or a `$ref` that is not to a token, which this
    /// does not follow: then every reference may come to anything.
    any: bool,
}

impl Reach {
    fn new(documents: &BTreeMap<String, Value>, natives: &BTreeSet<Place>) -> Self {
        let mut reach = Self {
            next: HashMap::new(),
            natives: HashSet::new(),
            native_groups: HashSet::new(),
            any: false,
        };
        for (file, path) in natives {
            let node = documents
                .get(file)
                .and_then(|document| token_at(document, path));
            if node.is_some_and(|node| node.get("$value").is_some()) {
                reach.natives.insert(path.join("."));
            } else if path.is_empty() {
                // A whole set typed `lineHeights`: any token may be one.
                reach.any = true;
            } else {
                reach.native_groups.insert(path.join("."));
            }
        }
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
        if let Some(value) = object.get("$value") {
            if let Some(target) = reference_of(value) {
                let target = target.as_str().to_owned();
                self.next.entry(path.clone()).or_default().push(target);
            } else if value.get("$ref").is_some()
                || value.get("fontSize").and_then(property_ref_of).is_some()
            {
                self.any = true;
            }
            return;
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

    /// Every path that following references from `starts` can pass, `starts` included.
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

    /// Whether following references from `target` can pass a `lineHeights` token: one
    /// typed so itself, or one beneath a group typed so.
    fn native_from(&self, target: &str) -> bool {
        self.any
            || self.from([target.to_owned()]).iter().any(|path| {
                self.natives.contains(path)
                    || path
                        .match_indices('.')
                        .any(|(at, _)| self.native_groups.contains(&path[..at]))
            })
    }

    /// The places whose tokens have to be in a merged context for the references from
    /// `starts` to come to what they come to with every token there: the paths those
    /// references can pass, and every path above one of them. `None` is every place.
    ///
    /// Leaving out the token at any other place changes nothing at these. Merging puts a
    /// later source's token or group in place of an earlier one's token, and joins two
    /// groups; so what is at a place depends on what the sources have at that place and
    /// above it, and never on what a group has beside or beneath. Every group is kept,
    /// with its own keys, so a place that is kept has above it what it had; and a token
    /// left out has nothing kept beneath it in any source, or it would be a path above a
    /// kept one, and kept.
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

/// The files a context takes its tokens from, in the order the resolver merges them:
/// `resolutionOrder`, with each set's sources and, for the `theme` modifier, the sources
/// of `theme`'s context. (This reads the resolver document the import itself writes: sets
/// and one modifier, every source a file.)
fn sources_of<'r>(resolver: &'r Value, theme: Option<&str>) -> Vec<&'r str> {
    let mut files = Vec::new();
    let order = resolver.get("resolutionOrder").and_then(Value::as_array);
    for entry in order.into_iter().flatten() {
        let Some(pointer) = entry.get("$ref").and_then(Value::as_str) else {
            continue;
        };
        let sources = if pointer == "#/modifiers/theme" {
            theme.and_then(|theme| {
                resolver
                    .pointer("/modifiers/theme/contexts")
                    .and_then(|contexts| contexts.get(theme))
            })
        } else {
            pointer
                .strip_prefix('#')
                .and_then(|pointer| resolver.pointer(pointer))
                .and_then(|set| set.get("sources"))
        };
        let sources = sources.and_then(Value::as_array);
        files.extend(
            sources
                .into_iter()
                .flatten()
                .filter_map(|source| source.get("$ref").and_then(Value::as_str)),
        );
    }
    files
}

/// What a private copy says of its tokens that the document does not.
struct Marks {
    /// The number of each use, by the place of its declaration.
    uses: HashMap<Place, u64>,
    /// The places typed `lineHeights`.
    natives: HashSet<Place>,
    /// The tokens whose `$type` is not their own ([`Marks::without_types_at`]).
    inherited: HashSet<Place>,
    /// The dotted paths whose tokens a copy has ([`Reach::kept`]); `None` for all.
    kept: Option<HashSet<String>>,
}

impl Marks {
    fn new(natives: &BTreeSet<Place>, uses: &[Place], kept: Option<HashSet<String>>) -> Self {
        Self {
            uses: uses
                .iter()
                .enumerate()
                .map(|(index, place)| (place.clone(), index as u64))
                .collect(),
            natives: natives.iter().cloned().collect(),
            inherited: HashSet::new(),
            kept,
        }
    }

    /// Leaves the `$type` out of the copies of the tokens at `inherited`: the ones the
    /// import wrote from a group above the token in the same set. The group has the type
    /// in the copy too, so the token still gets it from there, unless a later set gives
    /// the group another, which is then the token's, as it is in Tokens Studio. A token
    /// that says its type itself keeps it against any group. `typography` is kept in
    /// any case: whether a declaration is a typography is what the imported document,
    /// which has the type on the token, says to every build.
    fn without_types_at(mut self, inherited: HashSet<Place>) -> Self {
        self.inherited = inherited;
        self
    }

    /// The use a parsed token is the declaration of, wherever a merge or a group's
    /// `$extends` has put it.
    fn use_of(extensions: &BTreeMap<String, Value>) -> Option<usize> {
        usize::try_from(extensions.get(MARK)?.as_u64()?).ok()
    }

    /// The `$type` a copy has at `place` for the document's `written` one: [`NATIVE`]
    /// where it stands for `lineHeights`, `typography` as it is, and `number` for every
    /// other DTCG type, so that a type is still a type, replacing what a group above
    /// gives, and none is mistaken for [`NATIVE`]. A type the parser does not know is
    /// left as it is, to be passed over as the parser passes it over.
    fn type_at(&self, place: &Place, written: &Value) -> Value {
        if self.natives.contains(place) {
            return json!(NATIVE.as_dtcg_str());
        }
        match written.as_str().and_then(TokenType::from_dtcg_str) {
            Some(TokenType::Typography) | None => written.clone(),
            Some(_) => json!("number"),
        }
    }

    /// A copy of the document `file` for merging: its groups and the tokens that are kept,
    /// each without its `$extensions` (and its description, which nothing here reads),
    /// with its type as [`Marks::type_at`] has it, and the uses with their number as
    /// their only extension.
    fn copy(&self, file: &str, document: &Value) -> Value {
        let mut place = (file.to_owned(), Vec::new());
        self.copy_of(document, &mut place, &mut String::new())
            .unwrap_or_else(|| Value::Object(Map::new()))
    }

    /// The copy of the token or group at `place`, whose path is `dotted`; `None` for a
    /// token that is left out.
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
            if key == "$type" {
                let own = !is_token || child == "typography" || !self.inherited.contains(place);
                if own {
                    copy.insert(key.clone(), self.type_at(place, child));
                }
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

/// The tokens of one context, as the parser has them.
struct Context<'g> {
    graph: &'g TokenGraph,
    /// Where each chain of references that has been followed ends.
    ends: HashMap<TokenPath, Option<(bool, &'g Value)>>,
}

impl<'g> Context<'g> {
    /// The value at the end of the chain of references that starts at `target`, and
    /// whether a token on the way is a `lineHeights` token. `None` when the chain leads
    /// to no token or comes back on itself.
    fn end_of(&mut self, target: TokenPath) -> Option<(bool, &'g Value)> {
        let mut path = target;
        // The tokens passed on the way, and what is known of the rest of the chain.
        let mut chain: Vec<(TokenPath, bool)> = Vec::new();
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
            chain.push((path, token.token_type == Some(NATIVE)));
            match &token.value {
                TokenValue::Alias(next) => path = next.clone(),
                TokenValue::Raw(value) => break Some((false, value)),
            }
        };
        // From the end back: each token's chain is native if it is, or the rest is.
        for (link, own) in chain.into_iter().rev() {
            if let Some((native, value)) = rest {
                rest = Some((native || own, value));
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
        for _ in 0..=MAX_DEPTH {
            if let Some(target) = reference_of(current) {
                let key = (target.clone(), String::new());
                if !visiting.insert(key) {
                    return None;
                }
                let token = self.graph.get(&target)?;
                match &token.value {
                    TokenValue::Alias(next) => {
                        let mut path = next.clone();
                        loop {
                            let key = (path.clone(), String::new());
                            if !visiting.insert(key) || visiting.len() > MAX_DEPTH {
                                return None;
                            }
                            let token = self.graph.get(&path)?;
                            match &token.value {
                                TokenValue::Alias(next) => path = next.clone(),
                                TokenValue::Raw(raw) => {
                                    current = raw;
                                    break;
                                }
                            }
                        }
                    }
                    TokenValue::Raw(raw) => current = raw,
                }
            } else if let Some((target, pointer)) = property_ref_of(current) {
                let key = (target.clone(), pointer.clone());
                if !visiting.insert(key) {
                    return None;
                }
                let token = self.graph.get(&target)?;
                let TokenValue::Raw(raw) = &token.value else {
                    return None;
                };
                current = raw.pointer(&pointer)?;
            } else {
                return Some(current);
            }
        }
        None
    }

    /// The line height of a typography value here.
    fn height(&mut self, fields: &'g Map<String, Value>) -> Outcome {
        let Some(written) = fields.get("lineHeight") else {
            return Outcome::new(Height::AsWritten, Why::Unreadable);
        };
        let reference = reference_of(written);
        let pixels = if let Some(target) = reference.clone() {
            match self.end_of(target) {
                None => return Outcome::new(Height::AsWritten, Why::Unresolved),
                // Not Tokens Studio's pixels: a number here is the multiple it says.
                Some((false, value)) => {
                    let height = value.as_f64().map_or(Height::AsWritten, Height::Multiple);
                    return Outcome::new(height, Why::Already);
                }
                Some((true, value)) => match native_height(value) {
                    Some(NativeHeight::Multiple(multiple)) => {
                        return Outcome::new(Height::Multiple(multiple), Why::Converted);
                    }
                    Some(NativeHeight::Pixels(pixels)) => pixels,
                    None => return Outcome::new(Height::AsWritten, Why::Unreadable),
                },
            }
        } else {
            match native_height(written) {
                Some(NativeHeight::Pixels(pixels)) => pixels,
                _ => return Outcome::new(Height::AsWritten, Why::Unreadable),
            }
        };
        let size = match fields.get("fontSize") {
            None => Err(SizeFault::Missing),
            Some(font_size) => {
                if reference_of(font_size).is_some() || property_ref_of(font_size).is_some() {
                    match self.resolve_size(font_size) {
                        Some(value) => font_size_px(Some(value))
                            .ok_or_else(|| SizeFault::NotPixels(shown(value))),
                        None => Err(SizeFault::Unresolved(shown(font_size))),
                    }
                } else {
                    font_size_px(Some(font_size))
                        .ok_or_else(|| SizeFault::NotPixels(shown(font_size)))
                }
            }
        };
        match size {
            Ok(size) => Outcome::new(Height::Multiple(pixels / size), Why::Converted),
            Err(fault) => {
                // Text that is in the file already says as much as pixels would.
                let height = if reference.is_some() {
                    Height::Pixels(pixels)
                } else {
                    Height::AsWritten
                };
                Outcome::new(height, Why::Size(pixels, fault))
            }
        }
    }
}

/// The line heights of the contexts that have one list of sources.
struct Read<'t> {
    /// The themes with that list; `None` is the one context of a document without themes.
    themes: Vec<Option<&'t str>>,
    /// For each typography that comes from the declaration of a use: the use, the path of
    /// the typography (the declaration's own, or that of a group that extends its group),
    /// and its line height.
    found: Vec<(usize, String, Outcome)>,
}

/// The line height of a use in the contexts of one list of sources, and where it is.
type Found<'r, 't> = (&'r Read<'t>, &'r String, &'r Outcome);

/// The copies of the documents that contexts are merged from.
#[derive(Default)]
struct Copies<'d> {
    /// The files that more than one list of sources has: their copies are kept. Any other
    /// copy is made where it is needed and not again.
    shared: HashSet<&'d str>,
    made: HashMap<&'d str, Value>,
}

/// The line heights of every context that has a file of a use, in the order of `themes`.
/// Contexts with the same sources in the same order are merged and parsed once.
fn contexts_read<'t>(
    documents: &BTreeMap<String, Value>,
    marks: &Marks,
    resolver: &Value,
    themes: &'t [String],
    uses: &[Place],
) -> Vec<Read<'t>> {
    let files: HashSet<&str> = uses.iter().map(|(file, _)| file.as_str()).collect();
    let contexts: Vec<Option<&str>> = if themes.is_empty() {
        vec![None]
    } else {
        themes.iter().map(|theme| Some(theme.as_str())).collect()
    };
    let mut lists: Vec<(Vec<&str>, Vec<Option<&str>>)> = Vec::new();
    let mut known: HashMap<Vec<&str>, usize> = HashMap::new();
    for theme in contexts {
        let sources = sources_of(resolver, theme);
        if !sources.iter().any(|file| files.contains(file)) {
            continue;
        }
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

/// Merges and parses the context that has `sources`, and gives the line heights of its
/// typographies ([`heights_in`]).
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
            // The first of the list, and of no other list: the copy is the start.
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
    // What is wrong with the documents is for `kento check` to say.
    kento_parser::parse_value_into(&mut merged, None, &mut graph, &mut Vec::new());
    heights_in(&graph)
}

/// The line height of every typography of `graph` that comes from the declaration of a
/// use: the use, where it is, and the height.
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

    fn themed(themes: &[(&str, &[&str])]) -> (Value, Vec<String>) {
        let contexts: Map<String, Value> = themes
            .iter()
            .map(|(theme, files)| {
                let sources: Vec<Value> =
                    files.iter().map(|file| json!({ "$ref": file })).collect();
                ((*theme).to_owned(), Value::Array(sources))
            })
            .collect();
        let resolver = json!({
            "version": "2025.10",
            "modifiers": { "theme": { "contexts": contexts } },
            "resolutionOrder": [{ "$ref": "#/modifiers/theme" }]
        });
        let names = themes
            .iter()
            .map(|(theme, _)| (*theme).to_owned())
            .collect();
        (resolver, names)
    }

    fn body(line_height: &str) -> Value {
        json!({ "$type": "typography", "$value": {
            "fontFamily": "Inter", "fontSize": { "value": 16, "unit": "px" },
            "fontWeight": 400, "lineHeight": line_height
        } })
    }

    fn native(pixels: u32) -> Value {
        json!({ "$type": "number", "$value": pixels })
    }

    fn place(file: &str, path: &[&str]) -> Place {
        (
            file.to_owned(),
            path.iter().map(|key| (*key).to_owned()).collect(),
        )
    }

    /// How many contexts are merged and parsed is how much the pass costs: none where no
    /// line height depends on a reference, and one for each distinct list of sources
    /// otherwise.
    #[test]
    fn contexts_are_read_only_when_needed_and_once_for_each_list_of_sources() {
        let lh = place("a.json", &["lh"]);
        let forty: Vec<(String, &[&str])> = (0..40)
            .map(|n| (format!("t{n}"), &["a.json"][..]))
            .collect();
        let forty: Vec<(&str, &[&str])> = forty
            .iter()
            .map(|(name, files)| (name.as_str(), *files))
            .collect();

        // No typography that depends on a reference: nothing is merged or changed, with or
        // without `lineHeights` tokens about.
        let plain = json!({ "lh": native(24), "n": { "$type": "number", "$value": 1.5 }, "body": {
            "$type": "typography", "$value": { "fontSize": { "value": 16, "unit": "px" }, "lineHeight": 1.5 }
        } });
        for natives in [BTreeSet::new(), BTreeSet::from([lh.clone()])] {
            let mut documents = BTreeMap::from([("a.json".to_owned(), plain.clone())]);
            let (resolver, themes) = themed(&forty);
            let settled = settle(
                &mut documents,
                &natives,
                |_| HashSet::new(),
                &resolver,
                &themes,
            );
            assert_eq!(settled.contexts, 0);
            assert_eq!(documents["a.json"], plain);
        }
        // A reference to a number, in a document with no `lineHeights` token at all: a
        // multiple, and nothing to settle.
        let alias = json!({ "n": { "$type": "number", "$value": 1.5 }, "body": body("{n}") });
        let mut documents = BTreeMap::from([("a.json".to_owned(), alias.clone())]);
        let (resolver, themes) = themed(&forty);
        let settled = settle(
            &mut documents,
            &BTreeSet::new(),
            |_| HashSet::new(),
            &resolver,
            &themes,
        );
        assert_eq!(settled.contexts, 0);
        assert_eq!(documents["a.json"], alias);

        // Forty themes over one list of sources: one merge.
        let used = json!({ "lh": native(24), "body": body("{lh}") });
        let mut documents = BTreeMap::from([("a.json".to_owned(), used)]);
        let natives = BTreeSet::from([lh.clone()]);
        let (resolver, themes) = themed(&forty);
        let settled = settle(
            &mut documents,
            &natives,
            |_| HashSet::new(),
            &resolver,
            &themes,
        );
        assert_eq!(settled.contexts, 1);
        assert_eq!(settled.warnings.len(), 0);
        assert_eq!(
            documents["a.json"]["body"]["$value"]["lineHeight"],
            json!(1.5)
        );

        // Five themes over two lists that have the typography (the order of a list is part
        // of it) and one that does not: two merges.
        let shared = json!({ "lh": native(24), "body": body("{lh}") });
        let mut documents = BTreeMap::from([
            ("a.json".to_owned(), shared.clone()),
            ("b.json".to_owned(), json!({ "lh": native(20) })),
        ]);
        let natives = BTreeSet::from([lh, place("b.json", &["lh"])]);
        let (resolver, themes) = themed(&[
            ("one", &["a.json", "b.json"]),
            ("two", &["b.json", "a.json"]),
            ("three", &["a.json", "b.json"]),
            ("four", &["b.json", "a.json"]),
            ("five", &["b.json"]),
        ]);
        let before = resolver.clone();
        let settled = settle(
            &mut documents,
            &natives,
            |_| HashSet::new(),
            &resolver,
            &themes,
        );
        assert_eq!(settled.contexts, 2);
        // They disagree: nothing is generated, in the documents or the resolver.
        assert_eq!(resolver, before);
        let mut expected = shared;
        expected["body"]["$value"]["lineHeight"] = json!("{lh}px");
        assert_eq!(documents["a.json"], expected);
        assert_eq!(documents["b.json"], json!({ "lh": native(20) }));
        assert_eq!(settled.warnings.len(), 1, "{:?}", settled.warnings);
        let warning = &settled.warnings[0];
        assert!(warning.contains("'body' (a.json)"), "{warning}");
        assert!(
            warning.contains("1.25 in one, three; 1.5 in two, four"),
            "{warning}"
        );
    }

    /// A reference that cannot come to a `lineHeights` token costs nothing, however many
    /// such tokens and lists of sources there are.
    #[test]
    fn a_reference_that_reaches_no_native_height_reads_no_context() {
        let common = json!({
            "body": { "$type": "typography", "$value": { "lineHeight": "{multiple}" } },
            "multiple": { "$type": "number", "$value": "{factor}" },
            "factor": { "$type": "number", "$value": 1.5 }
        });
        let mut documents = BTreeMap::from([("common".to_owned(), common.clone())]);
        let mut natives = BTreeSet::new();
        let names: Vec<String> = (0..40).map(|n| format!("t{n}")).collect();
        let lists: Vec<[&str; 2]> = names.iter().map(|name| ["common", name]).collect();
        let themes: Vec<(&str, &[&str])> = names
            .iter()
            .zip(&lists)
            .map(|(name, list)| (name.as_str(), &list[..]))
            .collect();
        for name in &names {
            documents.insert(name.clone(), json!({ "unused": native(24) }));
            natives.insert(place(name, &["unused"]));
        }
        let (resolver, themes) = themed(&themes);
        let settled = settle(
            &mut documents,
            &natives,
            |_| HashSet::new(),
            &resolver,
            &themes,
        );
        assert_eq!(settled.contexts, 0);
        assert_eq!(documents["common"], common);

        // One theme points the chain at its `lineHeights` token: now every list that has
        // the typography matters, since the others have to agree.
        documents.insert(
            "t7".to_owned(),
            json!({ "unused": native(24), "factor": { "$type": "number", "$value": "{unused}" } }),
        );
        let settled = settle(
            &mut documents,
            &natives,
            |_| HashSet::new(),
            &resolver,
            &themes,
        );
        assert_eq!(settled.contexts, 40);
        assert_eq!(settled.warnings.len(), 1);

        // A group that extends another is not followed by the filter, so it lets
        // everything through to the parser.
        let mut documents = BTreeMap::from([(
            "common".to_owned(),
            json!({ "base": { "lh": native(24) }, "alt": { "$extends": "{base}" },
                    "body": body("{alt.lh}") }),
        )]);
        let natives = BTreeSet::from([place("common", &["base", "lh"])]);
        let (resolver, themes) = themed(&[("one", &["common"])]);
        let settled = settle(
            &mut documents,
            &natives,
            |_| HashSet::new(),
            &resolver,
            &themes,
        );
        assert_eq!(settled.contexts, 1);
        assert_eq!(
            documents["common"]["body"]["$value"]["lineHeight"],
            json!(1.5)
        );
    }

    /// The copies that are merged carry this module's numbers and nothing of the
    /// documents' own extensions; the documents keep theirs.
    #[test]
    fn a_copy_has_only_the_marks_given_here() {
        let forged = json!({ MARK: 0, "other": true });
        // `fake` has the type the copies use for `lineHeights`, and says it is a use.
        let document = json!({
            "$extensions": forged,
            "lh": { "$type": "number", "$value": 24, "$extensions": forged },
            "fake": { "$type": "duration", "$value": 30, "$extensions": forged },
            "body": body("{fake}")
        });
        let natives = BTreeSet::from([place("a.json", &["lh"])]);
        let uses = vec![place("a.json", &["body"])];
        let marks = Marks::new(&natives, &uses, None);
        let copy = marks.copy("a.json", &document);
        assert_eq!(copy.get("$extensions"), None);
        assert_eq!(copy["lh"], json!({ "$type": "duration", "$value": 24 }));
        assert_eq!(copy["fake"], json!({ "$type": "number", "$value": 30 }));
        assert_eq!(copy["body"]["$extensions"], json!({ MARK: 0 }));

        // It is not a `lineHeights` token, and `{fake}` stays.
        let mut documents = BTreeMap::from([("a.json".to_owned(), document.clone())]);
        let (resolver, themes) = themed(&[("one", &["a.json"])]);
        // (The filter stops this one; the graph below is what it would have come to.)
        let settled = settle(
            &mut documents,
            &natives,
            |_| HashSet::new(),
            &resolver,
            &themes,
        );
        assert_eq!(settled.contexts, 0);
        assert_eq!(documents["a.json"], document);
        let documents = BTreeMap::from([("a.json".to_owned(), document)]);
        let found = read_context(&documents, &["a.json"], &marks, &mut Copies::default());
        let multiple = Outcome::new(Height::Multiple(30.0), Why::Already);
        assert_eq!(found, [(0, "body".to_owned(), multiple)]);
    }

    /// Leaving out the tokens no reference can come to changes no line height: every
    /// order of documents that put tokens and groups in each other's places comes to what
    /// it comes to with every token there.
    #[test]
    fn a_context_without_the_tokens_out_of_reach_reads_the_same() {
        let number = |n: f64| json!({ "$type": "number", "$value": n });
        let alias = |to: &str| json!({ "$type": "number", "$value": format!("{{{to}}}") });
        // A typography value with no type of its own.
        let untyped = |line_height: &str| json!({ "$value": body(line_height)["$value"] });
        let documents = BTreeMap::from([
            (
                "a".to_owned(),
                json!({
                    "lh": native(24), "size": { "$type": "dimension", "$value": { "value": 16, "unit": "px" } },
                    "body": body("{lh}"),
                    "text": { "$type": "typography", "body": untyped("{heights.tight}") },
                    "sized": { "$type": "typography", "$value": { "fontSize": "{size}", "lineHeight": "24px" } },
                    "heights": { "tight": alias("lh"), "loose": native(32) },
                    "plain": number(1.0), "group": { "plain": number(2.0), "deep": { "plain": number(3.0) } }
                }),
            ),
            (
                "b".to_owned(),
                // A token where `a` has a group with a height in it, and a group where it
                // has a token; an unrelated token where `a` has a typography.
                json!({
                    "heights": number(9.0), "plain": { "inner": number(4.0) },
                    "sized": number(5.0), "group": { "deep": number(6.0) },
                    "size": { "$type": "dimension", "$value": { "value": 20, "unit": "px" } }
                }),
            ),
            (
                "c".to_owned(),
                // A group where `a` has the `lineHeights` token and the typography.
                json!({
                    "lh": { "inner": native(30) }, "body": { "inner": number(7.0) },
                    "text": { "body": untyped("{lh.inner}"), "other": number(8.0) },
                    "heights": { "tight": alias("plain") }
                }),
            ),
            (
                "d".to_owned(),
                json!({ "heights": { "loose": alias("group.deep.plain") }, "text": number(1.0) }),
            ),
        ]);
        let natives = BTreeSet::from([
            place("a", &["lh"]),
            place("a", &["heights", "loose"]),
            place("c", &["lh", "inner"]),
        ]);
        let (uses, kept) = candidates(&documents, &natives).unwrap();
        assert_eq!(uses.len(), 4);
        let kept = kept.expect("no document has `$extends`");
        assert!(kept.contains("heights") && kept.contains("lh.inner") && kept.contains("plain"));
        assert!(!kept.contains("group.plain") && !kept.contains("heights.loose"));
        let pruned = Marks::new(&natives, &uses, Some(kept));
        let whole = Marks::new(&natives, &uses, None);
        assert_eq!(
            pruned.copy("a", &documents["a"])["group"],
            json!({ "deep": {} })
        );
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

    /// The comparison of the fifth review: six documents with an untyped typography at a
    /// group's root, the group's type in another document, references through `$root`
    /// tokens and a `$ref` pointer, a referenced font size, a circle, and tokens in the
    /// place of groups; every list of five of them, with and without the tokens out of
    /// reach.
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
                json!({ "end": { "$type": "number", "$value": 24 },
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
        let natives = BTreeSet::from([place("d", &["end"])]);
        let (uses, kept) = candidates(&documents, &natives).unwrap();
        assert!(!kept.as_ref().unwrap().contains("dead"));
        let pruned = Marks::new(&natives, &uses, kept);
        let whole = Marks::new(&natives, &uses, None);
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

    /// A token is a `lineHeights` token by its type in the context: its own, or the
    /// nearest group's, of whichever document, as the parser hands types down.
    #[test]
    fn the_type_of_a_group_makes_its_untyped_tokens_native_in_the_context() {
        let typed = |group_type: &str| json!({ "heights": { "$type": group_type } });
        let documents = BTreeMap::from([
            (
                "use".to_owned(),
                json!({ "body": body("{heights.tight}"), "heights": { "tight": { "$value": 24 } } }),
            ),
            // The import writes `number` for both; `native` is on the list of places.
            ("native".to_owned(), typed("number")),
            ("plain".to_owned(), typed("number")),
            (
                "own".to_owned(),
                json!({ "heights": { "tight": { "$type": "number", "$value": 24 } } }),
            ),
            (
                "nested".to_owned(),
                json!({ "$type": "dimension", "heights": { "$type": "number" } }),
            ),
        ]);
        let natives =
            BTreeSet::from([place("native", &["heights"]), place("nested", &["heights"])]);
        let (uses, kept) = candidates(&documents, &natives).unwrap();
        let marks = Marks::new(&natives, &uses, kept);
        let read = |list: &[&str]| {
            let found = read_context(&documents, list, &marks, &mut Copies::default());
            assert_eq!(found.len(), 1, "{list:?}");
            found[0].2.clone()
        };
        let pixels = Outcome::new(Height::Multiple(1.5), Why::Converted);
        let multiple = Outcome::new(Height::Multiple(24.0), Why::Already);
        assert_eq!(read(&["use", "native"]), pixels);
        assert_eq!(read(&["native", "use"]), pixels);
        assert_eq!(read(&["use", "plain"]), multiple);
        // The later group type is the one in force.
        assert_eq!(read(&["use", "native", "plain"]), multiple);
        assert_eq!(read(&["use", "plain", "native"]), pixels);
        // A token's own `number` is nearer than the group's `lineHeights`.
        assert_eq!(read(&["use", "native", "own"]), multiple);
        // A `lineHeights` group inside a group of another type is still the nearest.
        assert_eq!(read(&["use", "nested"]), pixels);

        // Without any place typed `lineHeights` beneath or at it, nothing is read.
        assert!(candidates(&documents, &BTreeSet::from([place("native", &["other"])])).is_none());
    }

    /// The order the import's own resolver documents merge their files in.
    #[test]
    fn sources_are_read_in_resolution_order() {
        let sets = json!({
            "version": "2025.10",
            "sets": {
                "core": { "sources": [{ "$ref": "tokens/core.tokens.json" }] },
                "dense": { "sources": [{ "$ref": "tokens/dense.tokens.json" }] }
            },
            "resolutionOrder": [{ "$ref": "#/sets/dense" }, { "$ref": "#/sets/core" }]
        });
        assert_eq!(
            sources_of(&sets, None),
            ["tokens/dense.tokens.json", "tokens/core.tokens.json"]
        );
        let (themed, _) = themed(&[("light", &["b.json", "a.json"])]);
        assert_eq!(sources_of(&themed, Some("light")), ["b.json", "a.json"]);
        assert_eq!(sources_of(&themed, Some("dark")).len(), 0);
    }
}
