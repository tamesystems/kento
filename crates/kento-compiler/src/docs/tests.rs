//! Catalog-level tests: what a whole document contains, whatever the tokens say.

use super::markup::Prop;
use super::preview::tests::resolve;
use super::*;

fn catalog_of(contexts: &[(&str, &str)], rem_base: f64) -> String {
    let snapshots: Snapshots = contexts
        .iter()
        .map(|(name, json)| {
            let parsed = kento_parser::parse_str(json, None);
            ((*name).to_owned(), (parsed.graph, resolve(json)))
        })
        .collect();
    let snippets = SnippetIndex::default_examples_for(contexts[0].0, &snapshots);
    render_catalog_document(
        "Probe",
        contexts[0].0,
        &snapshots,
        contexts.len() > 1,
        &snippets,
        rem_base,
    )
}

/// The token payload the page script reads.
fn payload(html: &str) -> serde_json::Value {
    let start = html
        .find("<script id=\"kento-catalog-data\" type=\"application/json\">")
        .expect("payload");
    let body = &html[start..];
    let body = &body[body.find('>').expect("tag end") + 1..];
    let body = &body[..body.find("</script>").expect("payload end")];
    // The block is plain JSON with every `<` written as an escape: nothing in it can open or
    // close an element, a comment or a script.
    assert!(!body.contains('<'), "raw `<` in the payload");
    serde_json::from_str(body).expect("payload is JSON")
}

/// Everything the browser parses as markup: the document without its style sheet, its
/// payload and its script.
fn markup_of(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    for (open, close) in [
        ("<style>", "</style>"),
        ("<script", "</script>"),
        ("<script", "</script>"),
    ] {
        let start = rest.find(open).expect("block start");
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        rest = &rest[rest.find(close).expect("block end") + close.len()..];
    }
    out.push_str(rest);
    out
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// The decoded value of every `name="..."` attribute in `markup`.
fn attributes(markup: &str, name: &str) -> Vec<String> {
    let needle = format!(" {name}=\"");
    markup
        .split(&needle)
        .skip(1)
        .map(|rest| unescape(rest.split('"').next().unwrap_or_default()))
        .collect()
}

/// The property names of a `style` attribute. Declarations are split outside CSS strings
/// and parentheses, the way a browser reads them.
fn style_properties(style: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut declaration = String::new();
    let (mut quote, mut depth, mut escaped) = (None, 0_u32, false);
    for ch in style.chars().chain([';']) {
        if escaped {
            escaped = false;
        } else if let Some(open) = quote {
            match ch {
                '\\' => escaped = true,
                c if c == open => quote = None,
                _ => {}
            }
        } else {
            match ch {
                '"' | '\'' => quote = Some(ch),
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                ';' if depth == 0 => {
                    let name = declaration.split(':').next().unwrap_or_default().trim();
                    names.push(name.to_owned());
                    declaration.clear();
                    continue;
                }
                _ => {}
            }
        }
        declaration.push(ch);
    }
    assert!(quote.is_none() && depth == 0, "unbalanced style: {style}");
    names
}

/// A `style` value without the contents of its CSS strings.
fn outside_strings(style: &str) -> String {
    let mut out = String::new();
    let (mut quote, mut escaped) = (None, false);
    for ch in style.chars() {
        if escaped {
            escaped = false;
        } else if let Some(open) = quote {
            match ch {
                '\\' => escaped = true,
                c if c == open => quote = None,
                _ => {}
            }
        } else if matches!(ch, '"' | '\'') {
            quote = Some(ch);
        } else {
            out.push(ch);
        }
    }
    out
}

fn template(html: &str, id: u64) -> String {
    let open = format!("<template id=\"pv-{id}\">");
    let start = html.find(&open).unwrap_or_else(|| panic!("template {id}")) + open.len();
    let body = &html[start..];
    body[..body.find("</template>").expect("template end")].to_owned()
}

fn row_cell(html: &str, path: &str, context: Option<&str>) -> String {
    let marker = format!("<tr class=\"token-row\" data-token-item=\"1\" data-path=\"{path}\"");
    html.match_indices(&marker)
        .map(|(start, _)| &html[start..])
        .find(|row| {
            let tag = &row[..row.find('>').expect("row tag")];
            context.is_none_or(|ctx| tag.contains(&format!("data-ctx=\"{ctx}\"")))
        })
        .map_or_else(
            || panic!("row {path}"),
            |row| {
                let open = "<td class=\"preview-cell\">";
                let body = &row[row.find(open).expect("preview cell") + open.len()..];
                body[..body.find("</td>").expect("cell end")].to_owned()
            },
        )
}

fn preview_id(payload: &serde_json::Value, context: &str, path: &str) -> u64 {
    payload["contexts"][context][path]["preview"]
        .as_u64()
        .unwrap_or_else(|| panic!("{context}/{path} has a preview"))
}

/// One token per preview the catalog can draw, plus values it must not draw.
const EVERY_PREVIEW: &str = r##"{
  "color": {
    "brand": {"$type":"color","$value":{"colorSpace":"srgb","components":[0.145,0.388,0.922],"hex":"#2563eb"}},
    "overlay": {"$type":"color","$value":{"colorSpace":"srgb","components":[0,0,0],"alpha":0.4}},
    "legacy": {"$type":"color","$value":"#16a34a"},
    "unparsed": {"$type":"color","$value":"red;position:fixed"}
  },
  "gradient": {"brand": {"$type":"gradient","$value":[
    {"color":{"colorSpace":"srgb","components":[0.145,0.388,0.922]},"position":0},
    {"color":{"colorSpace":"srgb","components":[0.9,0.2,0.6]},"position":1}]}},
  "shadow": {"lg": {"$type":"shadow","$value":[
    {"color":{"colorSpace":"srgb","components":[0,0,0],"alpha":0.25},"offsetX":{"value":0,"unit":"px"},"offsetY":{"value":12,"unit":"px"},"blur":{"value":32,"unit":"px"},"spread":{"value":-4,"unit":"px"}},
    {"color":{"colorSpace":"srgb","components":[0,0,0],"alpha":0.5},"offsetX":{"value":0,"unit":"px"},"offsetY":{"value":2,"unit":"px"},"blur":{"value":4,"unit":"px"},"spread":{"value":0,"unit":"px"},"inset":true}]}},
  "blur": {"frosted": {"$type":"dimension","$value":{"value":32,"unit":"px"}}},
  "radius": {"xl": {"$type":"dimension","$value":{"value":1.5,"unit":"rem"}}},
  "font": {
    "size": {"poster": {"$type":"dimension","$value":{"value":120,"unit":"px"}}},
    "letterSpacing": {"tight": {"$type":"dimension","$value":{"value":-0.5,"unit":"px"}}},
    "lineHeight": {"body": {"$type":"number","$value":1.5}},
    "weight": {"bold": {"$type":"number","$value":700}, "named": {"$type":"fontWeight","$value":"bold"}},
    "family": {"sans": {"$type":"fontFamily","$value":["Inter","Helvetica Neue","sans-serif"]}}
  },
  "borderWidth": {"none": {"$type":"dimension","$value":{"value":0,"unit":"px"}}, "thick": {"$type":"dimension","$value":{"value":6,"unit":"px"}}},
  "breakpoint": {"xl": {"$type":"dimension","$value":{"value":1440,"unit":"px"}}},
  "space": {
    "0": {"$type":"dimension","$value":{"value":0,"unit":"px"}},
    "4": {"$type":"dimension","$value":{"value":16,"unit":"px"}},
    "huge": {"$type":"dimension","$value":{"value":400,"unit":"px"}},
    "neg": {"$type":"dimension","$value":{"value":-8,"unit":"px"}},
    "em": {"$type":"dimension","$value":{"value":2,"unit":"em"}}
  },
  "border": {"dash": {"$type":"border","$value":{"color":{"colorSpace":"srgb","components":[0.9,0.1,0.1],"alpha":0.6},"width":{"value":48,"unit":"px"},
    "style":{"dashArray":[{"value":8,"unit":"px"},{"value":2,"unit":"px"}],"lineCap":"round"}}}},
  "stroke": {"dotted": {"$type":"strokeStyle","$value":"dotted"}},
  "type": {"display": {"$type":"typography","$value":{"fontFamily":["Georgia","serif"],"fontSize":{"value":56,"unit":"px"},"fontWeight":700,"letterSpacing":{"value":-1.4,"unit":"px"},"lineHeight":1.05}}},
  "opacity": {"disabled": {"$type":"number","$value":0.4}, "50": {"$type":"number","$value":50}},
  "zIndex": {"below": {"$type":"number","$value":-1}, "modal": {"$type":"number","$value":1400}},
  "scale": {"golden": {"$type":"number","$value":1.618}, "text": {"$type":"number","$value":"1;color:red"}},
  "duration": {"instant": {"$type":"duration","$value":{"value":0,"unit":"ms"}}, "slow": {"$type":"duration","$value":{"value":4,"unit":"s"}}},
  "ease": {"overshoot": {"$type":"cubicBezier","$value":[0.34,1.56,0.64,1]}},
  "transition": {"delayed": {"$type":"transition","$value":{"duration":{"value":600,"unit":"ms"},"delay":{"value":300,"unit":"ms"},"timingFunction":[0.2,0,0,1]}}},
  "untyped": {"note": {"$value":"<b>bold</b>"}}
}"##;

/// The preview of every token of [`EVERY_PREVIEW`] at both sizes, as the catalog ships it.
/// Run the test with `KENTO_UPDATE_SNAPSHOTS=1` to rewrite the file after a deliberate change.
#[test]
fn every_preview_matches_its_snapshot_at_both_sizes() {
    let html = catalog_of(&[("default", EVERY_PREVIEW)], 16.0);
    let payload = payload(&html);
    let tokens = payload["contexts"]["default"].as_object().expect("tokens");
    assert_eq!(tokens.len(), 36);
    let mut actual = String::new();
    for path in tokens.keys() {
        let _ = writeln!(actual, "## {path} · row\n{}", row_cell(&html, path, None));
        let id = preview_id(&payload, "default", path);
        let _ = writeln!(actual, "## {path} · inspector\n{}", template(&html, id));
    }
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/docs/preview_snapshots.txt"
    );
    if std::env::var_os("KENTO_UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(file, &actual).expect("snapshot file is writable");
    }
    let expected = include_str!("preview_snapshots.txt");
    for (actual, expected) in actual.lines().zip(expected.lines()) {
        assert_eq!(actual, expected);
    }
    assert_eq!(actual.lines().count(), expected.lines().count());
}

#[test]
fn the_payload_describes_tokens_and_not_how_to_draw_them() {
    let html = catalog_of(&[("default", EVERY_PREVIEW)], 16.0);
    let payload = payload(&html);
    let allowed = [
        "path",
        "group",
        "type",
        "cssVar",
        "cssValue",
        "description",
        "deprecated",
        "hex",
        "colorSpace",
        "preview",
        "aliasChain",
        "dependents",
        "snippets",
        "snippetNotes",
    ];
    for (path, token) in payload["contexts"]["default"].as_object().expect("tokens") {
        for key in token.as_object().expect("token").keys() {
            assert!(allowed.contains(&key.as_str()), "{path}: {key}");
        }
        // Every token points at a template that exists.
        let id = token["preview"].as_u64().expect("preview id");
        assert!(template(&html, id).starts_with("<div class=\"inspector-preview-card\">"));
    }
    // The script clones previews; it has no drawing code and reads no drawing data.
    for gone in [
        "renderInspectorPreview",
        "renderDimensionPreview",
        "renderMotionPreview",
        "renderZIndexPreview",
        "previewCss",
        "dimensionPx",
        "numberKind",
        "specimenStyle",
        "bezierSvg",
        "dataset.dur",
    ] {
        assert!(!script::CATALOG_JS.contains(gone), "{gone}");
    }
    assert!(script::CATALOG_JS.contains("tpl.content.cloneNode(true)"));
}

#[test]
fn identical_inspector_previews_are_stored_once() {
    let doc = r#"{"space": {
        "a": {"$type":"dimension","$value":{"value":16,"unit":"px"}},
        "b": {"$type":"dimension","$value":{"value":16,"unit":"px"}},
        "c": {"$type":"dimension","$value":{"value":24,"unit":"px"}}}}"#;
    let html = catalog_of(&[("light", doc), ("dark", doc)], 16.0);
    let payload = payload(&html);
    let id = |context: &str, path: &str| preview_id(&payload, context, path);
    assert_eq!(id("light", "space.a"), id("light", "space.b"));
    assert_eq!(id("light", "space.a"), id("dark", "space.a"));
    assert_ne!(id("light", "space.a"), id("light", "space.c"));
    // Six tokens across two contexts, two distinct previews.
    assert_eq!(html.matches("<template id=\"pv-").count(), 2);
    assert_eq!(html.matches("</template>").count(), 2);
}

#[test]
fn each_context_gets_its_own_previews() {
    let light = r##"{
      "color": {"brand": {"$type":"color","$value":{"colorSpace":"srgb","components":[0.145,0.388,0.922],"hex":"#2563eb"}}},
      "radius": {"md": {"$type":"dimension","$value":{"value":8,"unit":"px"}}},
      "zIndex": {"base": {"$type":"number","$value":0}, "modal": {"$type":"number","$value":1400}, "toast": {"$type":"number","$value":1700}}
    }"##;
    let dark = r##"{
      "color": {"brand": {"$type":"color","$value":{"colorSpace":"srgb","components":[0.38,0.65,0.98],"hex":"#60a5fa"}},
                "night": {"$type":"color","$value":{"colorSpace":"srgb","components":[0.1,0.1,0.3],"hex":"#1a1a4d"}}},
      "radius": {"md": {"$type":"dimension","$value":{"value":12,"unit":"px"}}},
      "zIndex": {"base": {"$type":"number","$value":0}, "modal": {"$type":"number","$value":2000}, "toast": {"$type":"number","$value":1700}}
    }"##;
    let html = catalog_of(&[("light", light), ("dark", dark)], 16.0);
    let payload = payload(&html);
    let card = |context: &str, path: &str| template(&html, preview_id(&payload, context, path));

    // The row and the inspector of each context show that context's value.
    assert!(row_cell(&html, "color.brand", Some("light")).contains("background:#2563eb"));
    assert!(row_cell(&html, "color.brand", Some("dark")).contains("background:#60a5fa"));
    assert!(card("light", "color.brand").contains("background:#2563eb"));
    assert!(card("dark", "color.brand").contains("background:#60a5fa"));
    assert!(row_cell(&html, "radius.md", Some("light")).contains("border-radius:8.0px"));
    assert!(row_cell(&html, "radius.md", Some("dark")).contains("border-radius:12.0px"));
    assert!(card("dark", "radius.md").contains("border-radius: 12px"));

    // A token of one context only has a row and a preview there.
    assert!(payload["contexts"]["light"]["color.night"].is_null());
    assert!(card("dark", "color.night").contains("background:#1a1a4d"));

    // Layers are ranked within their own context: the modal is above the toast in dark.
    assert!(card("light", "zIndex.modal").contains("2 of 3 from the top"));
    assert!(card("dark", "zIndex.modal").contains("1 of 3 from the top"));
    // The toast did not change, but its neighbours did.
    assert!(card("light", "zIndex.toast").contains("<span>1400</span>"));
    assert!(card("dark", "zIndex.toast").contains("<span>2000</span>"));
    // A token that is the same in both contexts shares one preview.
    assert_eq!(
        preview_id(&payload, "light", "zIndex.base") == preview_id(&payload, "dark", "zIndex.base"),
        card("light", "zIndex.base") == card("dark", "zIndex.base")
    );
}

#[test]
fn previews_follow_the_docs_target_rem_base() {
    let doc = r#"{"space": {"rem": {"$type":"dimension","$value":{"value":2,"unit":"rem"}}}}"#;
    let default = catalog_of(&[("default", doc)], 16.0);
    assert!(row_cell(&default, "space.rem", None).contains("style=\"width:32px\""));
    let compact = catalog_of(&[("default", doc)], 10.0);
    assert!(row_cell(&compact, "space.rem", None).contains("style=\"width:20px\""));
    assert!(template(&compact, 0).contains("style=\"width:20px\""));
}

/// A small deterministic generator: the property test below must not depend on a seed
/// from outside or on another crate.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n as u64)).unwrap_or(0)
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }

    /// An arbitrary string, biased towards what breaks out of HTML, CSS and JSON.
    fn string(&mut self) -> String {
        const PIECES: &[&str] = &[
            "<kx>",
            "</kx>",
            "<kx onload=kx()>",
            "</template>",
            "</script>",
            "</style>",
            "<!--",
            "-->",
            "<template>",
            "\"",
            "'",
            "`",
            ";",
            ":",
            "}",
            "{",
            ")",
            "(",
            "\\",
            "/*",
            "*/",
            "&",
            "&quot;",
            "&#59;",
            "&lt;kx&gt;",
            " kxattr=\"1\"",
            ";kxprop:1",
            "\";kxprop:1;\"",
            "');kxprop:1;('",
            "url(kx)",
            "!important",
            "\n",
            "\t",
            "\u{0}",
            "\u{2028}",
            "é",
            "色",
            "🙂",
            " ",
            "red",
            "#fff",
            "1px",
            "var(--kx)",
            "expression(kx)",
            "@import",
            "]]>",
            "\\\"",
            "\\3b ",
            "x",
        ];
        let mut out = String::new();
        for _ in 0..=self.below(6) {
            if self.below(4) == 0 {
                out.push(
                    char::from_u32(32 + u32::try_from(self.below(95)).unwrap_or(0)).unwrap_or('x'),
                );
            } else {
                out.push_str(self.pick(PIECES));
            }
        }
        out
    }

    fn json_string(&mut self) -> String {
        serde_json::to_string(&self.string()).expect("a string is JSON")
    }

    fn number(&mut self) -> String {
        self.pick(&[
            "0", "-1", "0.5", "1", "1.5", "8", "64", "700", "1e9", "-1e9", "1e-9", "9999",
        ])
        .to_owned()
    }

    fn color(&mut self) -> String {
        let hex = if self.below(2) == 0 {
            format!(",\"hex\":{}", self.json_string())
        } else {
            String::new()
        };
        format!(
            r#"{{"colorSpace":"srgb","components":[{},{},{}],"alpha":{}{hex}}}"#,
            self.number(),
            self.number(),
            self.number(),
            self.number()
        )
    }

    fn dimension(&mut self) -> String {
        format!(
            r#"{{"value":{},"unit":"{}"}}"#,
            self.number(),
            self.pick(&["px", "rem"])
        )
    }

    fn duration(&mut self) -> String {
        format!(
            r#"{{"value":{},"unit":"{}"}}"#,
            self.number(),
            self.pick(&["ms", "s"])
        )
    }

    fn families(&mut self) -> String {
        if self.below(2) == 0 {
            self.json_string()
        } else {
            format!("[{},{}]", self.json_string(), self.json_string())
        }
    }

    fn bezier(&mut self) -> String {
        format!("[0.5,{},0.5,{}]", self.number(), self.number())
    }

    /// A token: sometimes valid with hostile strings wherever a string is allowed,
    /// sometimes a bare string where a structured value belongs.
    fn token(&mut self) -> String {
        let token_type = self.pick(&[
            "color",
            "gradient",
            "shadow",
            "dimension",
            "border",
            "strokeStyle",
            "typography",
            "fontFamily",
            "fontWeight",
            "number",
            "duration",
            "cubicBezier",
            "transition",
        ]);
        let value = if self.below(3) == 0 {
            self.json_string()
        } else {
            match token_type {
                "color" => self.color(),
                "gradient" => format!(
                    r#"[{{"color":{},"position":0}},{{"color":{},"position":{}}}]"#,
                    self.color(),
                    self.color(),
                    self.number()
                ),
                "shadow" => format!(
                    r#"{{"color":{},"offsetX":{},"offsetY":{},"blur":{},"spread":{}}}"#,
                    self.color(),
                    self.dimension(),
                    self.dimension(),
                    self.dimension(),
                    self.dimension()
                ),
                "dimension" => self.dimension(),
                "border" => format!(
                    r#"{{"color":{},"width":{},"style":"{}"}}"#,
                    self.color(),
                    self.dimension(),
                    self.pick(&["solid", "dashed", "dotted", "double"])
                ),
                "strokeStyle" => format!(
                    r#"{{"dashArray":[{},{}],"lineCap":"round"}}"#,
                    self.dimension(),
                    self.dimension()
                ),
                "typography" => format!(
                    r#"{{"fontFamily":{},"fontSize":{},"fontWeight":{},"letterSpacing":{},"lineHeight":{}}}"#,
                    self.families(),
                    self.dimension(),
                    self.pick(&["400", "700", "\"bold\""]),
                    self.dimension(),
                    self.number()
                ),
                "fontFamily" => self.families(),
                "fontWeight" => self
                    .pick(&["100", "400", "\"bold\"", "\"black\""])
                    .to_owned(),
                "number" => self.number(),
                "duration" => self.duration(),
                "cubicBezier" => self.bezier(),
                _ => format!(
                    r#"{{"duration":{},"delay":{},"timingFunction":{}}}"#,
                    self.duration(),
                    self.duration(),
                    self.bezier()
                ),
            }
        };
        let description = self.json_string();
        let deprecated = match self.below(3) {
            0 => format!(",\"$deprecated\":{}", self.json_string()),
            1 => ",\"$deprecated\":true".to_owned(),
            _ => String::new(),
        };
        // Sometimes no `$type` at all.
        let type_field = if self.below(8) == 0 {
            String::new()
        } else {
            format!("\"$type\":\"{token_type}\",")
        };
        format!(r#"{{{type_field}"$value":{value},"$description":{description}{deprecated}}}"#)
    }

    /// A document whose group names give tokens every role the previews know.
    fn document(&mut self) -> String {
        const GROUPS: &[&str] = &[
            "color",
            "blur",
            "radius",
            "fontSize",
            "letterSpacing",
            "lineHeight",
            "borderWidth",
            "breakpoint",
            "space",
            "opacity",
            "zIndex",
            "fontWeight",
            "motion",
            "misc",
        ];
        let mut groups = std::collections::BTreeMap::<&str, Vec<String>>::new();
        for index in 0..12 {
            // Names may carry markup too; `.`, `{`, `}` and a leading `$` are not names.
            let name: String = self
                .string()
                .chars()
                .filter(|c| !matches!(c, '.' | '{' | '}' | '$'))
                .collect();
            let name = serde_json::to_string(&format!("t{index}{name}")).expect("name");
            let token = self.token();
            groups
                .entry(self.pick(GROUPS))
                .or_default()
                .push(format!("{name}:{token}"));
        }
        let mut body: Vec<String> = groups
            .iter()
            .map(|(group, tokens)| format!("\"{group}\":{{{}}}", tokens.join(",")))
            .collect();
        // A token at the top level is its own group: its name reaches the navigation,
        // the section heading and the section id.
        for index in 0..2 {
            let name: String = self
                .string()
                .chars()
                .filter(|c| !matches!(c, '.' | '{' | '}' | '$'))
                .collect();
            let name = serde_json::to_string(&format!("g{index}{name}")).expect("name");
            body.push(format!("{name}:{}", self.token()));
        }
        format!("{{{}}}", body.join(","))
    }
}

/// Whatever strings a token file holds (values, descriptions, deprecation messages, font
/// names, hex fallbacks, token names), the document's markup is only what the generator
/// wrote: no element or attribute of the token's making, and no `style` declaration
/// outside the listed properties.
#[test]
fn arbitrary_token_text_never_becomes_markup_or_style() {
    let allowed: Vec<&str> = Prop::ALL.iter().map(|prop| prop.name()).collect();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut styles_seen, mut drawn) = (0_usize, 0_usize);
    for round in 0..150 {
        let light = rng.document();
        let dark = rng.document();
        let html = if round % 3 == 0 {
            catalog_of(&[("light", &light), ("dark", &dark)], 16.0)
        } else {
            catalog_of(&[("default", &light)], 16.0)
        };
        let context = format!("round {round}\n{light}\n{dark}");

        // The payload is one intact JSON block and every preview one intact template.
        let payload = payload(&html);
        assert_eq!(html.matches("<script").count(), 2, "{context}");
        assert_eq!(html.matches("</script>").count(), 2, "{context}");
        let markup = markup_of(&html);
        assert_eq!(
            markup.matches("<template id=\"pv-").count(),
            markup.matches("</template>").count(),
            "{context}"
        );
        assert_eq!(
            markup.matches("<template").count(),
            markup.matches("<template id=\"pv-").count(),
            "{context}"
        );
        for tokens in payload["contexts"].as_object().expect("contexts").values() {
            for token in tokens.as_object().expect("tokens").values() {
                let id = token["preview"].as_u64().expect("preview id");
                assert!(
                    markup.contains(&format!("<template id=\"pv-{id}\">")),
                    "{context}"
                );
            }
        }

        // No element, attribute or comment of the tokens' making.
        for leaked in [
            "<kx",
            "</kx",
            "kxattr=\"",
            "<!--",
            "<style",
            "<script",
            "]]>",
        ] {
            assert!(!markup.contains(leaked), "{leaked} in {context}");
        }

        // Every style declaration sets a listed property, and nothing else.
        for style in attributes(&markup, "style") {
            styles_seen += 1;
            for property in style_properties(&style) {
                assert!(
                    allowed.contains(&property.as_str()),
                    "`{property}` in `{style}`\n{context}"
                );
            }
            // Token text only ever appears inside a CSS string (a font-family name).
            let code = outside_strings(&style);
            for hostile in ["kx", "url(", "expression(", "!important", "@import", "/*"] {
                assert!(!code.contains(hostile), "{hostile} in `{style}`\n{context}");
            }
        }
        drawn += markup.matches("<template id=\"pv-").count()
            - markup.matches("class=\"preview-code\"").count();
    }
    // The generator really produced drawn previews, not only text fallbacks.
    assert!(styles_seen > 2000, "{styles_seen}");
    assert!(drawn > 500, "{drawn}");
}

#[test]
fn style_properties_are_read_the_way_a_browser_reads_them() {
    assert_eq!(
        style_properties("font-family:\"a;b:c\", serif;font-size:15px"),
        ["font-family", "font-size"]
    );
    assert_eq!(
        style_properties("background:color(srgb 0 0 0 / 0.5);opacity:0.4"),
        ["background", "opacity"]
    );
    assert_eq!(
        style_properties("font-family:\"x\\\";y:1\";width:1px"),
        ["font-family", "width"]
    );
    assert_eq!(style_properties("width:1px;kxprop:1"), ["width", "kxprop"]);
}

/// A lenient color that is not ASCII hex used to panic in the color parser, whose hex pairs
/// are sliced by byte: six and eight bytes after `#`, with a three-byte character inside.
#[test]
fn a_lenient_color_with_multibyte_text_is_shown_as_text() {
    let doc = r##"{"color": {
        "six": {"$type":"color","$value":"#a色bc"},
        "eight": {"$type":"color","$value":"#a色bcde"},
        "ok": {"$type":"color","$value":"#16a34a"}}}"##;
    let html = catalog_of(&[("default", doc)], 16.0);
    let payload = payload(&html);
    for (path, text) in [("color.six", "#a色bc"), ("color.eight", "#a色bcde")] {
        assert_eq!(
            row_cell(&html, path, None),
            format!("<span class=\"num-pill\" title=\"{text}\">{text}</span>")
        );
        let card = template(&html, preview_id(&payload, "default", path));
        assert!(
            card.contains(&format!("<code class=\"preview-code\">{text}</code>")),
            "{card}"
        );
        assert!(!card.contains("style="), "{card}");
    }
    assert!(row_cell(&html, "color.ok", None).contains("class=\"mini-swatch\""));
}

/// `<!--` followed by `<script` puts the HTML parser in a state where `</script>` no longer
/// ends the data block, which would swallow the page script.
#[test]
fn the_payload_survives_text_that_opens_a_comment_and_a_script() {
    let description = "HTML comments start with <!-- and script elements with <script>.";
    let doc = format!(
        r#"{{"space": {{"a": {{"$type":"dimension","$value":{{"value":4,"unit":"px"}},
            "$description":{}}}}}}}"#,
        serde_json::to_string(description).expect("json")
    );
    let html = catalog_of(&[("default", &doc)], 16.0);
    // `payload` asserts that the block holds no raw `<` at all.
    let payload = payload(&html);
    assert_eq!(
        payload["contexts"]["default"]["space.a"]["description"],
        serde_json::json!(description)
    );
    assert!(
        html.contains(
            "HTML comments start with \\u003c!-- and script elements with \\u003cscript>."
        )
    );
    // Outside the block the description is escaped as text, and the page script follows.
    assert!(!html.contains("<!-- and script"));
    assert!(html.contains("&lt;!-- and script elements with &lt;script&gt;."));
    assert_eq!(html.matches("<script").count(), 2);
    assert!(html.contains("</script>\n<script>"));
}

/// U+0000 cannot be written in HTML. In markup it is shown as U+FFFD; the payload keeps it.
#[test]
fn a_nul_in_token_text_never_reaches_the_markup_but_stays_in_the_payload() {
    let json = r##"{
        "a\u0000b": {
            "$type": "fontFamily",
            "$value": "Fo\u0000nt",
            "$description": "de\u0000scription"
        },
        "c": { "$type": "color", "$value": "#00\u00000000" }
    }"##;
    let html = catalog_of(&[("li\u{0}ght", json), ("dark", json)], 16.0);
    assert!(!html.contains('\0'), "raw NUL in the document");
    let markup = markup_of(&html);
    assert!(
        markup.contains("de\u{FFFD}scription"),
        "description not shown"
    );
    assert!(markup.contains("a\u{FFFD}b"), "path not shown");

    // The payload is JSON, where the character has an escape: nothing is lost.
    let text = payload(&html).to_string();
    for exact in [
        r"de\u0000scription",
        r"a\u0000b",
        r"Fo\u0000nt",
        r"li\u0000ght",
    ] {
        assert!(text.contains(exact), "payload lost {exact}");
    }
}

#[test]
fn shadow_lengths_follow_the_rem_base_in_the_preview_only() {
    let doc = r#"{"shadow": {"mixed": {"$type":"shadow","$value":{
        "color":{"colorSpace":"srgb","components":[0,0,0],"alpha":0.5},
        "offsetX":{"value":1,"unit":"rem"},"offsetY":{"value":2,"unit":"px"},
        "blur":{"value":2,"unit":"rem"},"spread":{"value":-0.5,"unit":"rem"}}}}}"#;
    for (rem_base, drawn) in [
        (
            16.0,
            "box-shadow:16px 2px 32px -8px color(srgb 0 0 0 / 0.5)",
        ),
        (
            10.0,
            "box-shadow:10px 2px 20px -5px color(srgb 0 0 0 / 0.5)",
        ),
    ] {
        let html = catalog_of(&[("default", doc)], rem_base);
        let payload = payload(&html);
        let row = row_cell(&html, "shadow.mixed", None);
        assert!(row.contains(&format!("style=\"{drawn}\"")), "{row}");
        let card = template(&html, preview_id(&payload, "default", "shadow.mixed"));
        assert_eq!(
            card.matches(&format!("style=\"{drawn}\"")).count(),
            2,
            "{card}"
        );
        // The value shown, searched and copied keeps the token's own units.
        let value = "1rem 2px 2rem -0.5rem color(srgb 0 0 0 / 0.5)";
        assert_eq!(
            payload["contexts"]["default"]["shadow.mixed"]["cssValue"],
            serde_json::json!(value)
        );
        assert!(html.contains(&format!("<td class=\"cell-val\">{value}</td>")));
    }
}

#[test]
fn the_plugin_generator_uses_its_target_rem_base() {
    let doc = r#"{"space": {"rem": {"$type":"dimension","$value":{"value":2,"unit":"rem"}}}}"#;
    let parsed = kento_parser::parse_str(doc, None);
    let resolved = resolve(doc);
    let bar = |rem_base: f64| {
        let target = kento_core::TargetConfig {
            rem_base,
            ..kento_core::TargetConfig::default()
        };
        let ctx = GenerateContext {
            graph: &parsed.graph,
            resolved: &resolved,
            target: &target,
        };
        let files = DocsGenerator.generate(&ctx).expect("docs generate");
        row_cell(&files[0].contents, "space.rem", None)
    };
    assert!(bar(16.0).contains("style=\"width:32px\""));
    assert!(bar(10.0).contains("style=\"width:20px\""));
}
