//! The Tokens Studio root key: `$root` tokens written as a child of their group
//! (`color.blue.DEFAULT`), and read back as `$root`.
//!
//! Tokens Studio cannot hold a token that is also a group, so `a.$root` beside `a.b` fails
//! to export unless a root key says where the `$root` goes.

use kento_compiler::{
    CollisionKind, CompileError, RootKey, build_targets, check_project, import_tokens_studio,
    import_tokens_studio_with,
};
use kento_core::{Config, TargetConfig, TokenValue};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

static DIR_ID: AtomicUsize = AtomicUsize::new(0);

/// A directory under the system temp dir, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(label: &str) -> Self {
        let id = DIR_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kento-root-key-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn with_files(label: &str, files: &BTreeMap<PathBuf, String>) -> Self {
        let dir = Self::new(label);
        for (path, contents) in files {
            let dest = dir.0.join(path);
            std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
            std::fs::write(dest, contents).unwrap();
        }
        dir
    }

    /// `base` plus a `theme` axis of `light` (default, empty) and `dark`.
    fn themed(label: &str, base: &Value, dark: &Value) -> Self {
        let dir = Self::new(label);
        let resolver = json!({
            "version": "2025.10",
            "name": "root-key",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": { "theme": { "default": "light", "contexts": {
                "light": [],
                "dark": [{ "$ref": "dark.tokens.json" }]
            } } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
        });
        std::fs::write(dir.0.join("system.resolver.json"), resolver.to_string()).unwrap();
        std::fs::write(dir.0.join("base.tokens.json"), base.to_string()).unwrap();
        std::fs::write(dir.0.join("dark.tokens.json"), dark.to_string()).unwrap();
        dir
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

struct Source {
    /// Every token path of the default context.
    paths: BTreeSet<String>,
    /// Token path -> the path it references, for tokens that are references.
    aliases: BTreeMap<String, String>,
}

/// Exports the project at `at` (a directory, manifest or resolver file) as one Tokens Studio
/// document with every context and references kept, as a `tokens-studio` target would.
fn export(at: &Path, root_key: Option<&str>) -> (Source, Result<String, CompileError>) {
    let (mut config, base_dir) = Config::load_or_discover(Some(at)).expect("load project");
    config.targets = BTreeMap::from([(
        "studio".to_owned(),
        TargetConfig {
            plugin: "tokens-studio".to_owned(),
            output: PathBuf::from("out/studio.json"),
            contexts: true,
            preserve_references: true,
            root_key: root_key.map(str::to_owned),
            ..TargetConfig::default()
        },
    )]);
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
    let source = Source {
        paths: check
            .resolved
            .keys()
            .map(|p| p.as_str().to_owned())
            .collect(),
        aliases: check
            .resolved
            .keys()
            .filter_map(|path| match &check.graph.get(path)?.value {
                TokenValue::Alias(target) => {
                    Some((path.as_str().to_owned(), target.as_str().to_owned()))
                }
                TokenValue::Raw(_) => None,
            })
            .collect(),
    };
    let built = build_targets(&config, &check, &base_dir).map(|build| {
        assert_eq!(build.files.len(), 1);
        build.files[0].contents.clone()
    });
    (source, built)
}

/// One mode (`theme` context) of a project, as it resolves.
struct Mode {
    /// Token path -> the path it references, for tokens that are references in this mode.
    aliases: BTreeMap<String, String>,
    values: BTreeMap<String, Value>,
}

fn mode(at: &Path, theme: &str) -> Mode {
    let (config, base_dir) = Config::load_or_discover(Some(at)).expect("load project");
    let contexts = BTreeMap::from([("theme".to_owned(), theme.to_owned())]);
    let check = check_project(&config, &base_dir, &contexts).expect("check project");
    assert_eq!(check.error_count(), 0, "{theme}: {:?}", check.diagnostics);
    Mode {
        aliases: check
            .resolved
            .keys()
            .filter_map(|path| match &check.graph.get(path)?.value {
                TokenValue::Alias(target) => {
                    Some((path.as_str().to_owned(), target.as_str().to_owned()))
                }
                TokenValue::Raw(_) => None,
            })
            .collect(),
        values: check
            .resolved
            .iter()
            .map(|(path, token)| (path.as_str().to_owned(), token.value.clone()))
            .collect(),
    }
}

fn exported(at: &Path, root_key: &str) -> (Source, String) {
    let (source, built) = export(at, Some(root_key));
    (
        source,
        built.unwrap_or_else(|err| panic!("export with root key: {err}")),
    )
}

fn collisions(at: &Path, root_key: Option<&str>) -> Vec<kento_compiler::Collision> {
    match export(at, root_key).1 {
        Err(CompileError::Collisions(report)) => report.0,
        Err(other) => panic!("expected collisions, got error: {other}"),
        Ok(_) => panic!("expected collisions, export succeeded"),
    }
}

/// Dotted key -> `value` of every token object under one exported set.
fn studio_tokens(set: &Value) -> BTreeMap<String, Value> {
    fn walk(node: &Value, at: &str, out: &mut BTreeMap<String, Value>) {
        let Some(object) = node.as_object() else {
            return;
        };
        if let Some(value) = object.get("value") {
            out.insert(at.to_owned(), value.clone());
            return;
        }
        for (key, child) in object {
            let path = if at.is_empty() {
                key.clone()
            } else {
                format!("{at}.{key}")
            };
            walk(child, &path, out);
        }
    }
    let mut out = BTreeMap::new();
    walk(set, "", &mut out);
    out
}

/// Token path -> `$value` of every token in one DTCG document.
fn dtcg_tokens(document: &Value) -> BTreeMap<String, Value> {
    fn walk(node: &Value, at: &str, out: &mut BTreeMap<String, Value>) {
        let Some(object) = node.as_object() else {
            return;
        };
        if let Some(value) = object.get("$value") {
            out.insert(at.to_owned(), value.clone());
            return;
        }
        for (key, child) in object {
            if key.starts_with('$') && key != "$root" {
                continue;
            }
            let path = if at.is_empty() {
                key.clone()
            } else {
                format!("{at}.{key}")
            };
            walk(child, &path, out);
        }
    }
    let mut out = BTreeMap::new();
    walk(document, "", &mut out);
    out
}

fn sets_of(document: &str) -> Map<String, Value> {
    let mut sets: Map<String, Value> = serde_json::from_str(document).unwrap();
    sets.retain(|name, _| !name.starts_with('$'));
    sets
}

/// The tokens of each imported set, by set name.
fn imported_sets(files: &BTreeMap<PathBuf, String>) -> BTreeMap<String, BTreeMap<String, Value>> {
    files
        .iter()
        .filter_map(|(path, contents)| {
            let name = path.file_name()?.to_str()?.strip_suffix(".tokens.json")?;
            let document: Value = serde_json::from_str(contents).unwrap();
            Some((name.to_owned(), dtcg_tokens(&document)))
        })
        .collect()
}

/// `a.b.<key>` -> `a.b.$root`, as a token key or inside a reference.
fn with_root(name: &str, key: &str) -> String {
    match name.strip_suffix(key) {
        Some("") => "$root".to_owned(),
        Some(group) if group.ends_with('.') => format!("{group}$root"),
        _ => name.to_owned(),
    }
}

/// Export with a root key, import with the same key, and compare the result with both the
/// document and the project it came from: the same tokens in every set, `$root` tokens
/// where the project has them, and every reference naming the path the project names.
fn assert_round_trip(at: &Path, expect_roots: &[&str]) {
    let key = "DEFAULT";
    let (source, document) = exported(at, key);
    let imported =
        import_tokens_studio_with(&document, Some(&RootKey::new(key).unwrap())).expect("import");
    let sets = sets_of(&document);
    let back = imported_sets(&imported.files);
    assert_eq!(
        sets.keys().collect::<Vec<_>>().len(),
        back.len(),
        "sets: {:?} vs {:?}",
        sets.keys().collect::<Vec<_>>(),
        back.keys().collect::<Vec<_>>()
    );

    let mut union = BTreeSet::new();
    for (name, set) in &sets {
        let written = studio_tokens(set);
        let read = &back[name];
        // Every set is a mode of the project, and a reference it writes is one the project
        // holds in that mode.
        let in_mode = mode(at, name);
        let expected: BTreeSet<String> = written.keys().map(|k| with_root(k, key)).collect();
        let got: BTreeSet<String> = read.keys().cloned().collect();
        assert_eq!(expected, got, "tokens of set '{name}'");
        union.extend(got);
        for (written_key, value) in &written {
            let path = with_root(written_key, key);
            // A reference comes back naming the `$root` path; and it is the reference the
            // project itself holds.
            if let Some(target) = value
                .as_str()
                .and_then(|s| s.strip_prefix('{')?.strip_suffix('}'))
            {
                let target = with_root(target, key);
                assert_eq!(read[&path], json!(format!("{{{target}}}")), "{path}");
                assert_eq!(in_mode.aliases.get(&path), Some(&target), "{name}: {path}");
            }
        }
    }
    // Nothing of the project is missing, renamed or added: the first set is the default
    // context, whole. (Other sets may hold tokens that only their context has.)
    let order: Value = serde_json::from_str(&document).unwrap();
    let default_set = order["$metadata"]["tokenSetOrder"][0].as_str().unwrap();
    let default_paths: BTreeSet<String> = back[default_set].keys().cloned().collect();
    assert_eq!(default_paths, source.paths);
    for root in expect_roots {
        assert!(union.contains(*root), "{root} did not come back");
    }
    // Every reference the project holds to a `$root` is still that reference.
    for (path, target) in &source.aliases {
        if target.ends_with("$root") {
            assert_eq!(
                back[default_set][path],
                json!(format!("{{{target}}}")),
                "{path}"
            );
        }
    }

    // The key itself leaves no trace: another key gives the same project.
    let other = "kentoRoot";
    let (_, other_document) = exported(at, other);
    let other_imported =
        import_tokens_studio_with(&other_document, Some(&RootKey::new(other).unwrap()))
            .expect("import");
    assert_eq!(imported.files, other_imported.files);
    assert_eq!(imported.token_count, other_imported.token_count);
}

#[test]
fn basic_round_trips_with_a_root_key() {
    let at = example("basic");
    // Without the key it cannot be written at all.
    let found = collisions(&at, None);
    assert!(
        found.iter().any(|c| c.kind == CollisionKind::LeafGroup
            && c.name == "color.blue"
            && c.paths.contains(&"color.blue.$root".to_owned())),
        "{found:?}"
    );
    assert_round_trip(
        &at,
        &["color.blue.$root", "color.blue.500", "color.blue.600"],
    );
}

#[test]
fn visa_nova_round_trips_with_a_root_key() {
    let at = example("real-world/visa-nova/visa-nova.resolver.json");
    // Every default failure is a `$root` beside children, which is what the key is for.
    let found = collisions(&at, None);
    assert_ne!(found.len(), 0);
    for collision in &found {
        assert_eq!(collision.kind, CollisionKind::LeafGroup, "{collision}");
        assert!(
            collision.paths.iter().any(|p| p.ends_with(".$root")),
            "{collision}"
        );
        assert!(collision.to_string().contains("root_key = \"DEFAULT\""));
    }
    assert_round_trip(&at, &[]);
    // It has `$root` tokens beside children; they are what the default export fails on.
    let (source, _) = exported(&at, "DEFAULT");
    assert!(source.paths.iter().any(|p| p.ends_with(".$root")));
}

fn srgb(r: f64, g: f64, b: f64) -> Value {
    json!({ "colorSpace": "srgb", "components": [r, g, b] })
}

/// Light and dark, with every way a mode can treat a reference.
fn blues() -> (Value, Value) {
    let base = json!({
        "color": {
            "$type": "color",
            "blue": {
                "$root": { "$value": srgb(0.0, 0.0, 1.0), "$description": "The blue" },
                "500": { "$value": srgb(0.0, 0.2, 0.8) },
                "deep": { "$root": { "$value": srgb(0.0, 0.0, 0.4) } }
            },
            "lone": { "$root": { "$value": srgb(1.0, 0.0, 0.0) } },
            // References dark leaves alone.
            "action": { "$value": "{color.blue.$root}" },
            "link": { "$value": "{color.action}" },
            "accent": { "$value": "{color.lone.$root}" },
            "ink": { "$value": "{color.blue.deep.$root}" },
            // A plain value that dark makes a reference.
            "plain": { "$value": srgb(0.0, 0.4, 0.0) },
            // A reference that dark replaces with the very value the reference gives there.
            "pinned": { "$value": "{color.blue.$root}" },
            // A reference that dark points somewhere else.
            "moved": { "$value": "{color.blue.$root}" }
        },
        "space": { "$type": "dimension", "sm": { "$value": { "value": 4, "unit": "px" } } }
    });
    let dark = json!({
        "color": {
            "$type": "color",
            "blue": {
                "$root": { "$value": srgb(0.2, 0.4, 1.0) },
                "500": { "$value": "{color.blue.$root}" }
            },
            "plain": { "$value": "{color.blue.$root}" },
            "pinned": { "$value": srgb(0.2, 0.4, 1.0) },
            "moved": { "$value": "{color.lone.$root}" }
        }
    });
    (base, dark)
}

fn aliases(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(path, target)| ((*path).to_owned(), (*target).to_owned()))
        .collect()
}

/// A project of values the format holds exactly: what is imported exports to the same
/// bytes again, and is the same alias graph in each mode.
#[test]
fn a_root_key_export_imports_to_a_project_that_exports_the_same_document() {
    let (base, dark) = blues();
    let project = Dir::themed("same", &base, &dark);
    let (source, document) = exported(&project.0, "DEFAULT");
    let doc: Value = serde_json::from_str(&document).unwrap();
    let light = &doc["light"]["color"];
    assert_eq!(light["blue"]["DEFAULT"]["value"], "#0000ff");
    assert_eq!(light["blue"]["DEFAULT"]["description"], "The blue");
    assert_eq!(light["blue"]["500"]["value"], "#0033cc");
    assert_eq!(light["blue"]["deep"]["DEFAULT"]["value"], "#000066");
    assert_eq!(light["action"]["value"], "{color.blue.DEFAULT}");
    assert_eq!(light["link"]["value"], "{color.action}");
    assert_eq!(light["ink"]["value"], "{color.blue.deep.DEFAULT}");
    assert_eq!(light["plain"]["value"], "#006600");
    assert!(!document.contains("$root"), "{document}");

    // Dark states what it changes, as a reference where it is one, and inherits the rest.
    let dark_set = doc["dark"]["color"].as_object().unwrap();
    assert_eq!(
        dark_set.keys().collect::<Vec<_>>(),
        ["blue", "moved", "pinned", "plain"],
        "{document}"
    );
    assert_eq!(dark_set["blue"]["DEFAULT"]["value"], "#3366ff");
    assert_eq!(dark_set["blue"]["500"]["value"], "{color.blue.DEFAULT}");
    assert_eq!(dark_set["plain"]["value"], "{color.blue.DEFAULT}");
    assert_eq!(dark_set["moved"]["value"], "{color.lone.DEFAULT}");
    // A plain value that equals what the reference would give is still a plain value.
    assert_eq!(dark_set["pinned"]["value"], "#3366ff");
    assert!(doc["dark"].get("space").is_none());

    let key = RootKey::new("DEFAULT").unwrap();
    let imported = import_tokens_studio_with(&document, Some(&key)).expect("import");
    for (path, contents) in &imported.files {
        assert!(!contents.contains("DEFAULT"), "{}", path.display());
    }
    let back = Dir::with_files("same-back", &imported.files);
    let (again, second) = exported(&back.0, "DEFAULT");
    assert_eq!(document, second);
    assert_eq!(source.paths, again.paths);

    // The alias graph of each mode, in the project and in what came back.
    let shared = [
        ("color.action", "color.blue.$root"),
        ("color.link", "color.action"),
        ("color.accent", "color.lone.$root"),
        ("color.ink", "color.blue.deep.$root"),
    ];
    let mut in_light = shared.to_vec();
    in_light.extend([
        ("color.pinned", "color.blue.$root"),
        ("color.moved", "color.blue.$root"),
    ]);
    let mut in_dark = shared.to_vec();
    in_dark.extend([
        ("color.blue.500", "color.blue.$root"),
        ("color.plain", "color.blue.$root"),
        ("color.moved", "color.lone.$root"),
    ]);
    for (theme, expected) in [("light", aliases(&in_light)), ("dark", aliases(&in_dark))] {
        let (before, after) = (mode(&project.0, theme), mode(&back.0, theme));
        assert_eq!(before.aliases, expected, "{theme}: source");
        assert_eq!(after.aliases, expected, "{theme}: imported");
        assert_eq!(
            before.values.keys().collect::<Vec<_>>(),
            after.values.keys().collect::<Vec<_>>(),
            "{theme}"
        );
    }
}

/// A reference that came back is live: change a root in the imported project, in one mode,
/// and everything that refers to it there follows, while what was pinned stays.
#[test]
fn a_root_changed_after_import_reaches_what_refers_to_it_in_that_mode() {
    let (base, dark) = blues();
    let project = Dir::themed("modes", &base, &dark);
    let (_, document) = exported(&project.0, "DEFAULT");
    let key = RootKey::new("DEFAULT").unwrap();
    let imported = import_tokens_studio_with(&document, Some(&key)).expect("import");
    let back = Dir::with_files("modes-back", &imported.files);

    let before = (mode(&back.0, "light"), mode(&back.0, "dark"));
    let dark_blue = before.1.values["color.blue.$root"].clone();
    assert_ne!(before.0.values["color.blue.$root"], dark_blue);
    assert_eq!(before.1.values["color.pinned"], dark_blue);

    // Each mode's root gets a value no token has: dark's in dark's file, light's in light's.
    let set_root = |set: &str, value: &Value| {
        let file = back.0.join(format!("tokens/{set}.tokens.json"));
        let mut tokens: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let root = &mut tokens["color"]["blue"]["$root"];
        assert!(
            root.get("$value").is_some(),
            "{set} has no color.blue.$root"
        );
        root["$value"] = value.clone();
        std::fs::write(&file, tokens.to_string()).unwrap();
    };
    let (new_light, new_dark) = (srgb(0.4, 0.4, 0.4), srgb(0.6, 0.6, 0.6));
    set_root("light", &new_light);
    set_root("dark", &new_dark);

    let (light, dark) = (mode(&back.0, "light"), mode(&back.0, "dark"));
    let components = |mode: &Mode, path: &str| mode.values[path]["components"].clone();
    let followers = |mode: &Mode, paths: &[&str], to: &Value| {
        for path in paths {
            assert_eq!(components(mode, path), to["components"], "{path}");
        }
    };
    followers(
        &light,
        &[
            "color.blue.$root",
            "color.action",
            "color.link",
            "color.pinned",
            "color.moved",
        ],
        &new_light,
    );
    followers(
        &dark,
        &[
            "color.blue.$root",
            "color.blue.500",
            "color.action",
            "color.link",
            "color.plain",
        ],
        &new_dark,
    );
    // Dark pinned this one, and pointed that one at another root.
    assert_eq!(dark.values["color.pinned"], dark_blue);
    assert_eq!(dark.values["color.moved"], dark.values["color.lone.$root"]);
    // What does not refer to the root is where it was.
    for path in ["color.blue.500", "color.plain", "color.accent", "color.ink"] {
        assert_eq!(light.values[path], before.0.values[path], "{path}");
    }
    for path in ["color.accent", "color.ink", "space.sm"] {
        assert_eq!(dark.values[path], before.1.values[path], "{path}");
    }
}

/// Without the option a `$root` that has no siblings is written at its group's key, as
/// before. With it every `$root` moves to the root key, lone ones included: import turns
/// each root-key token back into a `$root`, so one rule for all of them is what makes the
/// round trip exact.
#[test]
fn a_lone_root_moves_to_the_root_key_only_when_one_is_given() {
    let base = json!({
        "a": { "$root": { "$type": "number", "$value": 1 } },
        "x": { "$type": "number", "$value": "{a.$root}" }
    });
    let project = Dir::themed("lone", &base, &json!({}));
    let (_, plain) = export(&project.0, None);
    let plain: Value = serde_json::from_str(&plain.expect("a lone root is representable")).unwrap();
    assert_eq!(plain["light"]["a"]["value"], json!(1.0));
    assert_eq!(plain["light"]["x"]["value"], "{a}");

    let (_, keyed) = exported(&project.0, "DEFAULT");
    let doc: Value = serde_json::from_str(&keyed).unwrap();
    assert_eq!(doc["light"]["a"]["DEFAULT"]["value"], json!(1.0));
    assert_eq!(doc["light"]["x"]["value"], "{a.DEFAULT}");
    let key = RootKey::new("DEFAULT").unwrap();
    let sets = imported_sets(&import_tokens_studio_with(&keyed, Some(&key)).unwrap().files);
    assert_eq!(sets["light"]["x"], "{a.$root}");
    assert!(sets["light"].contains_key("a.$root"));
}

#[test]
fn a_root_beside_a_token_named_like_the_root_key_is_a_collision_naming_both() {
    let base = json!({ "a": { "$type": "number",
        "$root": { "$value": 1 }, "DEFAULT": { "$value": 2 }, "b": { "$value": 3 } } });
    let project = Dir::themed("sibling", &base, &json!({}));
    let found = collisions(&project.0, Some("DEFAULT"));
    let hit = found
        .iter()
        .find(|c| c.kind == CollisionKind::Name && c.name == "a.DEFAULT")
        .unwrap_or_else(|| panic!("{found:?}"));
    assert_eq!(hit.paths, ["a.$root", "a.DEFAULT"], "{hit}");
    let message = hit.to_string();
    assert!(
        message.contains("'a.$root'") && message.contains("'a.DEFAULT'"),
        "{message}"
    );
    // Another key has no such sibling.
    assert!(export(&project.0, Some("base")).1.is_ok());

    // A group of that name is in the way just the same.
    let base = json!({ "a": { "$type": "number",
        "$root": { "$value": 1 }, "DEFAULT": { "deep": { "$value": 2 } } } });
    let project = Dir::themed("sibling-group", &base, &json!({}));
    let found = collisions(&project.0, Some("DEFAULT"));
    let hit = found
        .iter()
        .find(|c| c.kind == CollisionKind::LeafGroup && c.name == "a.DEFAULT")
        .unwrap_or_else(|| panic!("{found:?}"));
    assert!(hit.paths.contains(&"a.$root".to_owned()), "{hit}");
    assert!(hit.paths.contains(&"a.DEFAULT.deep".to_owned()), "{hit}");
    // The key is already in use here, so the message does not offer it again.
    assert!(!hit.to_string().contains("root_key"), "{hit}");
}

/// Import reads every token at the root key as a `$root`, so a token that really has that
/// name, with no `$root` beside it, would come back renamed.
#[test]
fn a_token_named_like_the_root_key_is_rejected_even_without_a_root_beside_it() {
    let base = json!({
        "size": { "$type": "number", "DEFAULT": { "$value": 1 } },
        "a": { "$type": "number", "$root": { "$value": 1 }, "b": { "$value": 2 } }
    });
    let project = Dir::themed("named", &base, &json!({}));
    let found = collisions(&project.0, Some("DEFAULT"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, CollisionKind::Reserved);
    assert_eq!(found[0].paths, ["size.DEFAULT"]);
    assert!(found[0].to_string().contains("root key"), "{}", found[0]);
    assert!(export(&project.0, Some("base")).1.is_ok());
}

#[test]
fn names_the_format_keeps_for_itself_are_not_root_keys() {
    for name in [
        "value",
        "type",
        "description",
        "$root",
        "$value",
        "$themes",
        "",
        "a.b",
        "{a}",
        " DEFAULT",
    ] {
        let err = RootKey::new(name).expect_err(name);
        assert!(err.to_string().starts_with("invalid root key"), "{err}");
    }
    for name in ["DEFAULT", "base", "_", "root", "Value", "500"] {
        assert_eq!(RootKey::new(name).expect(name).as_str(), name);
    }

    // A target's `root_key` is held to the same rule, and so is the WASM export.
    let (base, dark) = blues();
    let project = Dir::themed("reserved", &base, &dark);
    let err = export(&project.0, Some("value"))
        .1
        .expect_err("reserved key");
    assert!(err.to_string().contains("invalid root key"), "{err}");
}

#[test]
fn the_default_export_still_fails_and_says_how_to_use_a_root_key() {
    let (base, dark) = blues();
    let project = Dir::themed("hint", &base, &dark);
    let found = collisions(&project.0, None);
    let hit = found
        .iter()
        .find(|c| c.name == "color.blue")
        .unwrap_or_else(|| panic!("{found:?}"));
    assert_eq!(hit.kind, CollisionKind::LeafGroup);
    let message = hit.to_string();
    assert!(
        message.contains("root_key = \"DEFAULT\"") && message.contains("'color.blue.DEFAULT'"),
        "{message}"
    );

    // A one-off export (the CLI's and the npm package's) names the flag instead.
    let files = json!({
        "system.resolver.json": std::fs::read_to_string(project.0.join("system.resolver.json")).unwrap(),
        "base.tokens.json": base.to_string(),
        "dark.tokens.json": dark.to_string(),
    })
    .to_string();
    let manifest = "[project]\nname = \"hint\"\nresolver = \"system.resolver.json\"\n";
    let run = |format: &str, root_key: Option<&str>| -> Value {
        let out = kento_wasm::export_project_json(manifest, &files, "{}", format, root_key);
        serde_json::from_str(&out).unwrap()
    };
    let failed = run("tokens-studio", None);
    assert_eq!(failed["ok"], false);
    let text = failed["diagnostics"].to_string();
    assert!(
        text.contains("--root-key DEFAULT") && text.contains("color.blue"),
        "{text}"
    );
    assert!(!text.contains("root_key ="), "{text}");

    let keyed = run("tokens-studio", Some("DEFAULT"));
    assert_eq!(keyed["ok"], true, "{keyed}");
    let document = keyed["files"][0]["contents"].as_str().unwrap();
    assert!(document.contains("\"DEFAULT\""), "{document}");

    for (format, key) in [("figma", "DEFAULT"), ("tokens-studio", "value")] {
        let refused = run(format, Some(key));
        assert_eq!(refused["ok"], false, "{format} {key}");
        assert!(refused["diagnostics"].to_string().contains("root key"));
    }
}

/// A document written by hand or by Tokens Studio itself, not by Kento.
#[test]
fn import_maps_the_root_key_to_root_in_every_set_and_only_when_asked() {
    let document = json!({
        "global": {
            "color": {
                "blue": {
                    "DEFAULT": { "value": "#0000ff", "type": "color" },
                    "500": { "value": "#0033cc", "type": "color" }
                },
                "action": { "value": "{color.blue.DEFAULT}", "type": "color" },
                "DEFAULT": { "deep": { "value": "#000000", "type": "color" } }
            },
            "DEFAULT": { "value": "4", "type": "number" },
            "top": { "value": "{DEFAULT}", "type": "number" }
        },
        "dark": {
            "color": {
                "blue": { "DEFAULT": { "value": "#3366ff", "type": "color" } },
                "hover": { "value": "{color.blue.DEFAULT}", "type": "color" },
                "keep": { "value": "{color.DEFAULT.deep}", "type": "color" }
            }
        },
        "$themes": [],
        "$metadata": { "tokenSetOrder": ["global", "dark"] }
    })
    .to_string();

    let key = RootKey::new("DEFAULT").unwrap();
    let keyed = import_tokens_studio_with(&document, Some(&key)).expect("import");
    let sets = imported_sets(&keyed.files);
    assert!(sets["global"].contains_key("color.blue.$root"));
    assert!(sets["global"].contains_key("color.blue.500"));
    assert!(sets["global"].contains_key("$root"));
    assert_eq!(sets["global"]["color.action"], "{color.blue.$root}");
    assert_eq!(sets["global"]["top"], "{$root}");
    assert!(sets["dark"].contains_key("color.blue.$root"));
    assert_eq!(sets["dark"]["color.hover"], "{color.blue.$root}");
    // A group of that name is a group, and a reference through it is left alone.
    assert!(sets["global"].contains_key("color.DEFAULT.deep"));
    assert_eq!(sets["dark"]["color.keep"], "{color.DEFAULT.deep}");

    // Without the option nothing is renamed, and the plain entry point is that.
    let plain = import_tokens_studio_with(&document, None).expect("import");
    assert_eq!(plain.files, import_tokens_studio(&document).unwrap().files);
    let sets = imported_sets(&plain.files);
    assert!(sets["global"].contains_key("color.blue.DEFAULT"));
    assert_eq!(sets["global"]["color.action"], "{color.blue.DEFAULT}");
    assert!(!sets["global"].keys().any(|path| path.contains("$root")));
    assert_eq!(keyed.token_count, plain.token_count);
}

// ---------------------------------------------------------------------------------------------
// Review of the root key
// ---------------------------------------------------------------------------------------------

fn cli() -> PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let status = Command::new("cargo")
            .args(["build", "-p", "kento-cli", "--quiet"])
            .current_dir(workspace_root)
            .status()
            .expect("build kento-cli");
        assert!(status.success());
        workspace_root.join("target/debug/kento")
    })
    .clone()
}

fn kento(dir: &Path, args: &[&str]) -> Output {
    Command::new(cli())
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run kento")
}

/// #1. A `$root` at the top of the document has no group whose key it could take: without
/// a root key it is written under its own name, as it always was, and only a key moves it.
#[test]
fn a_document_level_root_is_written_with_and_without_a_root_key() {
    let base = json!({
        "$root": { "$type": "number", "$value": 3 },
        "top": { "$type": "number", "$value": "{$root}" }
    });
    let dark = json!({ "extra": { "$type": "number", "$value": 1 } });
    let project = Dir::themed("bare", &base, &dark);

    let (_, plain) = export(&project.0, None);
    let plain = plain.expect("unkeyed export");
    let doc: Value = serde_json::from_str(&plain).unwrap();
    assert_eq!(doc["light"]["$root"]["value"], json!(3.0), "{plain}");
    assert_eq!(doc["light"]["top"]["value"], "{$root}", "{plain}");
    let sets = imported_sets(&import_tokens_studio(&plain).unwrap().files);
    assert_eq!(sets["light"]["top"], "{$root}");
    assert!(sets["light"].contains_key("$root"));

    let (_, keyed) = exported(&project.0, "DEFAULT");
    let doc: Value = serde_json::from_str(&keyed).unwrap();
    assert_eq!(doc["light"]["DEFAULT"]["value"], json!(3.0), "{keyed}");
    assert_eq!(doc["light"]["top"]["value"], "{DEFAULT}", "{keyed}");
    assert!(!keyed.contains("$root"), "{keyed}");
    let key = RootKey::new("DEFAULT").unwrap();
    let imported = import_tokens_studio_with(&keyed, Some(&key)).unwrap();
    let sets = imported_sets(&imported.files);
    assert_eq!(sets["light"]["top"], "{$root}");
    assert!(sets["light"].contains_key("$root"));
    let back = Dir::with_files("bare-back", &imported.files);
    assert_eq!(exported(&back.0, "DEFAULT").1, keyed);

    // The one-off export of the CLI, too.
    let out = kento(
        &project.0,
        &["export", "tokens-studio", "--preserve-references"],
    );
    assert!(out.status.success(), "{out:?}");
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["global"]["$root"]["value"], json!(3.0));
    assert_eq!(doc["global"]["top"]["value"], "{$root}");
}

/// #2a. `kento export tokens-studio --root-key` keeps references without being asked; the
/// unkeyed export still writes values unless `--preserve-references` is given.
#[test]
fn the_cli_keeps_references_with_a_root_key_and_in_every_mode() {
    // Codex's case: light has root 1, `b` referring to it and `c` 0; dark has root 2 and
    // points `c` at it.
    let base = json!({ "a": { "$type": "number",
        "$root": { "$value": 1 }, "b": { "$value": "{a.$root}" }, "c": { "$value": 0 } } });
    let dark = json!({ "a": { "$type": "number",
        "$root": { "$value": 2 }, "c": { "$value": "{a.$root}" } } });
    let project = Dir::themed("cli-modes", &base, &dark);
    std::fs::write(
        project.0.join("kento.toml"),
        "[project]\nname = \"modes\"\nresolver = \"system.resolver.json\"\n",
    )
    .unwrap();

    let out = kento(
        &project.0,
        &["export", "tokens-studio", "--root-key", "DEFAULT"],
    );
    assert!(out.status.success(), "{out:?}");
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["global"]["a"]["b"]["value"], "{a.DEFAULT}");

    let out = kento(
        &project.0,
        &[
            "export",
            "tokens-studio",
            "--root-key",
            "DEFAULT",
            "--all-contexts",
            "-o",
            "studio.json",
        ],
    );
    assert!(out.status.success(), "{out:?}");
    let text = std::fs::read_to_string(project.0.join("studio.json")).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(doc["light"]["a"]["b"]["value"], "{a.DEFAULT}", "{text}");
    assert_eq!(doc["light"]["a"]["c"]["value"], json!(0.0), "{text}");
    assert_eq!(doc["dark"]["a"]["DEFAULT"]["value"], json!(2.0), "{text}");
    assert_eq!(doc["dark"]["a"]["c"]["value"], "{a.DEFAULT}", "{text}");
    assert!(doc["dark"]["a"].get("b").is_none(), "{text}");

    // Imported, both of dark's references follow dark's root.
    let out = kento(
        &project.0,
        &[
            "import",
            "tokens-studio",
            "studio.json",
            "--root-key",
            "DEFAULT",
            "--out",
            "back",
        ],
    );
    assert!(out.status.success(), "{out:?}");
    let back = project.0.join("back");
    let dark_mode = mode(&back, "dark");
    assert_eq!(
        dark_mode.aliases,
        aliases(&[("a.b", "a.$root"), ("a.c", "a.$root")])
    );
    assert_eq!(mode(&back, "light").aliases, aliases(&[("a.b", "a.$root")]));
    let file = back.join("tokens/dark.tokens.json");
    let mut tokens: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    tokens["a"]["$root"]["$value"] = json!(9.5);
    std::fs::write(&file, tokens.to_string()).unwrap();
    let dark_mode = mode(&back, "dark");
    assert_eq!(dark_mode.values["a.b"], json!(9.5));
    assert_eq!(dark_mode.values["a.c"], json!(9.5));
    assert_eq!(mode(&back, "light").values["a.b"], json!(1.0));

    // No key: values, as before, unless references are asked for.
    let lone = Dir::themed(
        "cli-plain",
        &json!({ "a": { "$type": "number", "$value": 1 }, "b": { "$type": "number", "$value": "{a}" } }),
        &json!({}),
    );
    let out = kento(&lone.0, &["export", "tokens-studio"]);
    assert!(out.status.success(), "{out:?}");
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["global"]["b"]["value"], json!(1.0));
    let out = kento(
        &lone.0,
        &["export", "tokens-studio", "--preserve-references"],
    );
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["global"]["b"]["value"], "{a}");

    // A name is required, and a flag is not one.
    for args in [
        &["export", "tokens-studio", "--root-key"][..],
        &["export", "tokens-studio", "--root-key", "--all-contexts"][..],
        &[
            "import",
            "tokens-studio",
            "studio.json",
            "--out",
            "nowhere",
            "--root-key",
        ][..],
    ] {
        let out = kento(&project.0, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
    }
    assert!(!project.0.join("nowhere").exists());
}

/// #3. A document that spells a group's root both ways has two tokens for one `$root`.
#[test]
fn import_rejects_a_group_that_has_both_the_root_key_and_a_root() {
    let keyed = r#""DEFAULT":{"value":2,"type":"number"}"#;
    let root = r#""$root":{"$value":1,"$type":"number"}"#;
    let key = RootKey::new("DEFAULT").unwrap();
    for (first, second) in [(keyed, root), (root, keyed)] {
        for (document, at) in [
            (
                format!(r#"{{"global":{{"a":{{{first},{second}}}}}}}"#),
                "a.",
            ),
            (
                format!(
                    r#"{{"global":{{"ok":{{"value":1,"type":"number"}}}},"dark mode":{{"a":{{"b":{{"c":{{{first},{second},"x":{{"value":1,"type":"number"}}}}}}}}}}}}"#
                ),
                "a.b.c.",
            ),
            (format!(r#"{{"global":{{{first},{second}}}}}"#), ""),
        ] {
            let err = import_tokens_studio_with(&document, Some(&key))
                .expect_err("two tokens for one root")
                .to_string();
            let set = if at == "a.b.c." {
                "dark mode"
            } else {
                "global"
            };
            assert!(err.contains(&format!("set '{set}'")), "{err}");
            assert!(err.contains(&format!("'{at}DEFAULT'")), "{err}");
            assert!(err.contains(&format!("'{at}$root'")), "{err}");
            // Without the key they are two tokens, as they are in the document.
            let plain = import_tokens_studio(&document).expect("no key, no collision");
            assert_eq!(plain.token_count, if set == "global" { 2 } else { 4 });

            // The command writes nothing.
            let dir = Dir::new("both");
            std::fs::write(dir.0.join("doc.json"), &document).unwrap();
            let out = kento(
                &dir.0,
                &[
                    "import",
                    "tokens-studio",
                    "doc.json",
                    "--root-key",
                    "DEFAULT",
                    "--out",
                    "dest",
                ],
            );
            assert!(!out.status.success(), "{out:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("$root"),
                "{out:?}"
            );
            assert!(!dir.0.join("dest").exists());
        }
    }
    // A group at the key beside a root is no collision: only a token is renamed.
    let fine = r#"{"global":{"a":{"DEFAULT":{"x":{"value":2,"type":"number"}},"$root":{"$value":1,"$type":"number"}}}}"#;
    let sets = imported_sets(&import_tokens_studio_with(fine, Some(&key)).unwrap().files);
    assert!(sets["global"].contains_key("a.$root") && sets["global"].contains_key("a.DEFAULT.x"));
}

/// #4. Only a whole `{...}` span that names a token at the root key is a reference to it.
#[test]
fn import_rewrites_references_and_leaves_other_text_alone() {
    let document = json!({
        "global": {
            "font": {
                "DEFAULT": { "value": "Inter", "type": "fontFamilies" },
                "odd": { "value": "Foo.DEFAULT}", "type": "fontFamilies" },
                "odder": { "value": "{font.DEFAULT", "type": "fontFamilies" },
                "none": { "value": "{nothing.DEFAULT}", "type": "other" },
                "two": { "value": "{font.DEFAULT}, {font.DEFAULT} font.DEFAULT} {{font.DEFAULT}", "type": "other" },
                "ref": { "value": "{font.DEFAULT}", "type": "fontFamilies" },
                "list": {
                    "value": ["{font.DEFAULT}", "Foo.DEFAULT}", "{nothing.DEFAULT}", "DEFAULT"],
                    "type": "fontFamilies"
                },
                "text": {
                    "value": {
                        "fontFamily": "{font.DEFAULT}",
                        "note": "font.DEFAULT}",
                        "nested": { "deep": ["{font.DEFAULT}", "{DEFAULT}"] }
                    },
                    "type": "typography",
                    "description": "uses {font.DEFAULT}"
                }
            }
        }
    })
    .to_string();
    let key = RootKey::new("DEFAULT").unwrap();
    let imported = import_tokens_studio_with(&document, Some(&key)).expect("import");
    let sets = imported_sets(&imported.files);
    let font = |name: &str| sets["global"][&format!("font.{name}")].clone();
    assert_eq!(font("$root"), "Inter");
    assert_eq!(font("odd"), "Foo.DEFAULT}");
    assert_eq!(font("odder"), "{font.DEFAULT");
    assert_eq!(font("none"), "{nothing.DEFAULT}");
    assert_eq!(
        font("two"),
        "{font.$root}, {font.$root} font.DEFAULT} {{font.$root}"
    );
    assert_eq!(font("ref"), "{font.$root}");
    assert_eq!(
        font("list"),
        json!([
            "{font.$root}",
            "Foo.DEFAULT}",
            "{nothing.DEFAULT}",
            "DEFAULT"
        ])
    );
    assert_eq!(
        font("text"),
        json!({
            "fontFamily": "{font.$root}",
            "note": "font.DEFAULT}",
            "nested": { "deep": ["{font.$root}", "{DEFAULT}"] }
        })
    );
    // A description is prose, not a value.
    let file = &imported.files[Path::new("tokens/global.tokens.json")];
    assert!(file.contains("uses {font.DEFAULT}"), "{file}");

    // A literal that ends like a reference survives export and import, beside a real one.
    let base = json!({ "font": { "$type": "fontFamily",
        "$root": { "$value": "Foo.DEFAULT}" },
        "b": { "$value": "{font.$root}" },
        "c": { "$value": ["Bar.DEFAULT}", "Baz"] } } });
    let project = Dir::themed("literal", &base, &json!({}));
    let (_, keyed) = exported(&project.0, "DEFAULT");
    let sets = imported_sets(&import_tokens_studio_with(&keyed, Some(&key)).unwrap().files);
    assert_eq!(sets["light"]["font.$root"], "Foo.DEFAULT}");
    assert_eq!(sets["light"]["font.b"], "{font.$root}");
    assert_eq!(sets["light"]["font.c"], json!(["Bar.DEFAULT}", "Baz"]));
}

/// The single-file export takes the key as well.
#[test]
fn the_single_file_export_takes_a_root_key() {
    let tokens = json!({ "a": { "$type": "number",
        "$root": { "$value": 1 }, "b": { "$value": "{a.$root}" } } })
    .to_string();
    let run = |root_key: Option<&str>| -> Value {
        let out =
            kento_wasm::export_tokens_studio_json_with(&tokens, true, root_key.map(str::to_owned));
        serde_json::from_str(&out).unwrap()
    };
    let plain = run(None);
    assert_eq!(plain["ok"], false);
    assert!(
        plain["diagnostics"]
            .to_string()
            .contains("--root-key DEFAULT"),
        "{plain}"
    );
    assert_eq!(
        plain,
        serde_json::from_str::<Value>(&kento_wasm::export_tokens_studio_json(&tokens, true))
            .unwrap()
    );

    let keyed = run(Some("DEFAULT"));
    assert_eq!(keyed["ok"], true, "{keyed}");
    let doc: Value = serde_json::from_str(keyed["output"].as_str().unwrap()).unwrap();
    assert_eq!(doc["global"]["a"]["DEFAULT"]["value"], json!(1.0));
    assert_eq!(doc["global"]["a"]["b"]["value"], "{a.DEFAULT}");

    let refused = run(Some("value"));
    assert_eq!(refused["ok"], false);
    assert!(
        refused["diagnostics"]
            .to_string()
            .contains("invalid root key"),
        "{refused}"
    );
}

/// A typography that themes share and disagree on gets no number of the import's beside
/// it, so there is nothing for a root key of that name to collide with; the command says
/// what it left for the check.
#[test]
fn the_cli_warns_of_a_shared_line_height_and_generates_nothing_under_any_root_key() {
    let theme = |name: &str| json!({ "name": name, "selectedTokenSets": { name: "enabled", "common": "enabled" } });
    let document = json!({
        "$themes": [theme("light"), theme("dark")],
        "common": { "body": { "type": "typography", "value": {
            "fontFamily": "Inter", "fontSize": "16px", "fontWeight": "400", "lineHeight": "{lh}"
        } } },
        "light": { "lh": { "type": "lineHeights", "value": 24 } },
        "dark": { "lh": { "type": "lineHeights", "value": 20 } }
    });
    let dir = Dir::new("warned");
    std::fs::write(dir.0.join("studio.json"), document.to_string()).unwrap();
    let out = kento(
        &dir.0,
        &[
            "import",
            "tokens-studio",
            "studio.json",
            "--root-key",
            "body-line-height",
            "--out",
            "back",
        ],
    );
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("warning: typography 'body' (tokens/common.tokens.json)")
            && stderr.contains("1.5 in light; 1.25 in dark"),
        "{stderr}"
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Imported 3 token(s)"));
    let common: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.0.join("back/tokens/common.tokens.json")).unwrap(),
    )
    .unwrap();
    let names: Vec<&String> = common.as_object().unwrap().keys().collect();
    assert_eq!(names, ["body"]);
    assert_eq!(common["body"]["$value"]["lineHeight"], "{lh}px");
    let resolver = std::fs::read_to_string(dir.0.join("back/system.resolver.json")).unwrap();
    assert!(
        !resolver.contains("line-height") && !resolver.contains("$value"),
        "{resolver}"
    );
    let check = kento(&dir.0.join("back"), &["check"]);
    assert!(!check.status.success());
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    assert!(text.contains("K202") && text.contains("{lh}px"), "{text}");
}
