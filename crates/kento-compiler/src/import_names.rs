//! What a CSS custom property or Figma variable name says about its type on import.
//!
//! By default a name is searched for keywords as substrings, which is what imports have
//! always done: `--lightweight: 400` is a font weight because it contains `weight`, and a
//! Figma `resize/handle` is a dimension because it contains `size`. That stays as it is,
//! since an import that types a token differently changes every project that re-imports.
//!
//! With [`ImportOptions::roles`] a name is read as words, the way token roles read a path
//! ([`kento_core::role`]): separators and camelCase boundaries split it, and a segment of
//! digits is a word of its own. A keyword is named by a word of this shape:
//!
//! ```text
//! [head ...] keyword [plural] [scale]
//! ```
//!
//! - **keyword**: `weight`, `opacity`, `spacing`, ..., in one word. `z-index`, `font-family`
//!   and `font-stack` may also be written as their two words (`zIndex`, `font_family`).
//!   Nothing may stand between the two, so `--z-2-index` and `--font-2-family` name
//!   neither, and a keyword is never put together from other pieces (`--o-pacity`).
//! - **head**: a closed compound is recognised when what precedes the keyword is made of
//!   the interface nouns in [`HEADS`] (`fontweights`, `buttonopacity`, `gridgap`,
//!   `maxwidth`, `bodyfontfamily`). Any other prefix makes it a different word:
//!   `lightweight`, `bandwidth`, `resize`, `autoresize`, `networkbandwidth`,
//!   `ultralightweight`.
//! - **plural**: `s`, `es`, or `ies` for a final `y` (`weights`, `indexes`, `opacities`).
//! - **scale**: a step attached to the keyword, digits or a T-shirt size (`weight600`,
//!   `spacing2`, `spacingxs`, `radius2xl`). Only the keyword carries one: digits elsewhere
//!   belong to their own word.
//!
//! Anything else after the keyword makes it a different word (`weighted`, `gapless`).

use kento_core::role::path_segment_words;

/// How an import classifies what it reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImportOptions {
    /// Read names as words instead of searching them for substrings, and let the scopes of
    /// a Figma variable decide its type before its name does. Off by default.
    pub roles: bool,
}

impl ImportOptions {
    /// The options with [`ImportOptions::roles`] set as given.
    #[must_use]
    pub const fn with_roles(roles: bool) -> Self {
        Self { roles }
    }
}

/// Nouns of an interface that head a closed compound (`font` in `fontweight`). The list is
/// what is recognised, on purpose: a compound with any other head is read as an ordinary
/// word, which is how `lightweight` and `bandwidth` stay out without being listed.
const HEADS: &[&str] = &[
    // Text.
    "font",
    "text",
    "type",
    "typography",
    "heading",
    "body",
    "label",
    "title",
    "caption",
    "code",
    "line",
    "letter",
    "word",
    "paragraph",
    // Edges.
    "border",
    "stroke",
    "outline",
    "divider",
    "corner",
    // Components.
    "icon",
    "avatar",
    "image",
    "img",
    "logo",
    "button",
    "btn",
    "input",
    "field",
    "form",
    "card",
    "modal",
    "dialog",
    "panel",
    "popover",
    "tooltip",
    "menu",
    "nav",
    "tab",
    "table",
    "cell",
    "list",
    "item",
    "badge",
    "chip",
    "tag",
    // Layout.
    "grid",
    "row",
    "column",
    "col",
    "flex",
    "stack",
    "container",
    "content",
    "page",
    "section",
    "layout",
    "layer",
    "max",
    "min",
    "base",
    // Surfaces and states.
    "fill",
    "bg",
    "background",
    "fg",
    "foreground",
    "overlay",
    "backdrop",
    "shadow",
    "focus",
    "hover",
    "disabled",
    // Sides.
    "inner",
    "outer",
    "inline",
    "block",
    "top",
    "bottom",
    "left",
    "right",
    "start",
    "end",
    "horizontal",
    "vertical",
];

const SIZES: &[&str] = &["xs", "sm", "md", "lg", "xl", "xxs", "xxl", "xxxl"];

/// `rest` is a scale step: digits, a T-shirt size, or both (`2`, `xs`, `2xl`).
fn is_scale(rest: &str) -> bool {
    let size = rest.trim_start_matches(|ch: char| ch.is_ascii_digit());
    !rest.is_empty() && (size.is_empty() || SIZES.contains(&size))
}

/// `text` is `key`, optionally in the plural, optionally with a scale step.
fn is_keyword(text: &str, key: &str) -> bool {
    let scaled = |rest: &str| rest.is_empty() || is_scale(rest);
    if let Some(rest) = text.strip_prefix(key)
        && (scaled(rest)
            || rest.strip_prefix("es").is_some_and(scaled)
            || rest.strip_prefix('s').is_some_and(scaled))
    {
        return true;
    }
    key.strip_suffix('y')
        .and_then(|stem| text.strip_prefix(stem))
        .and_then(|rest| rest.strip_prefix("ies"))
        .is_some_and(scaled)
}

/// The byte offsets of `word` up to which it is made of [`HEADS`], `0` included.
fn head_ends(word: &str) -> Vec<usize> {
    let mut ends = vec![0];
    // Offsets already found, so each is expanded once however many ways lead to it.
    let mut seen = vec![false; word.len() + 1];
    seen[0] = true;
    let mut next = 0;
    while next < ends.len() {
        let at = ends[next];
        next += 1;
        for head in HEADS {
            let end = at + head.len();
            if word[at..].starts_with(head) && !seen[end] {
                seen[end] = true;
                ends.push(end);
            }
        }
    }
    ends
}

/// A name, read for what it says about a type.
pub(crate) struct NameHint {
    lower: String,
    /// The name's words, lower case, when names are read as words.
    words: Option<Vec<String>>,
}

impl NameHint {
    pub(crate) fn new(name: &str, options: ImportOptions) -> Self {
        let words = options.roles.then(|| {
            // Everything that is not part of a word separates words; `-`, `_` and camelCase
            // boundaries are split by the role module.
            let dotted: String = name
                .chars()
                .map(|ch| {
                    if ch.is_alphanumeric() || matches!(ch, '-' | '_') {
                        ch
                    } else {
                        '.'
                    }
                })
                .collect();
            path_segment_words(&dotted).into_iter().flatten().collect()
        });
        Self {
            lower: name.to_ascii_lowercase(),
            words,
        }
    }

    /// Some word names the keyword that `parts` spell, or consecutive words are its parts
    /// (see the module documentation). Only the first may have heads, and only the last a
    /// plural or a scale.
    fn names(words: &[String], parts: &[&str]) -> bool {
        let whole = parts.concat();
        let (last, leading) = parts.split_last().unwrap_or((&"", &[]));
        (0..words.len()).any(|start| {
            head_ends(&words[start]).into_iter().any(|from| {
                let first = &words[start][from..];
                if is_keyword(first, &whole) {
                    return true;
                }
                // One word for each part, with nothing in between.
                !leading.is_empty()
                    && first == leading[0]
                    && words.len() - start >= parts.len()
                    && words[start + 1..start + leading.len()]
                        .iter()
                        .zip(&leading[1..])
                        .all(|(word, part)| word == part)
                    && is_keyword(&words[start + leading.len()], last)
            })
        })
    }

    fn any(&self, keys: &[&[&str]], substrings: &[&str]) -> bool {
        match &self.words {
            Some(words) => keys.iter().any(|parts| Self::names(words, parts)),
            None => substrings.iter().any(|part| self.lower.contains(part)),
        }
    }

    pub(crate) fn weight(&self) -> bool {
        self.any(&[&["weight"]], &["weight"])
    }

    pub(crate) fn opacity(&self) -> bool {
        self.any(&[&["opacity"]], &["opacity"])
    }

    pub(crate) fn z_index(&self) -> bool {
        self.any(&[&["z", "index"]], &["z-index", "z_index"])
    }

    pub(crate) fn font_family(&self) -> bool {
        self.any(
            &[&["font", "family"], &["font", "stack"]],
            &["font-family", "font_family", "font-stack"],
        )
    }

    /// A Figma variable name that says the number is a length.
    pub(crate) fn length(&self) -> bool {
        const KEYS: &[&str] = &["spacing", "radius", "size", "padding", "width", "gap"];
        match &self.words {
            Some(words) => KEYS.iter().any(|key| Self::names(words, &[key])),
            None => KEYS.iter().any(|key| self.lower.contains(key)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(name: &str, key: &str) -> bool {
        let hint = NameHint::new(name, ImportOptions::with_roles(true));
        let parts: &[&str] = match key {
            "zindex" => &["z", "index"],
            "fontfamily" => &["font", "family"],
            _ => &[key],
        };
        NameHint::names(hint.words.as_deref().unwrap(), parts)
    }

    #[test]
    fn a_keyword_is_a_word_with_recognised_heads_a_plural_and_a_scale() {
        for (name, key) in [
            ("--font-weight-bold", "weight"),
            ("--fontweights-bold", "weight"),
            ("--weight600", "weight"),
            ("--bodyTextWeight", "weight"),
            ("buttonopacity", "opacity"),
            ("--opacities-low", "opacity"),
            ("spacingxs", "spacing"),
            ("spacingSm", "spacing"),
            ("radius2xl", "radius"),
            ("maxcontentwidth", "width"),
            ("grid.gaps.sm", "gap"),
            ("--z-index-modal", "zindex"),
            ("--zIndex", "zindex"),
            ("--z-indexes-modal", "zindex"),
            ("--layerzindex2", "zindex"),
            ("--bodyfontfamily", "fontfamily"),
            ("--font-families-body", "fontfamily"),
            ("--font-familySans", "fontfamily"),
        ] {
            assert!(names(name, key), "{name} names {key}");
        }
        for (name, key) in [
            // Another head makes another word.
            ("--lightweight", "weight"),
            ("--ultralightweight", "weight"),
            ("--heavyweights", "weight"),
            ("autoresize", "size"),
            ("resize/handle", "size"),
            ("emphasized", "size"),
            ("networkbandwidth", "width"),
            ("stopgap", "gap"),
            // So does a tail that is neither a plural nor a scale.
            ("--weighted-average", "weight"),
            ("gapless", "gap"),
            ("sizing", "size"),
            ("widthwise", "width"),
            // Words of one keyword stand next to each other.
            ("--z-2-index", "zindex"),
            ("--font-2-family", "fontfamily"),
            ("--z2-index", "zindex"),
            ("--quiz-index", "zindex"),
            ("--dozindex", "zindex"),
            ("--font-size-family", "fontfamily"),
            // A keyword is not put together from pieces of words.
            ("--o-pacity", "opacity"),
            ("s-ize", "size"),
            ("--zin-dex", "zindex"),
        ] {
            assert!(!names(name, key), "{name} does not name {key}");
        }
    }

    /// A word made of one head many times over, with no separators: every offset is a head
    /// end, and each is found once.
    #[test]
    fn a_long_run_of_heads_is_still_a_compound() {
        let heads = "bg".repeat(8000);
        assert_eq!(head_ends(&heads).len(), 8001);
        assert!(names(&format!("{heads}width"), "width"));
        assert!(names(&format!("{heads}widths2xl"), "width"));
        assert!(!names(&format!("{heads}bandwidth"), "width"));
        assert!(!names(&format!("{heads}widthless"), "width"));
        assert!(!names(&heads, "width"));
        // Heads that overlap (`col`, `column`) reach the same offsets by several routes.
        let columns = "column".repeat(4000);
        assert!(names(&format!("{columns}gap"), "gap"));
        assert!(!names(&format!("{columns}ngap"), "gap"));
    }

    /// Each word is looked at a bounded number of times, however long the name.
    #[test]
    fn a_long_name_is_read_in_one_pass() {
        let name = "z-".repeat(50_000);
        assert!(!names(&name, "zindex"));
        assert!(!names(&"font-".repeat(50_000), "fontfamily"));
    }
}
