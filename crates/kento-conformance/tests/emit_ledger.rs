//! Emission ledger: generators record what they actually write, and one check runs over it.
//!
//! Each fixture is a two-context resolver project (`light` default, `dark` override) built
//! through the real pipeline. Legal layouts must keep building; genuine collisions must fail
//! before anything is written, with a diagnostic that names both paths, the target, the file,
//! the scope and `exclude`.

use kento_compiler::{
    AuditOptions, AuditRule, BuildOutput, Collision, CollisionKind, CollisionReport, CompileError,
    NameRule, audit_sources, build_audit_manifest, build_targets, check_project,
    render_html_catalog, write_build, write_outputs,
};
use kento_core::Config;
use kento_mcp::McpServer;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

fn number(value: f64) -> Value {
    json!({ "$type": "number", "$value": value })
}

fn color(l: f64) -> Value {
    json!({ "$type": "color", "$value": { "colorSpace": "srgb", "components": [l, l, l] } })
}

fn shadow() -> Value {
    let px = |v: f64| json!({ "value": v, "unit": "px" });
    json!({ "$type": "shadow", "$value": {
        "color": { "colorSpace": "srgb", "components": [0, 0, 0] },
        "offsetX": px(0.0), "offsetY": px(1.0), "blur": px(2.0), "spread": px(0.0)
    } })
}

static PROJECT_ID: AtomicUsize = AtomicUsize::new(0);

struct Project {
    dir: PathBuf,
}

impl Project {
    /// `base` always applies; `dark` is layered on in `theme=dark`.
    fn themed(label: &str, base: &Value, dark: &Value, targets: &str) -> Self {
        let id = PROJECT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kento-ledger-{label}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let resolver = json!({
            "version": "2025.10",
            "name": "ledger",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": { "theme": { "default": "light", "contexts": {
                "light": [], "dark": [{ "$ref": "dark.tokens.json" }]
            } } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
        });
        let toml = format!(
            "[project]\nname = \"ledger\"\nresolver = \"system.resolver.json\"\n\n[validation]\nstrict = false\n{targets}"
        );
        for (name, contents) in [
            ("kento.toml", toml),
            ("system.resolver.json", resolver.to_string()),
            ("base.tokens.json", base.to_string()),
            ("dark.tokens.json", dark.to_string()),
        ] {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        Self { dir }
    }

    fn flat(label: &str, base: &Value, targets: &str) -> Self {
        Self::themed(label, base, &json!({}), targets)
    }

    fn build(&self) -> Result<BuildOutput, CompileError> {
        let (config, base_dir) = Config::load_or_discover(Some(&self.dir)).expect("load config");
        let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
        assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
        build_targets(&config, &check, &base_dir)
    }

    fn collisions(&self) -> Vec<Collision> {
        match self.build() {
            Err(CompileError::Collisions(report)) => {
                // Generation is in memory: a failed build has written nothing.
                assert!(
                    !self.dir.join("out").exists(),
                    "collision build wrote output"
                );
                let text = report.to_string();
                assert!(text.contains("no files were written"), "{text}");
                report.0
            }
            Err(other) => panic!("expected collisions, got error: {other}"),
            Ok(_) => panic!("expected collisions, build succeeded"),
        }
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn default_file(plugin: &str) -> &'static str {
    match plugin {
        "css" | "tailwind" => "tokens.css",
        "scss" => "tokens.scss",
        "lit" => "tokens.js",
        "flutter" => "tokens.dart",
        "swift" => "Tokens.swift",
        "kotlin" => "Tokens.kt",
        "android-xml" => "values/tokens.xml",
        "xcassets" => "Tokens.xcassets",
        "docs" => "index.html",
        "json" => "tokens.json",
        _ => "tokens.ts",
    }
}

/// `[targets.<plugin>]` with `contexts = true` and an output under `out/<plugin>/`.
fn target(plugin: &str, extra: &str) -> String {
    format!(
        "\n[targets.{plugin}]\nplugin = \"{plugin}\"\noutput = \"out/{plugin}/{}\"\ncontexts = true\n{extra}\n",
        default_file(plugin)
    )
}

fn targets(plugins: &[&str]) -> String {
    plugins.iter().map(|p| target(p, "")).collect()
}

fn file<'a>(build: &'a BuildOutput, suffix: &str) -> &'a str {
    build
        .files
        .iter()
        .find(|f| f.path.to_string_lossy().ends_with(suffix))
        .map_or_else(
            || panic!("no output file ending in {suffix}"),
            |f| f.contents.as_str(),
        )
}

/// Asserts one collision of `kind` in `target` names both token paths, the file, a scope
/// containing `scope`, and points at `exclude`.
fn assert_collision(
    found: &[Collision],
    kind: CollisionKind,
    target: &str,
    scope: &str,
    paths: [&str; 2],
) {
    let hit = found
        .iter()
        .find(|c| {
            c.kind == kind
                && c.target == target
                && c.scope.contains(scope)
                && paths.iter().all(|p| c.paths.iter().any(|q| q == p))
        })
        .unwrap_or_else(|| panic!("no {kind:?} collision for {paths:?} in {target}: {found:#?}"));
    let text = hit.to_string();
    for needle in [paths[0], paths[1], target, scope, "exclude"] {
        assert!(text.contains(needle), "diagnostic lacks '{needle}': {text}");
    }
    let file = hit.file.to_string_lossy();
    assert!(!file.is_empty() && text.contains(&*file), "{text}");
}

fn catalog(html: &str) -> Value {
    let start = html
        .find("{\"defaultContext\"")
        .expect("catalog payload present");
    let end = html[start..].find("</script>").expect("payload end") + start;
    serde_json::from_str(&html[start..end].replace("<\\/", "</")).expect("catalog JSON")
}

fn catalog_token<'a>(payload: &'a Value, context: &str, path: &str) -> &'a Value {
    &payload["contexts"][context][path]
}

// ---------------------------------------------------------------------------------------------
// Legal layouts keep building (byte identity is covered by the golden comparison)
// ---------------------------------------------------------------------------------------------

#[test]
fn flutter_static_member_next_to_theme_field_is_legal() {
    let project = Project::themed(
        "flutter-scopes",
        &json!({ "a-b": number(1.0), "a": { "b": number(2.0) } }),
        &json!({ "a-b": number(3.0) }),
        &targets(&["flutter"]),
    );
    let build = project.build().expect("independent classes do not collide");
    let dart = file(&build, "tokens.dart");
    assert!(dart.contains("static const double aB = 2.0;"), "{dart}");
    assert!(dart.contains("final double aB;"), "{dart}");

    let scopes: Vec<&str> = build
        .ledger
        .records()
        .iter()
        .filter(|r| r.name == "aB")
        .map(|r| &*r.scope.label)
        .collect();
    assert_eq!(scopes, ["class KentoTokens", "class KentoTheme"]);
}

#[test]
fn tailwind_type_change_between_modes_is_legal() {
    let project = Project::themed(
        "tw-types",
        &json!({ "x": number(1.0) }),
        &json!({ "x": color(0.0) }),
        &targets(&["tailwind"]),
    );
    let build = project.build().expect("one path may take two names");
    let css = file(&build, "tokens.css");
    assert!(css.contains("--x: 1;"), "{css}");
    assert!(css.contains("--color-x:"), "{css}");
    let names: Vec<(&str, bool)> = build
        .ledger
        .records()
        .iter()
        .map(|r| (r.name.as_str(), r.is_base()))
        .collect();
    assert_eq!(names, [("--x", true), ("--color-x", false)]);
}

/// Each split file's theme maps hold that group's tokens only (they used to repeat every
/// token of the target in every file).
#[test]
fn split_scss_theme_maps_hold_their_own_group() {
    let project = Project::themed(
        "split-scss",
        &json!({ "a": number(1.0), "b": number(2.0) }),
        &json!({ "b": number(3.0) }),
        &target("scss", "split_by_group = true"),
    );
    let build = project.build().expect("split scss builds");
    for (name, own, other) in [
        ("a.scss", "'a': 1", "'b': 3"),
        ("b.scss", "'b': 3", "'a': 1"),
    ] {
        let scss = file(&build, name);
        let themes = &scss[scss.find("$kento-themes").expect("theme map")..];
        assert!(themes.contains(own) && !themes.contains(other), "{scss}");
    }
}

/// A token only `dark` defines is written in its group's file (it used to be dropped); a
/// dark-only group has no file and is covered by `a8_*` in `batch_a_regressions.rs`.
#[test]
fn split_css_with_dark_only_tokens_is_legal() {
    let project = Project::themed(
        "split-css",
        &json!({ "a": { "foo": number(1.0) } }),
        &json!({ "a": { "bar": number(2.0) } }),
        &target("css", "split_by_group = true"),
    );
    let build = project.build().expect("split css builds");
    assert_eq!(build.files.len(), 1);
    let css = file(&build, "a.css");
    assert!(
        css.contains("--a-foo: 1;") && css.contains("--a-bar: 2;"),
        "{css}"
    );
}

#[test]
fn same_path_repeated_across_modes_and_fallback_blocks_is_legal() {
    let wide = |l: f64| json!({ "$type": "color", "$value": { "colorSpace": "oklch", "components": [l, 0.2, 30] } });
    let project = Project::themed(
        "repeats",
        &json!({ "a": wide(0.6), "b": number(1.0) }),
        &json!({ "a": wide(0.4), "b": number(2.0) }),
        &["css", "tailwind", "scss", "lit"]
            .iter()
            .map(|p| {
                target(
                    p,
                    "gamut_fallbacks = true\nforced_colors = true\nmixins = true",
                )
            })
            .collect::<String>(),
    );
    let build = project.build().expect("repeats are one declaration");
    let css = file(&build, "out/css/tokens.css");
    assert!(
        css.matches("--a:").count() >= 4,
        "base, dark and two fallback blocks: {css}"
    );
    assert_eq!(build.ledger.check(), Vec::<Collision>::new());
    let record = build
        .ledger
        .records()
        .iter()
        .find(|r| &*r.target == "css" && r.name == "--a")
        .expect("css record");
    assert_eq!(
        record
            .contexts
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<_>>(),
        ["", "theme=dark"]
    );
}

#[test]
fn leaf_next_to_group_is_promoted_not_rejected() {
    let project = Project::flat(
        "promotion",
        &json!({ "color": { "a": { "$root": color(1.0), "b": color(0.0) } } }),
        &targets(&["tailwind-v3", "panda", "vanilla-extract"]),
    );
    let build = project.build().expect("promotion keeps both tokens");
    let keys = |target: &str| -> Vec<&str> {
        build
            .ledger
            .records()
            .iter()
            .filter(|r| &*r.target == target && r.scope.rule == NameRule::Nested && r.is_base())
            .map(|r| r.name.as_str())
            .collect()
    };
    assert_eq!(keys("tailwind-v3"), ["a.DEFAULT", "a.b"]);
    assert_eq!(keys("panda"), ["a.DEFAULT", "a.b"]);
    assert!(keys("vanilla-extract").contains(&"color.a.default"));
    let panda: Vec<_> = build
        .ledger
        .records()
        .iter()
        .filter(|r| &*r.target == "panda")
        .filter_map(|r| r.access.as_deref())
        .collect();
    assert_eq!(panda, ["token(\"colors.a\")", "token(\"colors.a.b\")"]);
}

// ---------------------------------------------------------------------------------------------
// Genuine collisions fail before anything is written
// ---------------------------------------------------------------------------------------------

#[test]
fn kebab_and_nested_paths_collide_in_css_tailwind_and_scss() {
    let project = Project::flat(
        "dash-dot",
        &json!({ "a": { "b-c": number(1.0), "b": { "c": number(2.0) } } }),
        &targets(&["css", "tailwind", "scss"]),
    );
    let found = project.collisions();
    let paths = ["a.b-c", "a.b.c"];
    assert_collision(
        &found,
        CollisionKind::Name,
        "css",
        "CSS custom properties",
        paths,
    );
    assert_collision(
        &found,
        CollisionKind::Name,
        "tailwind",
        "CSS custom properties",
        paths,
    );
    assert_collision(
        &found,
        CollisionKind::Name,
        "scss",
        "Sass module variables",
        paths,
    );
    assert!(found[0].to_string().contains("--a-b-c") || found[0].to_string().contains("$a-b-c"));
}

#[test]
fn shadow_and_elevation_collide_in_tailwind_and_unocss() {
    let project = Project::flat(
        "shadow",
        &json!({ "shadow": { "sm": shadow() }, "elevation": { "sm": shadow() } }),
        &targets(&["tailwind", "unocss"]),
    );
    let found = project.collisions();
    let paths = ["elevation.sm", "shadow.sm"];
    assert_collision(
        &found,
        CollisionKind::Name,
        "tailwind",
        "CSS custom properties",
        paths,
    );
    assert_collision(
        &found,
        CollisionKind::Name,
        "unocss",
        "theme.boxShadow",
        paths,
    );
}

#[test]
fn swift_kotlin_and_flutter_reject_duplicate_camel_case_members() {
    let project = Project::flat(
        "camel",
        &json!({ "a-b": { "c": number(1.0) }, "a": { "b-c": number(2.0) } }),
        &targets(&["swift", "kotlin", "flutter"]),
    );
    let found = project.collisions();
    let paths = ["a-b.c", "a.b-c"];
    assert_collision(
        &found,
        CollisionKind::Name,
        "swift",
        "enum KentoTokens",
        paths,
    );
    assert_collision(
        &found,
        CollisionKind::Name,
        "kotlin",
        "object KentoTokens",
        paths,
    );
    assert_collision(
        &found,
        CollisionKind::Name,
        "flutter",
        "class KentoTokens",
        paths,
    );
    assert!(found.iter().all(|c| c.name == "aBC"), "{found:#?}");
}

#[test]
fn sass_treats_dash_and_underscore_as_one_variable() {
    let project = Project::flat(
        "sass-eq",
        &json!({ "a-b": number(1.0), "a_b": number(2.0) }),
        &targets(&["scss"]),
    );
    let found = project.collisions();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_collision(
        &found,
        CollisionKind::Name,
        "scss",
        "Sass module variables",
        ["a-b", "a_b"],
    );
    let text = found[0].to_string();
    assert!(text.contains("$a-b") && text.contains("$a_b"), "{text}");
}

#[test]
fn reserved_helper_names_are_rejected() {
    let sass = Project::flat(
        "sass-reserved",
        &json!({ "kento-tokens": number(3.0), "kento_themes": number(4.0) }),
        &targets(&["scss"]),
    );
    let found = sass.collisions();
    assert_eq!(found.len(), 2, "{found:#?}");
    for (c, path) in found.iter().zip(["kento-tokens", "kento_themes"]) {
        assert_eq!(c.kind, CollisionKind::Reserved);
        let text = c.to_string();
        for needle in [
            path,
            "scss",
            "Sass module variables",
            "reserved",
            "exclude",
            "tokens.scss",
        ] {
            assert!(text.contains(needle), "diagnostic lacks '{needle}': {text}");
        }
    }

    let flutter = Project::themed(
        "flutter-reserved",
        &json!({ "light": number(1.0), "copy-with": number(1.0) }),
        &json!({ "light": number(2.0), "copy-with": number(2.0) }),
        &targets(&["flutter"]),
    );
    let found = flutter.collisions();
    assert_eq!(found.len(), 2, "{found:#?}");
    for c in &found {
        assert_eq!(c.kind, CollisionKind::Reserved);
        assert_eq!(c.scope, "class KentoTheme");
        assert!(c.to_string().contains("exclude"));
    }
    assert!(
        found
            .iter()
            .any(|c| c.name == "light" && c.detail.contains("static"))
    );
    assert!(found.iter().any(|c| c.name == "copyWith"));

    // A static (non-varying) `light` lives in `KentoTokens` and collides with nothing.
    let invariant = Project::flat(
        "flutter-static-light",
        &json!({ "light": number(1.0) }),
        &targets(&["flutter"]),
    );
    invariant.build().expect("static light is legal");
}

#[test]
fn split_groups_and_targets_cannot_share_an_output_file() {
    let split = Project::flat(
        "split-dupe",
        &json!({ "A": { "x": number(1.0) }, "a": { "y": number(2.0) } }),
        &target("css", "split_by_group = true"),
    );
    let found = split.collisions();
    assert_eq!(found.len(), 1, "{found:#?}");
    let c = &found[0];
    assert_eq!(c.kind, CollisionKind::File);
    let text = c.to_string();
    for needle in ["A.x", "a.y", "css", "a.css", "split group", "exclude"] {
        assert!(text.contains(needle), "diagnostic lacks '{needle}': {text}");
    }

    let shared = Project::flat(
        "same-output",
        &json!({ "a": number(1.0) }),
        "\n[targets.one]\nplugin = \"css\"\noutput = \"out/tokens.css\"\n\n[targets.two]\nplugin = \"tailwind\"\noutput = \"out/tokens.css\"\n",
    );
    let found = shared.collisions();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].kind, CollisionKind::File);
    let text = found[0].to_string();
    for needle in ["'one'", "'two'", "tokens.css", "output", "exclude"] {
        assert!(text.contains(needle), "diagnostic lacks '{needle}': {text}");
    }
}

#[test]
fn promoted_leaf_never_overwrites_a_subtree() {
    let project = Project::flat(
        "loss",
        &json!({ "a": { "DEFAULT": { "b": color(0.0) } }, "color": { "a": color(1.0) } }),
        &targets(&["panda", "tailwind-v3"]),
    );
    let found = project.collisions();
    let paths = ["a.DEFAULT.b", "color.a"];
    assert_collision(
        &found,
        CollisionKind::LeafGroup,
        "panda",
        "tokens.colors",
        paths,
    );
    assert_collision(
        &found,
        CollisionKind::LeafGroup,
        "tailwind-v3",
        "theme.extend.colors",
        paths,
    );
    assert!(found.iter().all(|c| c.name == "a.DEFAULT"), "{found:#?}");
}

#[test]
fn panda_rejects_a_group_named_like_its_value_sentinel() {
    let tokens = json!({ "color": { "a": { "value": color(1.0), "z": color(0.0) } } });
    let panda = Project::flat("pval", &tokens, &targets(&["panda"]));
    let found = panda.collisions();
    assert_collision(
        &found,
        CollisionKind::LeafGroup,
        "panda",
        "tokens.colors",
        ["color.a.value", "color.a.z"],
    );

    // Tailwind v3 values are plain strings, so the same tree is not ambiguous there.
    let tw = Project::flat("pval-tw", &tokens, &targets(&["tailwind-v3"]));
    let build = tw.build().expect("no sentinel in tailwind v3");
    assert!(file(&build, "tokens.ts").contains("\"value\""));
}

#[test]
fn android_and_xcassets_collisions_are_detected() {
    let project = Project::flat(
        "native-assets",
        &json!({ "color": { "Brand": color(0.2), "brand": color(0.4), "a-b": color(0.1), "a": { "b": color(0.3) } } }),
        &targets(&["android-xml", "xcassets"]),
    );
    let found = project.collisions();
    assert_collision(
        &found,
        CollisionKind::Name,
        "android-xml",
        "Android @color resources",
        ["color.Brand", "color.brand"],
    );
    assert_collision(
        &found,
        CollisionKind::Name,
        "xcassets",
        "asset catalog color sets",
        ["color.Brand", "color.brand"],
    );
}

// ---------------------------------------------------------------------------------------------
// Ledger completeness
// ---------------------------------------------------------------------------------------------

/// One declaration as a generator wrote it: `(scope label, emitted name)`.
type Declared = (String, String);

/// A key of a pretty-printed object literal: the keys leading to it, and whether it opens
/// an object of its own.
struct Key {
    path: Vec<String>,
    group: bool,
}

/// Reads the keys of every exported object literal (one key per line, as the generators
/// print them). A whole-file JSON document is the object named `""`.
fn object_keys(contents: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    for line in contents.lines() {
        let text = line.trim();
        if stack.is_empty() {
            if let Some(rest) = text.strip_prefix("export const ")
                && text.ends_with('{')
            {
                stack.push(rest.split(' ').next().unwrap().to_owned());
            } else if text == "return StyleSheet.create({" {
                stack.push("styles".to_owned());
            } else if text == "{" {
                stack.push(String::new());
            }
            continue;
        }
        if text.starts_with('}') || text.starts_with(']') || text.starts_with(')') {
            stack.pop();
        } else if text == "{" || text == "[" {
            stack.push(text.to_owned());
        } else if text.starts_with('"') {
            // The key is a JSON string; find its closing quote.
            let mut end = 1;
            let bytes = text.as_bytes();
            while bytes[end] != b'"' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            let Some(rest) = text[end + 1..].strip_prefix(':') else {
                continue; // a string inside an array
            };
            let key: String = serde_json::from_str(&text[..=end]).unwrap();
            let opens = rest.ends_with('{') || rest.ends_with('[');
            let mut path = stack.clone();
            path.push(key.clone());
            keys.push(Key {
                path,
                group: rest.ends_with('{'),
            });
            if opens {
                stack.push(key);
            }
        }
    }
    assert!(stack.is_empty(), "unbalanced object literal: {stack:?}");
    keys
}

/// The exported identifier a CSS-in-JS theme gets for a context label.
fn theme_ident(context: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for ch in context.chars() {
        if !ch.is_ascii_alphanumeric() {
            upper = true;
            continue;
        }
        if out.is_empty() {
            out.push(ch.to_ascii_lowercase());
        } else if upper {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push(ch);
        }
        upper = false;
    }
    format!("{out}Theme")
}

/// The scope among `labels` written as `<prefix><context>)` whose theme export is `ident`.
fn theme_scope(labels: &BTreeSet<String>, prefix: &str, ident: &str) -> String {
    labels
        .iter()
        .find(|label| {
            label
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(')'))
                .is_some_and(|context| theme_ident(context) == ident)
        })
        .cloned()
        .unwrap_or_else(|| format!("{prefix}{ident}: no such scope)"))
}

fn quoted(key: &str) -> String {
    serde_json::to_string(key).unwrap()
}

/// What an object-literal target declares, read back from its file. `labels` are the scopes
/// the ledger has for the file (theme exports are matched to them by identifier).
// The arms are tried in order, so equal bodies cannot be merged.
#[allow(clippy::match_same_arms)]
fn declared_keys(plugin: &str, contents: &str, labels: &BTreeSet<String>) -> Vec<Declared> {
    let mut out = Vec::new();
    for Key { path, group } in object_keys(contents) {
        let p: Vec<&str> = path.iter().map(String::as_str).collect();
        let found = match (plugin, p.as_slice()) {
            ("typescript" | "react-native", [object @ ("tokens" | "invariantTokens"), key])
            | ("typescript", [object @ ("cssVarNames" | "cssVars"), key]) => {
                Some((format!("`{object}` object keys"), quoted(key)))
            }
            ("typescript" | "react-native", ["themes", context, key]) => Some((
                format!("`themes[{}]` object keys", quoted(context)),
                quoted(key),
            )),
            ("typescript", ["axes", axis, context, key]) => Some((
                format!("`axes[{}][{}]` object keys", quoted(axis), quoted(context)),
                quoted(key),
            )),
            ("react-native", ["styles", key]) => {
                Some(("`styles` StyleSheet keys".to_owned(), quoted(key)))
            }
            ("typescript" | "react-native", ["themes" | "axes" | "defaultContexts", ..]) => None,
            ("tailwind-v3", ["kentoPreset", "theme", "extend", category, rest @ ..])
                if !group && !rest.is_empty() =>
            {
                Some((format!("theme.extend.{category}"), rest.join(".")))
            }
            ("unocss", ["kentoUnoTheme", category, rest @ ..]) if !group && !rest.is_empty() => {
                Some((format!("theme.{category}"), rest.join(".")))
            }
            ("tailwind-v3" | "unocss", _) if group => None,
            // A file for a group the preset has no category for: `"extend": {}`.
            ("tailwind-v3", ["kentoPreset", "theme", "extend"]) | ("unocss", ["kentoUnoTheme"]) => {
                None
            }
            (
                "panda",
                [
                    object @ ("tokens" | "semanticTokens"),
                    category,
                    rest @ ..,
                    "value",
                ],
            ) if !rest.contains(&"value") && !rest.is_empty() => {
                Some((format!("{object}.{category}"), rest.join(".")))
            }
            ("panda", _) => None,
            ("stylex", ["tokens", key]) => Some((
                "stylex.defineVars keys (`tokens`)".to_owned(),
                (*key).to_owned(),
            )),
            ("stylex", [theme, key]) => Some((
                theme_scope(labels, "stylex.createTheme keys (", theme),
                (*key).to_owned(),
            )),
            ("vanilla-extract", [_, ..]) if group => None,
            ("vanilla-extract", ["vars", rest @ ..]) => Some((
                "createThemeContract keys (`vars`)".to_owned(),
                rest.join("."),
            )),
            ("vanilla-extract", [theme, rest @ ..]) => Some((
                theme_scope(labels, "createTheme values (", theme),
                rest.join("."),
            )),
            ("json", ["", key]) => Some(("JSON token entries".to_owned(), (*key).to_owned())),
            ("json", _) => None,
            ("dtcg-bundle", ["", rest @ ..]) => {
                // A token's own keys; nothing inside its `$value` or `$extensions`.
                let own = rest.iter().position(|k| {
                    [
                        "$value",
                        "$type",
                        "$description",
                        "$deprecated",
                        "$extensions",
                    ]
                    .contains(k)
                });
                (own == Some(rest.len() - 1))
                    .then(|| ("DTCG bundle document".to_owned(), rest.join(".")))
            }
            _ => panic!("{plugin}: unexpected key {path:?}"),
        };
        out.extend(found);
    }
    out
}

/// What a line-oriented target declares: custom properties, Sass, Dart, Swift, Kotlin, XML.
// One reader per syntax, kept side by side.
#[allow(clippy::too_many_lines)]
fn declared_lines(plugin: &str, contents: &str) -> Vec<Declared> {
    let mut out = Vec::new();
    // The enclosing block: a mixin, a map, a class.
    let mut block = String::new();
    let mut theme = String::new();
    let word_before = |text: &str, stop: &str| {
        let head = text.split(stop).next().unwrap();
        head.split_whitespace().last().unwrap().to_owned()
    };
    for line in contents.lines() {
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        let top = !line.starts_with(' ');
        match plugin {
            "css" | "tailwind" | "lit" => {
                if text.starts_with("--")
                    && let Some((name, _)) = text.split_once(':')
                {
                    out.push((
                        kento_compiler::ledger::CSS_CUSTOM_PROPERTIES.to_owned(),
                        name.to_owned(),
                    ));
                }
            }
            "scss" => {
                if top {
                    theme.clear();
                    block = if text.ends_with('(') || text.ends_with('{') {
                        text.to_owned()
                    } else {
                        String::new()
                    };
                    if block.is_empty()
                        && text.starts_with('$')
                        && let Some((name, _)) = text.split_once(':')
                    {
                        out.push(("Sass module variables".to_owned(), name.to_owned()));
                    }
                } else if let Some(mixin) = block
                    .strip_prefix("@mixin ")
                    .and_then(|b| b.strip_suffix(" {"))
                {
                    if let Some((name, _)) = text.split_once(':') {
                        out.push((
                            format!("custom properties of @mixin {mixin}"),
                            name.to_owned(),
                        ));
                    }
                } else if let Some((key, rest)) =
                    text.trim_start_matches("),").trim().split_once(':')
                {
                    if block == "$kento-tokens: (" {
                        out.push(("$kento-tokens map keys".to_owned(), key.to_owned()));
                    } else if rest.trim() == "(" {
                        key.clone_into(&mut theme);
                    } else {
                        out.push((format!("$kento-themes {theme} map keys"), key.to_owned()));
                    }
                }
            }
            "flutter" | "swift" | "kotlin" => {
                if top {
                    text.clone_into(&mut block);
                    continue;
                }
                let tokens = [
                    "class KentoTokens",
                    "enum KentoTokens",
                    "object KentoTokens",
                ]
                .into_iter()
                .find(|b| block.contains(b));
                let themed = [
                    "class KentoTheme ",
                    "struct KentoTheme:",
                    "data class KentoTheme(",
                ]
                .into_iter()
                .find(|b| block.contains(b));
                if let Some(scope) = tokens {
                    let name = match plugin {
                        "flutter" => text
                            .starts_with("static const ")
                            .then(|| word_before(text, " = ")),
                        "swift" => text
                            .starts_with("public static let ")
                            .then(|| word_before(text, ":")),
                        _ => text.starts_with("val ").then(|| word_before(text, ":")),
                    };
                    out.extend(name.map(|name| (scope.to_owned(), name)));
                } else if let Some(scope) = themed {
                    let name = match plugin {
                        "flutter" => (text.starts_with("final ") && line.starts_with("  final "))
                            .then(|| word_before(text, ";")),
                        "swift" => text
                            .starts_with("public let ")
                            .then(|| word_before(text, ":")),
                        _ => text.starts_with("val ").then(|| word_before(text, ":")),
                    };
                    let scope = scope.trim_end_matches([' ', ':', '(']);
                    out.extend(name.map(|name| (scope.to_owned(), name)));
                }
            }
            "android-xml" => {
                if let Some(rest) = text.strip_prefix('<')
                    && let Some((tag, attrs)) = rest.split_once(" name=\"")
                    && let Some((name, _)) = attrs.split_once('"')
                {
                    out.push((format!("Android @{tag} resources"), name.to_owned()));
                    out.push(("Android resource file entries".to_owned(), name.to_owned()));
                }
            }
            other => panic!("no reader for {other}"),
        }
    }
    out
}

/// The plugin that wrote a generated file, read off the path these tests configure
/// (`out/<plugin>/...`) and not off the ledger under test.
fn plugin_of_file(path: &Path) -> String {
    let mut parts = path.components().map(|c| c.as_os_str().to_string_lossy());
    parts
        .by_ref()
        .find(|part| part == "out")
        .unwrap_or_else(|| panic!("{} is not under out/", path.display()));
    parts
        .next()
        .unwrap_or_else(|| panic!("{} has no plugin folder", path.display()))
        .into_owned()
}

/// Generated files that declare no token: an asset catalog's own `Contents.json`.
fn is_helper_file(plugin: &str, path: &Path) -> bool {
    plugin == "xcassets"
        && path
            .parent()
            .and_then(Path::extension)
            .is_some_and(|ext| ext == "xcassets")
}

/// The appearance a color-set entry is written for, as the catalog spells it; `None` for a
/// context the catalog format has no appearance for.
fn appearance_of_context(context: &str) -> Option<&'static str> {
    match context {
        "dark" => Some("luminosity=dark"),
        "high-contrast" => Some("contrast=high"),
        _ => None,
    }
}

/// The appearance clauses of every non-default entry of a color set, one string per entry.
fn declared_appearances(contents: &str) -> Vec<String> {
    let set: Value = serde_json::from_str(contents).expect("color set is JSON");
    let mut out: Vec<String> = set["colors"]
        .as_array()
        .expect("colors")
        .iter()
        .filter_map(|entry| entry.get("appearances"))
        .map(|clauses| {
            clauses
                .as_array()
                .expect("appearances")
                .iter()
                .map(|c| {
                    format!(
                        "{}={}",
                        c["appearance"].as_str().unwrap(),
                        c["value"].as_str().unwrap()
                    )
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect();
    out.sort();
    out
}

/// A Panda token name: its key without the `DEFAULT` segments, which Panda drops.
fn panda_name(key: &str) -> String {
    key.split('.')
        .filter(|segment| *segment != "DEFAULT")
        .collect::<Vec<_>>()
        .join(".")
}

/// What [`assert_ledger_complete`] looked at.
#[derive(Default)]
struct Compared {
    records: usize,
    files: usize,
    appearances: usize,
    lookups: usize,
}

/// The ledger and the generated files say the same thing, in both directions: every
/// declaration the ledger records is in the file it names, and every token declaration in a
/// generated file has a record. The files are read back with their own syntax, so a record
/// for something that was not written, or a key written without a record, fails here.
///
/// Which plugin wrote a file comes from its path, so a file the ledger never mentions is
/// read like any other and must declare nothing; only the helpers [`is_helper_file`] names
/// are skipped. Asset-catalog appearances are compared with the contexts recorded for them.
// Both directions of one comparison, read top to bottom.
#[allow(clippy::too_many_lines)]
fn assert_ledger_complete(build: &BuildOutput) -> Compared {
    let plugin_of: BTreeMap<&str, &str> = build
        .ledger
        .targets()
        .iter()
        .map(|t| (t.id.as_str(), t.plugin.as_str()))
        .collect();
    let mut recorded: BTreeMap<&Path, BTreeSet<Declared>> = BTreeMap::new();
    let mut recorded_contexts: BTreeMap<&Path, Vec<String>> = BTreeMap::new();
    for record in build.ledger.records() {
        let mut written = 0;
        for file in build.ledger.files_of(record) {
            written += 1;
            assert_eq!(
                plugin_of[&*record.target],
                plugin_of_file(file),
                "{} is recorded for a file of another target: {}",
                record.name,
                file.display()
            );
            recorded
                .entry(file)
                .or_default()
                .insert((record.scope.label.to_string(), record.name.clone()));
            recorded_contexts.entry(file).or_default().extend(
                record
                    .contexts
                    .iter()
                    .filter(|c| !c.is_empty())
                    .map(ToString::to_string),
            );
        }
        assert!(written > 0, "{} has no file", record.name);
    }
    for file in recorded.keys() {
        assert!(
            build.files.iter().any(|f| f.path == *file),
            "a record names {}, which was not generated",
            file.display()
        );
    }

    let mut compared = Compared {
        records: build.ledger.records().len(),
        ..Compared::default()
    };
    for file in &build.files {
        let plugin = plugin_of_file(&file.path);
        let plugin = plugin.as_str();
        if is_helper_file(plugin, &file.path) {
            assert!(
                !recorded.contains_key(file.path.as_path()),
                "a record names the helper {}",
                file.path.display()
            );
            continue;
        }
        compared.files += 1;
        let mut recorded = recorded.remove(file.path.as_path()).unwrap_or_default();
        let labels: BTreeSet<String> = recorded.iter().map(|(scope, _)| scope.clone()).collect();
        let declared: BTreeSet<Declared> = match plugin {
            "xcassets" => {
                // The name is the color set's folder; the catalog is the folder above it.
                let set = file.path.parent().unwrap();
                let name = set.file_stem().unwrap().to_string_lossy().into_owned();
                let catalog = set.parent().unwrap().file_name().unwrap().to_string_lossy();

                // One appearance entry per context the color set is recorded for.
                let mut expected: Vec<String> = recorded_contexts
                    .get(file.path.as_path())
                    .into_iter()
                    .flatten()
                    .map(|context| {
                        appearance_of_context(context)
                            .unwrap_or_else(|| panic!("{context} has no appearance"))
                            .to_owned()
                    })
                    .collect();
                expected.sort();
                let written = declared_appearances(&file.contents);
                assert_eq!(
                    written,
                    expected,
                    "{}: appearances written vs. contexts recorded",
                    file.path.display()
                );
                compared.appearances += written.len();

                BTreeSet::from([(format!("asset catalog color sets of {catalog}"), name)])
            }
            "css" | "tailwind" | "lit" | "scss" | "flutter" | "swift" | "kotlin"
            | "android-xml" => declared_lines(plugin, &file.contents).into_iter().collect(),
            _ => declared_keys(plugin, &file.contents, &labels)
                .into_iter()
                .collect(),
        };
        // `token("<category>.<name>")` names the entry of `tokens`/`semanticTokens` whose key,
        // less its `DEFAULT` segments, is that name.
        let lookups: Vec<Declared> = recorded
            .iter()
            .filter(|(scope, _)| scope == "token() lookups")
            .cloned()
            .collect();
        let panda_entries: BTreeSet<String> = declared
            .iter()
            .filter_map(|(scope, key)| {
                let category = ["tokens.", "semanticTokens."]
                    .iter()
                    .find_map(|object| scope.strip_prefix(object))?;
                Some(format!("{category}.{}", panda_name(key)))
            })
            .collect();
        for lookup in lookups {
            assert!(
                lookup.1.contains('.'),
                "{}: lookup {} has no category",
                file.path.display(),
                lookup.1
            );
            assert!(
                panda_entries.contains(&lookup.1),
                "{}: lookup {} names nothing that was written ({panda_entries:?})",
                file.path.display(),
                lookup.1
            );
            compared.lookups += 1;
            recorded.remove(&lookup);
        }
        let unwritten: Vec<&Declared> = recorded.difference(&declared).collect();
        let unrecorded: Vec<&Declared> = declared.difference(&recorded).collect();
        assert!(
            unwritten.is_empty() && unrecorded.is_empty(),
            "{} [{plugin}]\n  recorded but not written: {unwritten:?}\n  written but not recorded: {unrecorded:?}",
            file.path.display()
        );
    }
    compared
}

const RECORDING_PLUGINS: [&str; 18] = [
    "json",
    "dtcg-bundle",
    "css",
    "tailwind",
    "typescript",
    "tailwind-v3",
    "scss",
    "stylex",
    "vanilla-extract",
    "flutter",
    "android-xml",
    "xcassets",
    "lit",
    "panda",
    "unocss",
    "swift",
    "kotlin",
    "react-native",
];

fn example_build(extra: &str) -> BuildOutput {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/basic");
    let (mut config, base_dir) = Config::load_or_discover(Some(&example)).expect("basic example");
    config.targets.clear();
    for plugin in RECORDING_PLUGINS {
        let toml = format!(
            "plugin = \"{plugin}\"\noutput = \"out/{plugin}/{}\"\n{extra}\n",
            default_file(plugin)
        );
        let mut target = kento_core::TargetConfig {
            plugin: plugin.to_owned(),
            output: format!("out/{plugin}/{}", default_file(plugin)).into(),
            ..kento_core::TargetConfig::default()
        };
        target.contexts = toml.contains("contexts = true");
        target.split_by_group = toml.contains("split_by_group = true");
        target.mixins = true;
        if toml.contains("prefix = \"ds\"") {
            target.prefix = Some("ds".to_owned());
        }
        config.targets.insert(plugin.to_owned(), target);
    }
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check basic");
    build_targets(&config, &check, &base_dir).expect("basic example builds")
}

#[test]
fn the_ledger_and_the_generated_files_agree_in_both_directions() {
    for extra in [
        "",
        "contexts = true",
        "contexts = true\nprefix = \"ds\"",
        "contexts = true\nsplit_by_group = true",
    ] {
        let build = example_build(extra);
        let compared = assert_ledger_complete(&build);
        assert!(
            compared.records > 200 && compared.files >= RECORDING_PLUGINS.len(),
            "{extra:?}: only {} records in {} files",
            compared.records,
            compared.files
        );
        assert!(
            extra.is_empty() == (compared.appearances == 0),
            "{extra:?}: {} appearance entries",
            compared.appearances
        );
        for plugin in RECORDING_PLUGINS {
            assert!(
                build.ledger.records().iter().any(|r| &*r.target == plugin),
                "{extra:?}: {plugin} recorded nothing"
            );
        }
    }

    // Context-only declarations: dark-only tokens, per-mode Tailwind names, qualifier files.
    let project = Project::themed(
        "complete-modes",
        &json!({ "a": number(1.0), "x": number(1.0), "color": { "c": color(0.5) } }),
        &json!({ "a": number(3.0), "b": number(2.0), "x": color(0.0), "color": { "c": color(0.1) } }),
        // The formats that declare every token from the default context leave dark-only `b`
        // out; the others write it for dark.
        &RECORDING_PLUGINS
            .iter()
            .map(|plugin| match *plugin {
                "stylex" | "vanilla-extract" | "panda" | "flutter" | "swift" | "kotlin" => {
                    target(plugin, "exclude = [\"b\"]")
                }
                // `x` is a color only in dark: a color set needs a default color.
                "xcassets" => target(plugin, "exclude = [\"x\"]"),
                _ => target(plugin, ""),
            })
            .collect::<String>(),
    );
    let build = project.build().expect("modes build");
    let compared = assert_ledger_complete(&build);
    assert_eq!(compared.appearances, 1, "color.c has a dark appearance");
    assert!(
        build.ledger.records().iter().any(|r| build
            .ledger
            .files_of(r)
            .any(|f| f.to_string_lossy().contains("values-night"))),
        "android qualifier file is recorded"
    );

    // A token that is also a group, under a group called `DEFAULT`: Panda's keys are
    // `a.DEFAULT.DEFAULT` and `a.DEFAULT.b`, its names `colors.a` and `colors.a.b`.
    let project = Project::flat(
        "complete-defaults",
        &json!({ "color": { "a": { "$root": color(0.5), "DEFAULT": { "b": color(0.1) } } } }),
        &targets(&["panda"]),
    );
    let build = project.build().expect("default groups build");
    let compared = assert_ledger_complete(&build);
    assert_eq!(compared.lookups, 2, "both Panda tokens are looked up");
}

// ---------------------------------------------------------------------------------------------
// Docs
// ---------------------------------------------------------------------------------------------

#[test]
fn docs_snippets_come_from_the_targets_of_the_same_build() {
    let project = Project::themed(
        "docs",
        &json!({ "a": number(1.0), "private": { "x": number(9.0) }, "color": { "brand": color(0.5) } }),
        &json!({ "b": number(2.0) }),
        &format!(
            "{}{}{}{}{}",
            target("css", "prefix = \"ds\"\nexclude = [\"private.*\"]"),
            target("unocss", ""),
            target("typescript", ""),
            // StyleX declares tokens from the default context: dark-only `b` is not its to write.
            target("stylex", "exclude = [\"b\"]"),
            target("docs", ""),
        ),
    );
    let build = project.build().expect("docs project builds");
    let payload = catalog(file(&build, "index.html"));

    assert_eq!(payload["snippetDefaults"], json!(false));
    let tabs: Vec<&str> = payload["snippetTabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t[0].as_str().unwrap())
        .collect();
    assert_eq!(tabs, ["css", "stylex", "typescript", "unocss"]);

    // Real, prefixed names; the number token has no UnoCSS key, so no UnoCSS snippet.
    let a = catalog_token(&payload, "light", "a");
    assert_eq!(a["cssVar"], json!("--ds-a"));
    assert_eq!(
        a["snippets"],
        json!({ "css": "var(--ds-a)", "stylex": "tokens.a", "typescript": "tokens[\"a\"]" })
    );
    let brand = catalog_token(&payload, "light", "color.brand");
    assert_eq!(
        brand["snippets"]["unocss"],
        json!("kentoUnoTheme.colors[\"brand\"]")
    );

    // Excluded from the CSS target: no invented custom property, no CSS snippet.
    let private = catalog_token(&payload, "light", "private.x");
    assert_eq!(private["cssVar"], json!(""));
    assert!(private["snippets"].get("css").is_none(), "{private}");
    assert_eq!(
        private["snippets"]["typescript"],
        json!("tokens[\"private.x\"]")
    );

    // Dark-only token: the real contextual access where one exists, otherwise no snippet.
    let b = catalog_token(&payload, "dark", "b");
    assert_eq!(b["snippets"]["css"], json!("var(--ds-b)"));
    assert_eq!(
        b["snippets"]["typescript"],
        json!("themes[\"dark\"][\"b\"]")
    );
    assert!(
        b["snippets"].get("stylex").is_none(),
        "a token excluded from StyleX has no StyleX snippet: {b}"
    );

    // Every snippet resolves against the generated files.
    let css = file(&build, "out/css/tokens.css");
    assert!(css.contains("--ds-a: 1;") && css.contains("--ds-b: 2;") && !css.contains("private"));
    assert!(file(&build, "out/typescript/tokens.ts").contains("\"b\": \"2\""));
    assert!(file(&build, "out/unocss/tokens.ts").contains("\"brand\""));
}

#[test]
fn project_docs_never_fall_back_to_examples() {
    // A number-only UnoCSS project emits nothing addressable: no tabs content, no fabricated CSS.
    let project = Project::flat(
        "docs-nil",
        &json!({ "a": number(1.0) }),
        &format!("{}{}", target("unocss", ""), target("docs", "")),
    );
    let build = project.build().expect("builds");
    let html = file(&build, "index.html");
    let payload = catalog(html);
    assert_eq!(payload["snippetDefaults"], json!(false));
    let a = catalog_token(&payload, "light", "a");
    assert_eq!(a["snippets"], json!({}));
    assert_eq!(a["cssVar"], json!(""));
    assert!(
        !html.contains("title=\"Click to copy\">--a<") && !html.contains("KentoTokens.a"),
        "no invented names"
    );
}

#[test]
fn default_examples_are_labelled_and_only_without_targets() {
    // Docs-only project: nothing else is configured, so labelled defaults are shown.
    let project = Project::flat(
        "docs-only",
        &json!({ "space": { "sm-1": number(4.0) } }),
        &target("docs", ""),
    );
    let build = project.build().expect("builds");
    let payload = catalog(file(&build, "index.html"));
    assert_eq!(payload["snippetDefaults"], json!(true));
    let tok = catalog_token(&payload, "light", "space.sm-1");
    assert_eq!(tok["cssVar"], json!("--space-sm-1"));
    assert_eq!(
        tok["snippets"],
        json!({
            "1-css": "var(--space-sm-1)",
            "2-tailwind": "var(--space-sm-1)",
            "3-typescript": "tokens[\"space.sm-1\"]",
            "4-react-native": "tokens[\"space.sm-1\"]",
            "5-swift": "KentoTokens.spaceSm1",
            "6-kotlin": "KentoTokens.spaceSm1",
            "7-flutter": "KentoTokens.spaceSm1",
            "8-scss": "$space-sm-1",
        })
    );

    // The standalone library wrapper has no project at all: same labelled defaults.
    let (config, base_dir) = Config::load_or_discover(Some(&project.dir)).unwrap();
    let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
    let html = render_html_catalog(
        "Standalone",
        &check.graph,
        &check.resolved,
        &BTreeMap::new(),
    );
    assert_eq!(catalog(&html)["snippetDefaults"], json!(true));
    assert!(html.contains("default examples (no targets configured)"));
}

// ---------------------------------------------------------------------------------------------
// MCP and audit read the names the CSS target really emits
// ---------------------------------------------------------------------------------------------

fn mcp_call(project: &Project, name: &str, arguments: &Value) -> Value {
    let server = McpServer::new(&project.dir);
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": arguments }
    });
    let response: Value = serde_json::from_str(
        &server
            .handle_message(&request.to_string())
            .expect("response"),
    )
    .expect("json");
    let text = response["result"]["content"][0]["text"]
        .as_str()
        .expect("text");
    serde_json::from_str(text).expect("payload")
}

#[test]
fn audit_and_mcp_names_match_the_emitted_properties() {
    // Tailwind-only: `elevation.sm` is emitted as `--shadow-sm`, not `--elevation-sm`.
    let tw = Project::flat(
        "tooling-tw",
        &json!({ "elevation": { "sm": shadow() } }),
        &targets(&["tailwind"]),
    );
    let build = tw.build().expect("builds");
    assert!(file(&build, "tokens.css").contains("--shadow-sm:"));
    let (config, base_dir) = Config::load_or_discover(Some(&tw.dir)).unwrap();
    let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
    let manifest = build_audit_manifest(&config, &check, &base_dir).expect("audit manifest");
    assert_eq!(
        manifest.css_vars.keys().collect::<Vec<_>>(),
        ["--shadow-sm"]
    );
    assert!(
        manifest
            .css_var_namespaces
            .contains(&"--shadow-".to_owned())
    );
    let inspected = mcp_call(&tw, "inspect_token", &json!({ "path": "elevation.sm" }));
    assert_eq!(inspected["cssVar"], json!("--shadow-sm"));

    // Prefixed CSS target excluding `private.*`: neither tool invents `--ds-private-x`.
    let css = Project::flat(
        "tooling-css",
        &json!({ "a": number(1.0), "private": { "x": number(2.0) } }),
        &target("css", "prefix = \"ds\"\nexclude = [\"private.*\"]"),
    );
    let (config, base_dir) = Config::load_or_discover(Some(&css.dir)).unwrap();
    let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
    let manifest = build_audit_manifest(&config, &check, &base_dir).expect("audit manifest");
    assert_eq!(manifest.css_vars.keys().collect::<Vec<_>>(), ["--ds-a"]);
    let listed = mcp_call(&css, "list_tokens", &json!({}));
    let vars: BTreeMap<&str, &Value> = listed["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["path"].as_str().unwrap(), &t["cssVar"]))
        .collect();
    assert_eq!(vars["a"], &json!("--ds-a"));
    assert_eq!(vars["private.x"], &Value::Null);

    // An explicit audit override still wins over the target's own prefix.
    let mut overridden = config;
    overridden.audit.css_var_prefix = Some("rw".to_owned());
    let manifest = build_audit_manifest(&overridden, &check, &base_dir).expect("audit manifest");
    assert_eq!(manifest.css_vars.keys().collect::<Vec<_>>(), ["--rw-a"]);
}

// ---------------------------------------------------------------------------------------------
// Review regressions
// ---------------------------------------------------------------------------------------------

fn raw_target(id: &str, plugin: &str, output: &str, extra: &str) -> String {
    format!(
        "\n[targets.{id}]\nplugin = \"{plugin}\"\noutput = \"{output}\"\ncontexts = true\n{extra}\n"
    )
}

fn docs_payload(build: &BuildOutput) -> Value {
    catalog(file(build, "index.html"))
}

/// `var(--…)` references in `css` that audit reports as broken, for the project's manifest.
fn broken_css_vars(project: &Project, css: &str) -> Vec<String> {
    let (config, base_dir) = Config::load_or_discover(Some(&project.dir)).unwrap();
    let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
    let manifest = build_audit_manifest(&config, &check, &base_dir).expect("audit manifest");
    let sources = BTreeMap::from([("app.css".to_owned(), css.to_owned())]);
    let options = AuditOptions {
        report_unused: false,
        baseline: None,
    };
    audit_sources(&manifest, &sources, &options)
        .findings
        .into_iter()
        .filter(|f| f.rule == AuditRule::BrokenCssVar)
        .map(|f| f.raw_value)
        .collect()
}

#[test]
fn two_spellings_of_one_destination_are_one_output_file() {
    // `out/dir/../tokens.css` is `out/tokens.css`: the filesystem says so at write time.
    let alias = Project::flat(
        "writer-alias",
        &json!({ "a": number(1.0) }),
        &format!(
            "{}{}",
            raw_target("css", "css", "out/tokens.css", ""),
            raw_target("tailwind", "tailwind", "out/dir/../tokens.css", "")
        ),
    );
    assert_one_file_on_disk(&alias);
    assert!(!alias.dir.join("out/tokens.css").exists());
}

#[test]
fn panda_value_key_is_checked_on_the_final_shape_per_file() {
    // Insertion order `a.b`, then `a.value`: nothing is relocated, the group still breaks.
    let ordered = Project::flat(
        "sentinel-order",
        &json!({ "color": { "a": { "b": color(0.0), "value": color(1.0) } } }),
        &targets(&["panda"]),
    );
    assert_collision(
        &ordered.collisions(),
        CollisionKind::LeafGroup,
        "panda",
        "tokens.colors",
        ["color.a.value", "color.a.b"],
    );

    // Split: a leaf `a` in a.ts must not hide the broken group `a` in color.ts.
    let split = Project::flat(
        "sentinel-split",
        &json!({ "a": color(0.0), "color": { "a": { "value": color(1.0), "z": color(0.0) } } }),
        &target("panda", "split_by_group = true"),
    );
    let found = split.collisions();
    assert_collision(
        &found,
        CollisionKind::LeafGroup,
        "panda",
        "tokens.colors",
        ["color.a.value", "color.a.z"],
    );
    assert!(found[0].file.to_string_lossy().ends_with("color.ts"));

    // A lone `value` token is the only key of its group and stays legal.
    let lone = Project::flat(
        "sentinel-lone",
        &json!({ "color": { "a": { "value": color(1.0) } } }),
        &targets(&["panda"]),
    );
    lone.build().expect("lone value key builds as before");
}

#[test]
fn docs_snippets_follow_the_displayed_context() {
    // `x` exists only in dark (2) and hc (3): each context shows its own access.
    let modes = Project::themed(
        "docs-modes",
        &json!({ "a": number(0.0) }),
        &json!({ "x": number(2.0) }),
        &targets(&["typescript", "docs"]),
    );
    std::fs::write(
        modes.dir.join("hc.tokens.json"),
        json!({ "x": number(3.0) }).to_string(),
    )
    .unwrap();
    let resolver = json!({
        "version": "2025.10", "name": "ledger",
        "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
        "modifiers": { "theme": { "default": "light", "contexts": {
            "light": [], "dark": [{ "$ref": "dark.tokens.json" }], "hc": [{ "$ref": "hc.tokens.json" }]
        } } },
        "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
    });
    std::fs::write(modes.dir.join("system.resolver.json"), resolver.to_string()).unwrap();
    let payload = docs_payload(&modes.build().expect("builds"));
    let snippet = |ctx: &str, path: &str| {
        catalog_token(&payload, ctx, path)["snippets"]["typescript"].clone()
    };
    assert_eq!(snippet("dark", "x"), json!("themes[\"dark\"][\"x\"]"));
    assert_eq!(snippet("hc", "x"), json!("themes[\"hc\"][\"x\"]"));
    assert_eq!(snippet("light", "a"), json!("tokens[\"a\"]"));

    // Tailwind renames the property when the type changes in dark.
    let tw = Project::themed(
        "docs-tw",
        &json!({ "x": number(1.0) }),
        &json!({ "x": color(0.0) }),
        &targets(&["tailwind", "docs"]),
    );
    let payload = docs_payload(&tw.build().expect("builds"));
    let light = catalog_token(&payload, "light", "x");
    let dark = catalog_token(&payload, "dark", "x");
    assert_eq!(light["cssVar"], json!("--x"));
    assert_eq!(light["snippets"]["tailwind"], json!("var(--x)"));
    assert_eq!(dark["cssVar"], json!("--color-x"));
    assert_eq!(dark["snippets"]["tailwind"], json!("var(--color-x)"));

    // No base fallback where base does not emit the token: `x` is dark-only and the CSS
    // target has contexts off.
    let off = Project::themed(
        "docs-off",
        &json!({ "a": number(1.0) }),
        &json!({ "x": number(2.0) }),
        &format!(
            "\n[targets.css]\nplugin = \"css\"\noutput = \"out/t.css\"\n{}",
            target("docs", "")
        ),
    );
    let payload = docs_payload(&off.build().expect("builds"));
    let x = catalog_token(&payload, "dark", "x");
    assert_eq!(x["snippets"], json!({}));
    assert!(x["cssVar"].as_str().is_none_or(str::is_empty), "{x}");
}

#[test]
fn a_configured_target_that_emits_nothing_is_still_a_target() {
    let project = Project::flat(
        "empty-split",
        &json!({ "a": number(1.0) }),
        &format!(
            "{}{}",
            target("css", "split_by_group = true\nexclude = [\"a\"]"),
            target("docs", "")
        ),
    );
    let payload = docs_payload(&project.build().expect("builds"));
    assert_eq!(payload["snippetDefaults"], json!(false));
    assert_eq!(payload["snippetTabs"], json!([["css", "CSS"]]));
    assert_eq!(catalog_token(&payload, "light", "a")["snippets"], json!({}));
}

#[test]
fn mcp_and_audit_follow_the_configured_stylesheet_runs() {
    // Split membership: dark-only `a.bar` is declared in its group's file, for dark.
    let split = Project::themed(
        "tool-split",
        &json!({ "a": { "foo": number(1.0) } }),
        &json!({ "a": { "bar": number(2.0) } }),
        &target("css", "split_by_group = true\nprefix = \"app\""),
    );
    let build = split.build().expect("builds");
    assert!(file(&build, "a.css").contains("--app-a-bar"));
    let dark = json!({ "path": "a.bar", "context": { "theme": "dark" } });
    assert_eq!(
        mcp_call(&split, "inspect_token", &dark)["cssVar"],
        json!("--app-a-bar")
    );
    let foo = json!({ "path": "a.foo", "context": { "theme": "dark" } });
    assert_eq!(
        mcp_call(&split, "inspect_token", &foo)["cssVar"],
        json!("--app-a-foo")
    );
    assert_eq!(
        broken_css_vars(
            &split,
            "a { color: var(--app-a-bar) } b { color: var(--app-a-foo) } c { color: var(--app-a-baz) }"
        ),
        ["--app-a-baz"]
    );

    // Contexts off: a dark-only token is never declared.
    let off = Project::themed(
        "tool-mode",
        &json!({ "a": number(1.0) }),
        &json!({ "x": number(2.0) }),
        "\n[targets.css]\nplugin = \"css\"\noutput = \"out/t.css\"\nprefix = \"app\"\n",
    );
    assert_eq!(
        broken_css_vars(&off, "a { color: var(--app-x) } b { color: var(--app-a) }"),
        ["--app-x"]
    );

    // Contexts on: the same token is declared for dark, and only there.
    let on = Project::themed(
        "tool-mode-on",
        &json!({ "a": number(1.0) }),
        &json!({ "x": number(2.0) }),
        &target("css", "prefix = \"app\""),
    );
    assert_eq!(
        broken_css_vars(&on, "a { color: var(--app-x) }"),
        Vec::<String>::new()
    );
    let x = json!({ "path": "x", "context": { "theme": "dark" } });
    assert_eq!(
        mcp_call(&on, "inspect_token", &x)["cssVar"],
        json!("--app-x")
    );

    // Target selection: a TypeScript target sorting first does not hide Tailwind's names.
    let ts_first = Project::flat(
        "tool-ts-first",
        &json!({ "a": color(1.0) }),
        &format!(
            "{}{}",
            raw_target("a", "typescript", "out/tokens.ts", "css_vars = false"),
            raw_target("tailwind", "tailwind", "out/tokens.css", "")
        ),
    );
    let a = json!({ "path": "a" });
    assert_eq!(
        mcp_call(&ts_first, "inspect_token", &a)["cssVar"],
        json!("--color-a")
    );

    // A Lit sheet is a stylesheet target too.
    let lit = Project::flat(
        "tool-lit",
        &json!({ "a": color(1.0) }),
        &target("lit", "prefix = \"app\""),
    );
    assert_eq!(
        mcp_call(&lit, "inspect_token", &a)["cssVar"],
        json!("--app-a")
    );

    // prefix + strip_prefix under Tailwind: the managed namespace is the emitted one.
    let tw = Project::flat(
        "tool-tw-prefix",
        &json!({ "color": { "a": color(0.0) } }),
        &target("tailwind", "prefix = \"app\"\nstrip_prefix = \"color\""),
    );
    assert!(file(&tw.build().expect("builds"), "tokens.css").contains("--color-app-a:"));
    assert_eq!(
        broken_css_vars(
            &tw,
            "a { color: var(--color-app-missing) } b { color: var(--app-missing) } \
             c { color: var(--color-app-a) }"
        ),
        ["--color-app-missing"]
    );
}

#[test]
fn split_asset_catalogs_are_separate_namespaces() {
    let tokens = json!({ "a-b": color(1.0), "a": { "b": color(0.0) } });
    let split = Project::flat(
        "xc-split",
        &tokens,
        &target("xcassets", "split_by_group = true"),
    );
    let build = split.build().expect("two catalogs, one color set each");
    let sets = build
        .files
        .iter()
        .filter(|f| f.path.to_string_lossy().contains("AB.colorset"))
        .count();
    assert_eq!(sets, 2);

    // Inside one catalog the same pair still collides.
    let one = Project::flat("xc-one", &tokens, &targets(&["xcassets"]));
    assert_collision(
        &one.collisions(),
        CollisionKind::Name,
        "xcassets",
        "asset catalog color sets",
        ["a-b", "a.b"],
    );
}

#[test]
fn default_target_collisions_do_not_point_at_an_unwritten_table() {
    let project = Project::flat(
        "implicit",
        &json!({ "a-b": number(1.0), "a": { "b": number(2.0) } }),
        &targets(&["css"]),
    );
    let report = CollisionReport(project.collisions());
    assert!(
        report
            .to_string()
            .contains("`exclude` under [targets.css] in kento.toml")
    );
    let implicit = report.for_implicit_targets().to_string();
    assert!(
        implicit.contains("'a-b'") && implicit.contains("'a.b'"),
        "{implicit}"
    );
    assert!(implicit.contains("default target"), "{implicit}");
    assert!(implicit.contains("create a kento.toml"), "{implicit}");
    assert!(
        !implicit.contains("under [targets.css] in kento.toml"),
        "{implicit}"
    );
}

// ---------------------------------------------------------------------------------------------
// Review of Phase 1b
// ---------------------------------------------------------------------------------------------

fn output_pair(label: &str, first: &str, second: &str) -> Project {
    Project::flat(
        label,
        &json!({ "a": number(1.0) }),
        &format!(
            "{}{}",
            raw_target("css", "css", first, ""),
            raw_target("tailwind", "tailwind", second, "")
        ),
    )
}

/// Every regular file under `dir` with its contents (symlinks are not followed).
fn tree(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                out.insert(path.clone(), std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    out
}

/// Generation succeeds (the spellings differ); the write must refuse, naming both targets,
/// and leave every file as it was.
fn assert_one_file_on_disk(project: &Project) {
    let before = tree(&project.dir);
    let build = project.build().expect("the spellings differ");
    match write_build(&build) {
        Err(CompileError::Collisions(report)) => {
            let text = report.to_string();
            assert!(report.0.iter().all(|c| c.kind == CollisionKind::File));
            for needle in ["target 'css' [css]", "target 'tailwind' [tailwind]"] {
                assert!(text.contains(needle), "{text}");
            }
            for file in &build.files {
                let shown = file.path.display().to_string();
                assert!(text.contains(&shown), "{text} lacks {shown}");
            }
        }
        Ok(()) => panic!("two outputs were written to one file"),
        Err(other) => panic!("{other}"),
    }
    assert_eq!(tree(&project.dir), before, "a failed write changed files");
}

fn assert_two_files_on_disk(project: &Project) {
    let build = project.build().expect("builds");
    write_build(&build).expect("two different files");
    assert_eq!(build.files.len(), 2);
    for file in &build.files {
        assert_eq!(std::fs::read_to_string(&file.path).unwrap(), file.contents);
    }
}

#[test]
fn identical_spellings_fail_before_the_filesystem_is_touched() {
    // An absolute and a relative spelling of one file.
    let absolute = output_pair("id-absolute", "out/tokens.css", "out/placeholder.css");
    let toml = std::fs::read_to_string(absolute.dir.join("kento.toml")).unwrap();
    let full = absolute.dir.join("out/tokens.css");
    std::fs::write(
        absolute.dir.join("kento.toml"),
        toml.replace("out/placeholder.css", full.to_str().unwrap()),
    )
    .unwrap();
    let found = absolute.collisions();
    assert!(found.iter().any(|c| c.kind == CollisionKind::File));

    // Without a working directory to anchor to (the WASM build), `../out` is not `out`.
    let files = json!({
        "system.resolver.json": json!({
            "version": "2025.10", "name": "ledger",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }]
        }).to_string(),
        "base.tokens.json": json!({ "a": number(1.0) }).to_string(),
    });
    let wasm = |second: &str| -> Value {
        let toml = format!(
            "[project]\nname = \"ledger\"\nresolver = \"system.resolver.json\"\n{}{}",
            raw_target("css", "css", "out/tokens.css", ""),
            raw_target("tailwind", "tailwind", second, "")
        );
        serde_json::from_str(&kento_wasm::build_project_json(
            &toml,
            &files.to_string(),
            "{}",
        ))
        .unwrap()
    };
    let parent = wasm("../out/tokens.css");
    assert_eq!(parent["ok"], json!(true), "{parent}");
    assert_eq!(parent["files"].as_array().map(Vec::len), Some(2));
    // Natively that pair is left to the write; `collapse_dots` is unit-tested in the ledger.
    let other = wasm("other/tokens.css");
    assert_eq!(other["ok"], json!(true), "{other}");
}

#[cfg(unix)]
#[test]
fn symlinked_outputs_are_decided_by_the_filesystem() {
    use std::os::unix::fs::symlink;
    let dir_link = |project: &Project, to: &str| {
        std::fs::create_dir_all(project.dir.join("out")).unwrap();
        symlink(to, project.dir.join("out/link")).unwrap();
    };

    // `out/link -> ../real/dir`: `out/link/../tokens.css` is `real/tokens.css`.
    let symlinked = output_pair("id-symlink", "real/tokens.css", "out/link/../tokens.css");
    std::fs::create_dir_all(symlinked.dir.join("real/dir")).unwrap();
    dir_link(&symlinked, "../real/dir");
    assert_one_file_on_disk(&symlinked);

    // The control: lexically one path, on disk two files. It built before the ledger.
    let distinct = output_pair("id-distinct", "out/tokens.css", "out/link/../tokens.css");
    std::fs::create_dir_all(distinct.dir.join("real/dir")).unwrap();
    dir_link(&distinct, "../real/dir");
    assert_two_files_on_disk(&distinct);

    // `out/link -> ../real` dangles until the first output creates `real/`.
    let later = output_pair("id-later", "real/t.css", "out/link/t.css");
    dir_link(&later, "../real");
    assert_one_file_on_disk(&later);
    assert!(!later.dir.join("real/t.css").exists(), "placeholder left");

    // A dangling leaf symlink.
    let later_file = output_pair("id-later-file", "out/t.css", "out/link.css");
    std::fs::create_dir_all(later_file.dir.join("out")).unwrap();
    symlink("t.css", later_file.dir.join("out/link.css")).unwrap();
    assert_one_file_on_disk(&later_file);
    assert!(!later_file.dir.join("out/t.css").exists());
    assert!(
        std::fs::symlink_metadata(later_file.dir.join("out/link.css")).is_ok(),
        "the symlink was there before the build"
    );

    // A missing directory followed by `..` leads back to an existing symlink.
    let missing_link = output_pair("id-missing-link", "real/t.css", "out/temp/../link/../t.css");
    std::fs::create_dir_all(missing_link.dir.join("real/dir")).unwrap();
    dir_link(&missing_link, "../real/dir");
    assert_one_file_on_disk(&missing_link);

    let missing_distinct = output_pair(
        "id-missing-distinct",
        "out/t.css",
        "out/temp/../link/../t.css",
    );
    std::fs::create_dir_all(missing_distinct.dir.join("real/dir")).unwrap();
    dir_link(&missing_distinct, "../real/dir");
    assert_two_files_on_disk(&missing_distinct);
    assert!(missing_distinct.dir.join("real/t.css").exists());
}

#[test]
fn differently_cased_outputs_follow_the_volume() {
    let case = output_pair("id-case", "out/tokens.css", "out/Tokens.css");
    // Ask the volume itself with a real pair of files.
    let probe = case.dir.join("probe");
    std::fs::create_dir_all(&probe).unwrap();
    std::fs::write(probe.join("Name.txt"), "upper").unwrap();
    std::fs::write(probe.join("name.txt"), "lower").unwrap();
    let folds_case = std::fs::read_dir(&probe).unwrap().count() == 1;
    if folds_case {
        assert_one_file_on_disk(&case);
    } else {
        assert_two_files_on_disk(&case);
    }
}

#[cfg(unix)]
#[test]
fn a_refused_write_restores_the_directory() {
    // Two hard links are one file. (Elsewhere identity is the canonical path, which cannot
    // tell; `write_outputs_refuses_any_repeated_file` is the portable refusal test.)
    let project = output_pair("id-restore", "out/one.css", "out/two.css");
    let extra = raw_target("scss", "scss", "out/new/_tokens.scss", "");
    let toml = std::fs::read_to_string(project.dir.join("kento.toml")).unwrap();
    std::fs::write(project.dir.join("kento.toml"), toml + &extra).unwrap();
    std::fs::create_dir_all(project.dir.join("out")).unwrap();
    std::fs::write(project.dir.join("out/one.css"), "/* by hand */\n").unwrap();
    std::fs::hard_link(
        project.dir.join("out/one.css"),
        project.dir.join("out/two.css"),
    )
    .unwrap();

    let before = tree(&project.dir);
    let build = project.build().expect("the spellings differ");
    assert_eq!(build.files.len(), 3);
    let Err(CompileError::Collisions(report)) = write_build(&build) else {
        panic!("hard links to one file were both written");
    };
    assert_eq!(report.0.len(), 1, "{report}");
    assert_eq!(tree(&project.dir), before, "pre-existing files changed");
    assert_eq!(
        std::fs::read_to_string(project.dir.join("out/one.css")).unwrap(),
        "/* by hand */\n"
    );
    assert!(
        !project.dir.join("out/new/_tokens.scss").exists(),
        "the placeholder of the third output was left behind"
    );
}

#[test]
fn docs_snippets_use_the_displayed_axis_when_axes_share_a_context_name() {
    // `theme` and `brand` both have a context called `dark`; only `brand=dark` turns `x`
    // into a colour. The catalog shows the theme axis.
    let project = Project::themed(
        "docs-two-axes",
        &json!({ "x": number(1.0) }),
        &json!({ "x": color(0.0) }),
        &targets(&["tailwind", "docs"]),
    );
    let resolver = json!({
        "version": "2025.10", "name": "ledger",
        "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
        "modifiers": {
            "theme": { "default": "light", "contexts": { "light": [], "dark": [] } },
            "brand": { "default": "base", "contexts": {
                "base": [], "dark": [{ "$ref": "dark.tokens.json" }]
            } }
        },
        "resolutionOrder": [
            { "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }, { "$ref": "#/modifiers/brand" }
        ]
    });
    std::fs::write(
        project.dir.join("system.resolver.json"),
        resolver.to_string(),
    )
    .unwrap();
    let build = project.build().expect("builds");
    assert!(file(&build, "tokens.css").contains("--color-x"));
    let payload = docs_payload(&build);
    for context in ["light", "dark"] {
        let x = catalog_token(&payload, context, "x");
        assert_eq!(x["cssVar"], json!("--x"), "theme={context}: {x}");
        assert_eq!(x["snippets"]["tailwind"], json!("var(--x)"), "{context}");
    }
}

#[test]
fn cli_docs_from_a_token_file_reports_default_targets() {
    // `-m base.tokens.json` selects the zero-config defaults even beside a kento.toml.
    let bin = cli();
    let project = Project::flat(
        "docs-zero",
        &json!({ "a-b": number(1.0), "a": { "b": number(2.0) } }),
        "",
    );
    let out = std::process::Command::new(&bin)
        .args(["docs", "-m", "base.tokens.json", "-o", "out/doc.html"])
        .current_dir(&project.dir)
        .output()
        .expect("run kento docs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(
        stderr.contains("'a-b'") && stderr.contains("'a.b'"),
        "{stderr}"
    );
    assert!(stderr.contains("default target"), "{stderr}");
    assert!(
        !stderr.contains("under [targets.css] in kento.toml"),
        "{stderr}"
    );
    assert!(!project.dir.join("out").exists());
}

#[test]
fn typescript_only_projects_index_the_base_names_they_emit() {
    // `x` exists in dark only; the TypeScript `cssVarNames` map lists base names, whatever
    // `contexts` says.
    for contexts in ["contexts = true", "contexts = false"] {
        let project = Project::themed(
            "stand-in-ts",
            &json!({ "a": number(1.0) }),
            &json!({ "x": number(2.0) }),
            &format!(
                "\n[targets.ts]\nplugin = \"typescript\"\noutput = \"out/t.ts\"\nprefix = \"app\"\n{contexts}\n"
            ),
        );
        assert_eq!(
            broken_css_vars(
                &project,
                "a { color: var(--app-x) } b { color: var(--app-a) }"
            ),
            vec!["--app-x".to_owned()],
            "{contexts}"
        );
        let dark = json!({ "path": "x", "context": { "theme": "dark" } });
        assert_eq!(
            mcp_call(&project, "inspect_token", &dark)["cssVar"],
            Value::Null,
            "{contexts}"
        );
        let base = json!({ "path": "a" });
        assert_eq!(
            mcp_call(&project, "inspect_token", &base)["cssVar"],
            json!("--app-a")
        );
    }
}

fn cli() -> PathBuf {
    // Build once per test binary: parallel tests that each ran `cargo build`
    // could relink the binary while another test was executing it.
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap();
            let status = std::process::Command::new("cargo")
                .args(["build", "-p", "kento-cli", "--quiet"])
                .current_dir(workspace_root)
                .status()
                .expect("build kento-cli");
            assert!(status.success());
            workspace_root.join("target/debug/kento")
        })
        .clone()
}

fn generated(path: PathBuf, contents: &str) -> kento_plugin::GeneratedFile {
    kento_plugin::GeneratedFile {
        path,
        contents: contents.to_owned(),
    }
}

#[test]
fn write_outputs_refuses_any_repeated_file() {
    let project = Project::flat("direct", &json!({ "a": number(1.0) }), "");
    let dir = &project.dir;
    std::fs::write(dir.join("same"), "by hand").unwrap();
    let before = tree(dir);

    // One existing path given twice, after an output that has to be created first.
    let files = [
        generated(dir.join("new/first.css"), "0"),
        generated(dir.join("same"), "1"),
        generated(dir.join("same"), "2"),
    ];
    let Err(CompileError::Collisions(report)) = write_outputs(&files) else {
        panic!("one path was written twice");
    };
    assert_eq!(report.0.len(), 1, "{report}");
    assert_eq!(
        tree(dir),
        before,
        "existing file changed or placeholder left"
    );

    // One missing path given twice: the placeholder it created is removed again.
    let files = [
        generated(dir.join("fresh"), "1"),
        generated(dir.join("fresh"), "2"),
    ];
    assert!(matches!(
        write_outputs(&files),
        Err(CompileError::Collisions(_))
    ));
    assert_eq!(tree(dir), before);

    // Distinct files are written, and an existing one is replaced in full.
    let files = [
        generated(dir.join("same"), "new"),
        generated(dir.join("new/first.css"), "0"),
    ];
    write_outputs(&files).expect("two files");
    assert_eq!(std::fs::read_to_string(dir.join("same")).unwrap(), "new");
    assert_eq!(
        std::fs::read_to_string(dir.join("new/first.css")).unwrap(),
        "0"
    );
}

#[test]
fn outputs_that_are_not_regular_files_are_refused_untouched() {
    let project = Project::flat("special", &json!({ "a": number(1.0) }), "");
    let dir = &project.dir;
    let refused = |special: &Path| {
        let files = [
            generated(dir.join("out/first.css"), "0"),
            generated(special.to_path_buf(), "1"),
        ];
        match write_outputs(&files) {
            Err(CompileError::WriteOutput { path, source }) => {
                assert_eq!(path, special);
                source.to_string()
            }
            Err(other) => panic!("{other}"),
            Ok(()) => panic!("wrote to {}", special.display()),
        }
    };

    std::fs::create_dir_all(dir.join("taken")).unwrap();
    let why = refused(&dir.join("taken"));
    assert!(why.contains("not a regular file"), "{why}");
    assert!(!dir.join("out/first.css").exists(), "placeholder left");

    #[cfg(unix)]
    {
        // Opening a FIFO would block, with or without a reader: it must be refused first.
        let fifo = dir.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.is_ok_and(|s| s.success()), "mkfifo");
        assert!(refused(&fifo).contains("not a regular file"));
        assert!(refused(Path::new("/dev/null")).contains("not a regular file"));

        // A dangling symlink is not followed: nothing is created behind it.
        let link = dir.join("dangling.css");
        std::os::unix::fs::symlink("nowhere.css", &link).unwrap();
        let why = refused(&link);
        assert!(why.contains("dangling symbolic link"), "{why}");
        assert!(!dir.join("nowhere.css").exists());
        assert!(std::fs::symlink_metadata(&link).is_ok());
        assert!(!dir.join("out/first.css").exists(), "placeholder left");
    }
}

#[test]
fn build_check_reports_existing_outputs_that_are_one_file() {
    let bin = cli();
    let two_css = |second: &str| {
        format!(
            "{}{}",
            raw_target("one", "css", "out/a", ""),
            raw_target("two", "css", second, "")
        )
    };
    let project = Project::flat(
        "check-alias",
        &json!({ "a": number(1.0) }),
        &two_css("out/b"),
    );
    let run = |args: &[&str]| {
        std::process::Command::new(&bin)
            .args(args)
            .current_dir(&project.dir)
            .output()
            .expect("run kento")
    };
    assert!(run(&["build"]).status.success());
    assert!(run(&["build", "--check"]).status.success());

    // Same bytes, so nothing is stale: only the identity check can tell.
    let toml = std::fs::read_to_string(project.dir.join("kento.toml")).unwrap();
    std::fs::write(
        project.dir.join("kento.toml"),
        toml.replace("out/b", "out/sub/../a"),
    )
    .unwrap();
    std::fs::create_dir_all(project.dir.join("out/sub")).unwrap();
    let before = tree(&project.dir);
    let out = run(&["build", "--check"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    for needle in ["written twice", "target 'one' [css]", "target 'two' [css]"] {
        assert!(stderr.contains(needle), "{stderr}");
    }
    assert_eq!(tree(&project.dir), before, "check mode wrote something");

    // A missing output is only reported missing: nothing is created to compare it.
    std::fs::remove_file(project.dir.join("out/a")).unwrap();
    let out = run(&["build", "--check"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("MISSING"), "{stderr}");
    assert!(!project.dir.join("out/a").exists());
}
