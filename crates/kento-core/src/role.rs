//! Token roles: what a token is *for*, resolved once.
//!
//! DTCG `$type` says what a value is (`dimension`, `number`, ...), not what it is used for:
//! there is no blur, radius, font-size, letter-spacing, border-width or breakpoint type.
//! Targets that need the purpose (Panda categories, Tailwind namespaces, Android `sp`/`dp`,
//! Figma scopes, docs previews, audit suggestions) read [`TokenRole`], which [`classify`]
//! derives in one place. Nothing else may guess a purpose from a path.
//!
//! Precedence, first hit wins:
//!
//! 1. `$extensions["org.kento.role"]`, when compatible with the token's `$type`;
//! 2. the role implied by `$type` (`color`, `shadow`, `duration`, ...);
//! 3. imported Figma scopes in `$extensions["org.kento.figmaScopes"]`, when they name exactly
//!    one compatible role;
//! 4. whole path words (`font.size.md`, `backdropBlur.lg`), never substrings;
//! 5. the role of the token a whole-token alias points at;
//! 6. [`TokenRole::Unknown`].
//!
//! A value never picks a role. For `number` tokens it only vetoes one the path already named:
//! `opacity.50 = 50` is a percentage, `font.weight.none = 0` is not a font weight.

use crate::TokenType;
use serde_json::Value;
use std::collections::BTreeMap;

/// `$extensions` key holding an explicit role name (see [`TokenRole::as_str`]).
pub const ROLE_EXTENSION: &str = "org.kento.role";
/// `$extensions` key holding the scopes of an imported Figma variable, verbatim.
pub const FIGMA_SCOPES_EXTENSION: &str = "org.kento.figmaScopes";

/// The purpose of a token.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum TokenRole {
    // Purposes of a `dimension`.
    Spacing,
    Size,
    Radius,
    BorderWidth,
    FontSize,
    LetterSpacing,
    Blur,
    Breakpoint,
    // Purposes of a `number` (`LineHeight` is also a `dimension` purpose).
    LineHeight,
    Opacity,
    /// An opacity on a 0–100 scale.
    OpacityPercent,
    ZIndex,
    /// A `fontWeight` token, or a `number` named as one.
    FontWeight,
    // Implied by `$type`.
    Color,
    FontFamily,
    Duration,
    Easing,
    StrokeStyle,
    Border,
    Transition,
    Shadow,
    Gradient,
    Typography,
    /// No purpose is known. Consumers fall back to their neutral output.
    #[default]
    Unknown,
}

/// Which precedence step produced a role.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoleSource {
    Explicit,
    Type,
    Scope,
    Path,
    Alias,
    #[default]
    Fallback,
}

const ROLE_NAMES: &[(TokenRole, &str)] = &[
    (TokenRole::Spacing, "spacing"),
    (TokenRole::Size, "size"),
    (TokenRole::Radius, "radius"),
    (TokenRole::BorderWidth, "borderWidth"),
    (TokenRole::FontSize, "fontSize"),
    (TokenRole::LetterSpacing, "letterSpacing"),
    (TokenRole::Blur, "blur"),
    (TokenRole::Breakpoint, "breakpoint"),
    (TokenRole::LineHeight, "lineHeight"),
    (TokenRole::Opacity, "opacity"),
    (TokenRole::OpacityPercent, "opacityPercent"),
    (TokenRole::ZIndex, "zIndex"),
    (TokenRole::FontWeight, "fontWeight"),
    (TokenRole::Color, "color"),
    (TokenRole::FontFamily, "fontFamily"),
    (TokenRole::Duration, "duration"),
    (TokenRole::Easing, "easing"),
    (TokenRole::StrokeStyle, "strokeStyle"),
    (TokenRole::Border, "border"),
    (TokenRole::Transition, "transition"),
    (TokenRole::Shadow, "shadow"),
    (TokenRole::Gradient, "gradient"),
    (TokenRole::Typography, "typography"),
    (TokenRole::Unknown, "unknown"),
];

const DIMENSION_ROLES: &[TokenRole] = &[
    TokenRole::Spacing,
    TokenRole::Size,
    TokenRole::Radius,
    TokenRole::BorderWidth,
    TokenRole::FontSize,
    TokenRole::LetterSpacing,
    TokenRole::Blur,
    TokenRole::Breakpoint,
    TokenRole::LineHeight,
];

const NUMBER_ROLES: &[TokenRole] = &[
    TokenRole::LineHeight,
    TokenRole::Opacity,
    TokenRole::OpacityPercent,
    TokenRole::ZIndex,
    TokenRole::FontWeight,
];

impl TokenRole {
    /// The name used in `$extensions["org.kento.role"]` (`"fontSize"`, `"zIndex"`, ...).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        ROLE_NAMES
            .iter()
            .find(|(role, _)| *role == self)
            .map_or("unknown", |(_, name)| name)
    }

    /// Parses a name written in `$extensions["org.kento.role"]`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        ROLE_NAMES
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(role, _)| *role)
    }

    /// The role a `$type` implies on its own. `dimension` and `number` imply none.
    #[must_use]
    pub const fn implied_by(token_type: TokenType) -> Option<Self> {
        match token_type {
            TokenType::Color => Some(Self::Color),
            TokenType::FontFamily => Some(Self::FontFamily),
            TokenType::FontWeight => Some(Self::FontWeight),
            TokenType::Duration => Some(Self::Duration),
            TokenType::CubicBezier => Some(Self::Easing),
            TokenType::StrokeStyle => Some(Self::StrokeStyle),
            TokenType::Border => Some(Self::Border),
            TokenType::Transition => Some(Self::Transition),
            TokenType::Shadow => Some(Self::Shadow),
            TokenType::Gradient => Some(Self::Gradient),
            TokenType::Typography => Some(Self::Typography),
            TokenType::Dimension | TokenType::Number => None,
        }
    }

    /// Whether a token of `token_type` can have this role. `Unknown` always can, and an
    /// untyped token can have any role.
    #[must_use]
    pub fn is_compatible_with(self, token_type: Option<TokenType>) -> bool {
        if self == Self::Unknown {
            return true;
        }
        match token_type {
            None => true,
            Some(TokenType::Dimension) => DIMENSION_ROLES.contains(&self),
            Some(TokenType::Number) => NUMBER_ROLES.contains(&self),
            Some(other) => Self::implied_by(other) == Some(self),
        }
    }

    /// Text measures: scaled with the user's font size on platforms that distinguish it
    /// (Android `sp`, Compose `TextUnit`).
    #[must_use]
    pub const fn is_text_measure(self) -> bool {
        matches!(
            self,
            Self::FontSize | Self::LetterSpacing | Self::LineHeight
        )
    }

    /// The whole path words that name this role (see [`segment_names`]). Empty for roles
    /// that only `$type` gives.
    #[must_use]
    pub const fn path_words(self) -> &'static [&'static str] {
        match self {
            Self::Blur => &["blur"],
            Self::Radius => &[
                "radius",
                "radii",
                "rounded",
                "corner",
                "borderradius",
                "cornerradius",
            ],
            Self::FontSize => &[
                "fontsize",
                "fontsizes",
                "textsize",
                "typesize",
                "typographysize",
            ],
            Self::LetterSpacing => &["letterspacing", "letterspacings", "tracking"],
            Self::BorderWidth => &["borderwidth", "borderwidths", "strokewidth", "outlinewidth"],
            Self::Breakpoint => &["breakpoint", "breakpoints", "screen", "screens", "viewport"],
            Self::LineHeight => &["lineheight", "lineheights", "leading"],
            Self::Spacing => &[
                "spacing", "spacings", "space", "spaces", "gap", "gaps", "padding", "paddings",
                "margin", "margins", "inset", "insets", "gutter", "gutters",
            ],
            Self::Size => &[
                "size", "sizes", "sizing", "width", "widths", "height", "heights",
            ],
            Self::Opacity => &["opacity", "opacities", "alpha"],
            Self::OpacityPercent => &["opacity", "opacities"],
            Self::ZIndex => &["zindex", "zindices"],
            Self::FontWeight => &["fontweight", "fontweights"],
            Self::Color => &["color", "colors"],
            Self::Shadow => &["shadow", "shadows"],
            _ => &[],
        }
    }
}

/// What [`classify`] looks at. Everything is local to one token: `extensions` are the
/// token's own, before any alias target's are merged in.
#[derive(Debug, Clone, Copy)]
pub struct RoleFacts<'a> {
    /// Dotted token path.
    pub path: &'a str,
    /// The resolved `$type`.
    pub token_type: Option<TokenType>,
    pub extensions: &'a BTreeMap<String, Value>,
    /// The resolved value of a `number` (or untyped numeric) token, when known.
    pub number: Option<f64>,
}

/// The role written in `$extensions["org.kento.role"]`: `None` when absent, `Err` with a
/// message when it is not a role name or cannot apply to `token_type`.
pub fn explicit_role(
    extensions: &BTreeMap<String, Value>,
    token_type: Option<TokenType>,
) -> Option<Result<TokenRole, String>> {
    let raw = extensions.get(ROLE_EXTENSION)?;
    let Some(role) = raw.as_str().and_then(TokenRole::from_name) else {
        return Some(Err(format!(
            "$extensions[\"{ROLE_EXTENSION}\"] is {raw}, which is not a token role"
        )));
    };
    if role.is_compatible_with(token_type) {
        Some(Ok(role))
    } else {
        Some(Err(format!(
            "$extensions[\"{ROLE_EXTENSION}\"] is \"{}\", which a {} token cannot be",
            role.as_str(),
            token_type.map_or("typeless", |ty| ty.as_dtcg_str())
        )))
    }
}

/// Classifies one token. `alias_target` is the role of the token a whole-token alias points
/// at, already classified by the same function.
#[must_use]
pub fn classify(facts: &RoleFacts<'_>, alias_target: Option<TokenRole>) -> (TokenRole, RoleSource) {
    if let Some(Ok(role)) = explicit_role(facts.extensions, facts.token_type) {
        return (role, RoleSource::Explicit);
    }
    if let Some(role) = facts.token_type.and_then(TokenRole::implied_by) {
        return (role, RoleSource::Type);
    }
    if let Some(role) = scope_role(facts) {
        return (role, RoleSource::Scope);
    }
    let from_path = match facts.token_type {
        Some(TokenType::Dimension) => dimension_role(facts.path),
        Some(TokenType::Number) => number_role(facts.path, facts.number),
        // An untyped token with a numeric value is read as a number.
        None if facts.number.is_some() => number_role(facts.path, facts.number),
        _ => TokenRole::Unknown,
    };
    if from_path != TokenRole::Unknown {
        return (from_path, RoleSource::Path);
    }
    match alias_target {
        Some(role) if role != TokenRole::Unknown && role.is_compatible_with(facts.token_type) => {
            (role, RoleSource::Alias)
        }
        _ => (TokenRole::Unknown, RoleSource::Fallback),
    }
}

/// The role a Figma variable scope stands for on a token of `token_type`.
fn role_of_scope(scope: &str, facts: &RoleFacts<'_>) -> Option<TokenRole> {
    let role = match scope {
        "GAP" | "PARAGRAPH_SPACING" | "PARAGRAPH_INDENT" => TokenRole::Spacing,
        "WIDTH_HEIGHT" => TokenRole::Size,
        "CORNER_RADIUS" => TokenRole::Radius,
        "STROKE_FLOAT" => TokenRole::BorderWidth,
        "FONT_SIZE" => TokenRole::FontSize,
        "LETTER_SPACING" => TokenRole::LetterSpacing,
        "LINE_HEIGHT" => TokenRole::LineHeight,
        "EFFECT_FLOAT" => TokenRole::Blur,
        "FONT_WEIGHT" => TokenRole::FontWeight,
        "OPACITY" => match facts.number {
            Some(value) if value > 1.0 => TokenRole::OpacityPercent,
            _ => TokenRole::Opacity,
        },
        _ => return None,
    };
    role.is_compatible_with(facts.token_type).then_some(role)
}

/// The one compatible role the imported scopes agree on, if they do.
fn scope_role(facts: &RoleFacts<'_>) -> Option<TokenRole> {
    let scopes = facts.extensions.get(FIGMA_SCOPES_EXTENSION)?.as_array()?;
    let mut found = None;
    for scope in scopes.iter().filter_map(Value::as_str) {
        let Some(role) = role_of_scope(scope, facts) else {
            continue;
        };
        match found {
            None => found = Some(role),
            Some(known) if known == role => {}
            Some(_) => return None,
        }
    }
    found
}

/// Splits a token path into lowercase segments, each broken into words on `-`, `_` and
/// camelCase boundaries (`effect.backdropBlur` -> `[["effect"], ["backdrop", "blur"]]`).
#[must_use]
pub fn path_segment_words(path: &str) -> Vec<Vec<String>> {
    path.split('.')
        .map(|segment| split_words(segment, |ch| matches!(ch, '-' | '_')))
        .collect()
}

fn split_words(text: &str, is_separator: impl Fn(char) -> bool) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut prev_lower = false;
    for ch in text.chars() {
        if is_separator(ch) {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower && !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        current.extend(ch.to_lowercase());
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// `word` without a scale step attached to it (`spacing2` -> `spacing`); a bare number stays.
fn without_step(word: &str) -> &str {
    let named = word.trim_end_matches(|ch: char| ch.is_ascii_digit());
    if named.is_empty() { word } else { named }
}

/// Returns `true` when the segment at `index` names one of `keys`.
///
/// A segment matches when the tail of its words spells a key (`backdrop-blur` -> `blur`,
/// `bodyLineHeight` -> `lineheight`), or when it and the previous segment together do
/// (`font.size` -> `fontsize`, `font.size-sm`). A trailing scale step is not part of the
/// name (`radius-2`, `radius2` -> `radius`). A key spelled by several words is unambiguous
/// wherever it stands (`border-width-narrow` -> `borderwidth`); a single word must come last, so
/// `trackingId` is not tracking and `rounded-sans` is not rounded. Matching whole words,
/// never substrings, keeps `blurple`, `misleading` and `alphabet` from matching.
#[must_use]
pub fn segment_names(segments: &[Vec<String>], index: usize, keys: &[&str]) -> bool {
    let words = &segments[index];
    let len = words
        .iter()
        .rposition(|word| !word.chars().all(|ch| ch.is_ascii_digit()))
        .map_or(words.len(), |i| i + 1);
    // Compare slices directly. The same segment is tested against several
    // role vocabularies, so allocating each candidate spelling is costly.
    let spells = |start: usize, end: usize, previous: bool| {
        let head = if previous {
            &segments[index - 1][..]
        } else {
            &[]
        };
        keys.iter().any(|key| {
            let mut rest = *key;
            for word in head {
                let Some(tail) = rest.strip_prefix(word) else {
                    return false;
                };
                rest = tail;
            }
            for (i, word) in words[start..end].iter().enumerate() {
                let part = if start + i + 1 == len {
                    without_step(word)
                } else {
                    word
                };
                let Some(tail) = rest.strip_prefix(part) else {
                    return false;
                };
                rest = tail;
            }
            rest.is_empty()
        })
    };
    (0..len).any(|start| {
        spells(start, len, false) || (start + 2..len).any(|end| spells(start, end, false))
    }) || (index > 0 && (1..=len).any(|end| spells(0, end, true)))
}

/// The purpose of a `dimension` from whole path words.
///
/// A blur anywhere wins. Otherwise the last segment naming a specific purpose decides
/// (`border.radius.sm` is a radius, `font.size.rounded-sans` a font size). The generic
/// purposes (line height, spacing, size) apply only when no specific one is named.
fn dimension_role(path: &str) -> TokenRole {
    const SPECIFIC: &[TokenRole] = &[
        TokenRole::Radius,
        TokenRole::FontSize,
        TokenRole::LetterSpacing,
        TokenRole::BorderWidth,
        TokenRole::Breakpoint,
    ];
    const GENERIC: &[TokenRole] = &[TokenRole::LineHeight, TokenRole::Spacing, TokenRole::Size];
    let segments = path_segment_words(path);
    let named_at = |index: usize, roles: &[TokenRole]| {
        roles
            .iter()
            .copied()
            .find(|role| segment_names(&segments, index, role.path_words()))
    };
    let mut specific = None;
    let mut generic = None;
    for index in 0..segments.len() {
        if segment_names(&segments, index, TokenRole::Blur.path_words()) {
            return TokenRole::Blur;
        }
        specific = named_at(index, SPECIFIC).or(specific);
        generic = named_at(index, GENERIC).or(generic);
    }
    specific.or(generic).unwrap_or(TokenRole::Unknown)
}

/// The purpose of a `number` from whole path words. `value`, when known, vetoes a purpose it
/// cannot have.
fn number_role(path: &str, value: Option<f64>) -> TokenRole {
    let segments = path_segment_words(path);
    let names = |role: TokenRole| {
        (0..segments.len()).any(|index| segment_names(&segments, index, role.path_words()))
    };
    let within = |lo: f64, hi: f64| value.is_none_or(|v| (lo..=hi).contains(&v));
    if names(TokenRole::LineHeight) {
        TokenRole::LineHeight
    } else if names(TokenRole::Opacity) && within(0.0, 1.0) {
        TokenRole::Opacity
    } else if names(TokenRole::OpacityPercent) && value.is_some_and(|v| v > 1.0 && v <= 100.0) {
        // Percent-style scales such as `opacity.50 = 50`.
        TokenRole::OpacityPercent
    } else if names(TokenRole::ZIndex) || segments.first().is_some_and(|s| s.concat() == "z") {
        TokenRole::ZIndex
    } else if names(TokenRole::FontWeight) && within(1.0, 1000.0) {
        TokenRole::FontWeight
    } else {
        TokenRole::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn role(path: &str, token_type: TokenType, number: Option<f64>) -> TokenRole {
        let extensions = BTreeMap::new();
        classify(
            &RoleFacts {
                path,
                token_type: Some(token_type),
                extensions: &extensions,
                number,
            },
            None,
        )
        .0
    }

    fn dimension(path: &str) -> TokenRole {
        role(path, TokenType::Dimension, None)
    }

    #[test]
    fn classifies_blur_paths_by_segment() {
        for path in [
            "blur.frosted",
            "effect.blur.sm",
            "effect.backdrop-blur.lg",
            "backdropBlur.md",
            "backdrop_blur.md",
            "Blur.lg",
        ] {
            assert_eq!(dimension(path), TokenRole::Blur, "{path}");
        }
    }

    #[test]
    fn classifies_radius_paths_by_segment() {
        for path in [
            "radius.md",
            "radii.full",
            "rounded.lg",
            "shape.corner.large",
            "border.radius.sm",
            "border-radius.sm",
            "borderRadius.sm",
            "button.cornerRadius",
        ] {
            assert_eq!(dimension(path), TokenRole::Radius, "{path}");
        }
    }

    #[test]
    fn false_friends_get_no_specific_purpose() {
        for (path, expected) in [
            ("space.4", TokenRole::Spacing),
            ("size.icon.md", TokenRole::Size),
            ("size.container.xl", TokenRole::Size),
            ("color.blurple.size", TokenRole::Size),
            ("radiused.md", TokenRole::Unknown),
            ("blurry.md", TokenRole::Unknown),
            ("font.family.rounded-sans", TokenRole::Unknown),
            ("trackingId.width", TokenRole::Size),
            ("screenshot.size", TokenRole::Size),
            ("spacing.fontsizer", TokenRole::Spacing),
            ("workspace.md", TokenRole::Unknown),
            ("newsletter.md", TokenRole::Unknown),
            ("size.radiusless", TokenRole::Size),
            ("blurple.md", TokenRole::Unknown),
        ] {
            assert_eq!(dimension(path), expected, "{path}");
        }
    }

    #[test]
    fn classifies_typographic_stroke_and_breakpoint_dimensions() {
        for (path, expected) in [
            ("font.size.xs", TokenRole::FontSize),
            ("fontSize.lg", TokenRole::FontSize),
            ("typography.font-size.body", TokenRole::FontSize),
            // `rounded-sans` is a size name here, not a radius.
            ("font.size.rounded-sans", TokenRole::FontSize),
            ("font.letterSpacing.tight", TokenRole::LetterSpacing),
            ("letter-spacing.wide", TokenRole::LetterSpacing),
            ("text.tracking.caps", TokenRole::LetterSpacing),
            ("borderWidth.thin", TokenRole::BorderWidth),
            ("border.width.md", TokenRole::BorderWidth),
            ("button.stroke-width", TokenRole::BorderWidth),
            ("breakpoint.md", TokenRole::Breakpoint),
            ("screens.lg", TokenRole::Breakpoint),
            ("border.radius.sm", TokenRole::Radius),
            ("font.size.blur", TokenRole::Blur),
            // A scale step is not part of the name.
            ("font-size-100", TokenRole::FontSize),
            ("radius-2", TokenRole::Radius),
            // A compound name is unambiguous wherever it stands; a single word is not.
            ("layout.border-width-narrow", TokenRole::BorderWidth),
            ("fontSizeScale.md", TokenRole::FontSize),
            ("layout.width-narrow", TokenRole::Unknown),
            // Generic purposes, only when nothing specific is named.
            ("font.lineHeight.body", TokenRole::LineHeight),
            ("spacing.md", TokenRole::Spacing),
            ("button.paddingInline", TokenRole::Unknown),
            ("button.padding", TokenRole::Spacing),
            ("icon.maxWidth", TokenRole::Size),
        ] {
            assert_eq!(dimension(path), expected, "{path}");
        }
    }

    #[test]
    fn number_roles_match_whole_words_only() {
        for (path, value, expected) in [
            ("font.lineHeight.body", 1.5, TokenRole::LineHeight),
            ("typography.line-height.tight", 1.2, TokenRole::LineHeight),
            ("font.line.height.tight", 1.2, TokenRole::LineHeight),
            ("text.leading.snug", 1.3, TokenRole::LineHeight),
            ("heading.bodyLineHeight", 1.1, TokenRole::LineHeight),
            ("opacity.disabled", 0.4, TokenRole::Opacity),
            ("button.disabledOpacity", 0.4, TokenRole::Opacity),
            ("overlay.alpha", 0.6, TokenRole::Opacity),
            ("opacity.50", 50.0, TokenRole::OpacityPercent),
            ("opacity.100", 100.0, TokenRole::OpacityPercent),
            ("zIndex.modal", 1400.0, TokenRole::ZIndex),
            ("z-index.toast", 1700.0, TokenRole::ZIndex),
            ("z.dropdown", 1000.0, TokenRole::ZIndex),
            ("font.weight.bold", 700.0, TokenRole::FontWeight),
            ("fontWeight.light", 300.0, TokenRole::FontWeight),
            // Substrings must not match.
            ("heading.misleading-count", 3.0, TokenRole::Unknown),
            ("alphabet.ratio", 0.5, TokenRole::Unknown),
            ("grid.zebra", 2.0, TokenRole::Unknown),
            ("axis.z", 2.0, TokenRole::Unknown),
            ("scale.golden", 1.618, TokenRole::Unknown),
            // A value the purpose cannot have vetoes it.
            ("opacity.weird", 250.0, TokenRole::Unknown),
            ("overlay.alpha", 50.0, TokenRole::Unknown),
            ("font.weight.none", 0.0, TokenRole::Unknown),
        ] {
            assert_eq!(
                role(path, TokenType::Number, Some(value)),
                expected,
                "{path} = {value}"
            );
        }
        // A value alone never picks a purpose.
        assert_eq!(
            role("ratio.half", TokenType::Number, Some(0.5)),
            TokenRole::Unknown
        );
        assert_eq!(
            role("weight.bold", TokenType::Number, Some(700.0)),
            TokenRole::Unknown
        );
    }

    #[test]
    fn precedence_is_explicit_type_scope_path_alias() {
        let classify_with = |path: &str, ty: TokenType, ext: Value, alias: Option<TokenRole>| {
            let extensions: BTreeMap<String, Value> =
                serde_json::from_value(ext).expect("extensions");
            classify(
                &RoleFacts {
                    path,
                    token_type: Some(ty),
                    extensions: &extensions,
                    number: None,
                },
                alias,
            )
        };
        let dim = TokenType::Dimension;

        // 1. An explicit role beats a contradicting path, scopes and alias target.
        assert_eq!(
            classify_with(
                "radius.md",
                dim,
                json!({ ROLE_EXTENSION: "spacing", FIGMA_SCOPES_EXTENSION: ["FONT_SIZE"] }),
                Some(TokenRole::Blur)
            ),
            (TokenRole::Spacing, RoleSource::Explicit)
        );
        // `unknown` is a role too: it switches path matching off for one token.
        assert_eq!(
            classify_with("radius.md", dim, json!({ ROLE_EXTENSION: "unknown" }), None),
            (TokenRole::Unknown, RoleSource::Explicit)
        );
        // An incompatible or misspelt explicit role is reported and otherwise ignored.
        for bad in [json!("color"), json!("Radius"), json!(3)] {
            let ext: BTreeMap<String, Value> =
                serde_json::from_value(json!({ ROLE_EXTENSION: bad })).unwrap();
            assert!(matches!(explicit_role(&ext, Some(dim)), Some(Err(_))));
            assert_eq!(
                classify_with("radius.md", dim, json!({ ROLE_EXTENSION: bad }), None),
                (TokenRole::Radius, RoleSource::Path)
            );
        }

        // 2. `$type` beats scopes and path.
        assert_eq!(
            classify_with(
                "spacing.shadow",
                TokenType::Shadow,
                json!({ FIGMA_SCOPES_EXTENSION: ["GAP"] }),
                None
            ),
            (TokenRole::Shadow, RoleSource::Type)
        );

        // 3. Unambiguous compatible scopes beat the path.
        assert_eq!(
            classify_with(
                "radius.md",
                dim,
                json!({ FIGMA_SCOPES_EXTENSION: ["GAP", "PARAGRAPH_SPACING"] }),
                None
            ),
            (TokenRole::Spacing, RoleSource::Scope)
        );
        // Ambiguous, catch-all or incompatible scopes say nothing.
        for scopes in [
            json!(["GAP", "CORNER_RADIUS"]),
            json!(["ALL_SCOPES"]),
            json!(["OPACITY"]),
            json!([]),
        ] {
            assert_eq!(
                classify_with(
                    "radius.md",
                    dim,
                    json!({ FIGMA_SCOPES_EXTENSION: scopes }),
                    None
                ),
                (TokenRole::Radius, RoleSource::Path),
                "{scopes}"
            );
        }

        // 4. The path beats the alias target; 5. the alias target fills in; 6. unknown.
        assert_eq!(
            classify_with("radius.md", dim, json!({}), Some(TokenRole::Spacing)),
            (TokenRole::Radius, RoleSource::Path)
        );
        assert_eq!(
            classify_with("card.corner-ish", dim, json!({}), Some(TokenRole::Radius)),
            (TokenRole::Radius, RoleSource::Alias)
        );
        assert_eq!(
            classify_with("card.thing", dim, json!({}), Some(TokenRole::Opacity)),
            (TokenRole::Unknown, RoleSource::Fallback)
        );
        assert_eq!(
            classify_with("card.thing", dim, json!({}), None),
            (TokenRole::Unknown, RoleSource::Fallback)
        );
    }

    #[test]
    fn role_names_round_trip_and_follow_types() {
        for (role, name) in ROLE_NAMES {
            assert_eq!(TokenRole::from_name(name), Some(*role));
            assert_eq!(role.as_str(), *name);
        }
        assert!(TokenRole::FontSize.is_compatible_with(Some(TokenType::Dimension)));
        assert!(!TokenRole::FontSize.is_compatible_with(Some(TokenType::Number)));
        assert!(TokenRole::LineHeight.is_compatible_with(Some(TokenType::Dimension)));
        assert!(TokenRole::LineHeight.is_compatible_with(Some(TokenType::Number)));
        assert!(TokenRole::Color.is_compatible_with(Some(TokenType::Color)));
        assert!(!TokenRole::Spacing.is_compatible_with(Some(TokenType::Color)));
        assert!(TokenRole::Unknown.is_compatible_with(Some(TokenType::Color)));
    }

    #[test]
    fn attached_steps_and_mixed_splits_name_the_same_role() {
        for path in ["fontSize2", "font.size-sm", "fontsize.sm", "font-size2.x"] {
            assert_eq!(dimension(path), TokenRole::FontSize, "{path}");
        }
        assert_eq!(dimension("spacing2"), TokenRole::Spacing);
        assert_eq!(dimension("radius4"), TokenRole::Radius);
        assert_eq!(dimension("cornerRadius.md"), TokenRole::Radius);
        assert_eq!(dimension("letterspacing.tight"), TokenRole::LetterSpacing);
        assert_eq!(dimension("letter.spacing-tight"), TokenRole::LetterSpacing);
        assert_eq!(dimension("lineheight.body"), TokenRole::LineHeight);
        let number = |path: &str, value: f64| role(path, TokenType::Number, Some(value));
        assert_eq!(number("opacity50", 50.0), TokenRole::OpacityPercent);
        assert_eq!(number("fontweight.bold", 700.0), TokenRole::FontWeight);
        assert_eq!(number("font-weight600", 600.0), TokenRole::FontWeight);
        assert_eq!(number("zindex.modal", 10.0), TokenRole::ZIndex);
        // A step is digits only, and a head word is not a name on its own.
        assert_eq!(dimension("layout.font-sizer"), TokenRole::Unknown);
        assert_eq!(dimension("size.border-widthless"), TokenRole::Size);
        assert_eq!(dimension("font.sizer-sm"), TokenRole::Unknown);
        assert_eq!(dimension("h1"), TokenRole::Unknown);
    }
}
