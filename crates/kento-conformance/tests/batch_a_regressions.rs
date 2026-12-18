//! Regressions for crashes and silent data loss that the emission ledger now reports.
//!
//! Every fixture is a resolver project built through the real pipeline. The collisions are
//! found from what the generators record as they write, never from a prediction of their
//! output; each test also keeps a neighbouring legal layout building.

use kento_compiler::{
    BuildOutput, Collision, CollisionKind, CompileError, ContextSnapshot, MultiAxisIR,
    StrandedReason, StrandedTokenReport, build_targets, check_project, export_figma_variables,
    export_tokens_studio, generate_context_stylesheet, generate_context_stylesheet_from_ir,
    generate_multi_context_android_xml, generate_multi_context_lit, generate_multi_context_panda,
    generate_multi_context_scss, generate_multi_context_stylex,
    generate_multi_context_vanilla_extract, generate_multi_context_xcassets, import_tokens_studio,
    ledger, render_multi_axis_rn, render_multi_axis_typescript,
};
use kento_core::Config;
use kento_plugin::GenerateContext;
use kento_resolver::{ResolverDocument, resolve_document_file};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

fn number(value: f64) -> Value {
    json!({ "$type": "number", "$value": value })
}

fn color(l: f64) -> Value {
    json!({ "$type": "color", "$value": { "colorSpace": "srgb", "components": [l, l, l] } })
}

fn alias(to: &str) -> Value {
    json!({ "$type": "color", "$value": format!("{{{to}}}") })
}

static PROJECT_ID: AtomicUsize = AtomicUsize::new(0);

struct Project {
    dir: PathBuf,
}

impl Project {
    /// One `theme` axis; the first context is its default.
    fn new(label: &str, base: &Value, contexts: &[(&str, Value)], targets: &str) -> Self {
        let id = PROJECT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kento-batch-a-{label}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut map = serde_json::Map::new();
        for (n, (context, tokens)) in contexts.iter().enumerate() {
            let file = format!("context-{n}.tokens.json");
            std::fs::write(dir.join(&file), tokens.to_string()).unwrap();
            map.insert((*context).to_owned(), json!([{ "$ref": file }]));
        }
        let resolver = json!({
            "version": "2025.10",
            "name": "batch-a",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": { "theme": { "default": contexts[0].0, "contexts": map } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
        });
        std::fs::write(dir.join("system.resolver.json"), resolver.to_string()).unwrap();
        std::fs::write(dir.join("base.tokens.json"), base.to_string()).unwrap();
        std::fs::write(
            dir.join("kento.toml"),
            format!(
                "[project]\nname = \"batch-a\"\nresolver = \"system.resolver.json\"\n\n[validation]\nstrict = false\n{targets}"
            ),
        )
        .unwrap();
        Self { dir }
    }

    /// Several axes, each with an empty default `light` and one other context.
    fn axes(label: &str, base: &Value, axes: &[(&str, &str, Value)], targets: &str) -> Self {
        let project = Self::new(label, base, &[("light", json!({}))], targets);
        let mut modifiers = serde_json::Map::new();
        let mut order = vec![json!({ "$ref": "#/sets/base" })];
        for (n, (axis, context, tokens)) in axes.iter().enumerate() {
            let file = format!("axis-{n}.tokens.json");
            std::fs::write(project.dir.join(&file), tokens.to_string()).unwrap();
            modifiers.insert(
                (*axis).to_owned(),
                json!({ "default": "light", "contexts": {
                    "light": [], *context: [{ "$ref": file }]
                } }),
            );
            order.push(json!({ "$ref": format!("#/modifiers/{axis}") }));
        }
        let resolver = json!({
            "version": "2025.10",
            "name": "batch-a",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": modifiers,
            "resolutionOrder": order
        });
        std::fs::write(
            project.dir.join("system.resolver.json"),
            resolver.to_string(),
        )
        .unwrap();
        project
    }

    /// `light` (default, empty) and `dark`.
    fn themed(label: &str, base: &Value, dark: &Value, targets: &str) -> Self {
        Self::new(
            label,
            base,
            &[("light", json!({})), ("dark", dark.clone())],
            targets,
        )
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
                assert!(!self.dir.join("out").exists(), "failed build wrote output");
                assert!(
                    report.to_string().contains("no files were written"),
                    "{report}"
                );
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

fn target(plugin: &str, extra: &str) -> String {
    let file = match plugin {
        "xcassets" => "Tokens.xcassets",
        "android-xml" => "values/tokens.xml",
        _ => "tokens.txt",
    };
    format!(
        "\n[targets.{plugin}]\nplugin = \"{plugin}\"\noutput = \"out/{plugin}/{file}\"\ncontexts = true\n{extra}\n"
    )
}

fn file<'a>(build: &'a BuildOutput, suffix: &str) -> &'a str {
    build
        .files
        .iter()
        .find(|f| f.path.to_string_lossy().ends_with(suffix))
        .map_or_else(
            || {
                let have: Vec<_> = build.files.iter().map(|f| f.path.clone()).collect();
                panic!("no output file ending in {suffix}: {have:?}")
            },
            |f| f.contents.as_str(),
        )
}

/// One collision of `kind` whose scope contains `scope` and whose text names every `needle`.
fn expect<'a>(
    found: &'a [Collision],
    kind: CollisionKind,
    scope: &str,
    needles: &[&str],
) -> &'a Collision {
    let hit = found
        .iter()
        .find(|c| c.kind == kind && c.scope.contains(scope))
        .unwrap_or_else(|| panic!("no {kind:?} collision in '{scope}': {found:#?}"));
    let text = hit.to_string();
    for needle in needles {
        assert!(text.contains(needle), "diagnostic lacks '{needle}': {text}");
    }
    hit
}

// ---------------------------------------------------------------------------------------------
// A1: Tokens Studio export
// ---------------------------------------------------------------------------------------------

#[test]
fn a1_tokens_studio_root_and_value_tokens_collide_instead_of_overwriting() {
    let project = Project::themed(
        "studio",
        &json!({ "a": { "$root": number(1.0), "value": number(2.0) } }),
        &json!({}),
        &target("tokens-studio", ""),
    );
    let found = project.collisions();
    expect(
        &found,
        CollisionKind::LeafGroup,
        "Tokens Studio set",
        &["a.$root", "a.value", "tokens-studio", "exclude"],
    );
}

#[test]
fn a1_tokens_studio_blocked_descent_is_a_collision_not_a_panic() {
    let base = json!({ "a": { "$root": number(1.0), "value": { "x": number(2.0) } } });
    let project = Project::themed(
        "studio-panic",
        &base,
        &json!({}),
        &target("tokens-studio", ""),
    );
    let found = project.collisions();
    expect(
        &found,
        CollisionKind::LeafGroup,
        "Tokens Studio set",
        &["a.$root", "a.value.x", "exclude"],
    );

    // The public exporter itself (no build around it) must not panic either, and the checked
    // export used by `kento export` reports the same collision without an `exclude` hint.
    let flat = Project::themed("studio-direct", &base, &json!({}), "");
    let (config, base_dir) = Config::load_or_discover(Some(&flat.dir)).unwrap();
    let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
    let sets = BTreeMap::from([("global".to_owned(), check.resolved.clone())]);
    let _ = export_tokens_studio(&check.graph, "global", &sets, false);
    let report = ledger::checked_export("export", "tokens-studio", Path::new("out.json"), || {
        export_tokens_studio(&check.graph, "global", &sets, false)
    })
    .expect_err("collision");
    let text = report.to_string();
    assert!(
        text.contains("a.$root") && text.contains("a.value.x"),
        "{text}"
    );
    assert!(!text.contains("exclude"), "{text}");
}

#[test]
fn a1_tokens_studio_plain_groups_lone_roots_and_modes_still_export() {
    // A `$root` token with no siblings is simply the token at its group's key.
    let project = Project::themed(
        "studio-ok",
        &json!({
            "a": { "b": number(1.0), "c": number(2.0) },
            "d": number(3.0),
            "e": { "$root": number(5.0) },
            "values": { "typed": number(7.0) }
        }),
        &json!({ "d": number(4.0) }),
        &target("tokens-studio", ""),
    );
    let build = project.build().expect("legal export");
    let exported = file(&build, "tokens.txt");
    let doc: Value = serde_json::from_str(exported).unwrap();
    assert_eq!(doc["light"]["a"]["b"]["value"], json!(1.0));
    assert_eq!(doc["light"]["e"]["value"], json!(5.0));
    assert_eq!(doc["light"]["values"]["typed"]["value"], json!(7.0));
    assert_eq!(doc["dark"]["d"]["value"], json!(4.0));

    // What was exported comes back: every token of the default set, by path and value.
    let imported = import_tokens_studio(exported).expect("import");
    assert_eq!(imported.token_count, 6, "5 in light, 1 override in dark");
    let light: Value =
        serde_json::from_str(&imported.files[Path::new("tokens/light.tokens.json")]).unwrap();
    assert_eq!(light["a"]["c"]["$value"], json!(2.0));
    assert_eq!(light["e"]["$value"], json!(5.0));
    assert_eq!(light["values"]["typed"]["$value"], json!(7.0));
}

/// Review #1: a token that is also a group cannot be written, whichever sorts first.
#[test]
fn a1_review_a_root_token_beside_children_is_rejected_in_either_order() {
    // `!child` sorts before `$root`, `child` after it: the old writer lost the child in one
    // order and kept an unreadable tree in the other.
    for child in ["child", "!child"] {
        let project = Project::themed(
            "studio-root",
            &json!({ "a": { "$root": number(1.0), child: number(2.0) } }),
            &json!({}),
            &target("tokens-studio", ""),
        );
        let found = project.collisions();
        assert_eq!(found.len(), 1, "{found:#?}");
        expect(
            &found,
            CollisionKind::LeafGroup,
            "Tokens Studio set 'light'",
            &[
                "'a.$root'",
                &format!("'a.{child}'"),
                "nested key 'a'",
                "exclude",
            ],
        );
    }

    // The same through the checked standalone export, as `kento export` runs it.
    let flat = Project::themed(
        "studio-root-direct",
        &json!({ "a": { "$root": number(1.0), "!child": number(2.0) } }),
        &json!({}),
        "",
    );
    let (config, base_dir) = Config::load_or_discover(Some(&flat.dir)).unwrap();
    let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
    let sets = BTreeMap::from([("global".to_owned(), check.resolved.clone())]);
    let report = ledger::checked_export("export", "tokens-studio", Path::new("out.json"), || {
        export_tokens_studio(&check.graph, "global", &sets, false)
    })
    .expect_err("collision");
    let text = report.to_string();
    assert!(
        text.contains("a.$root") && text.contains("a.!child"),
        "{text}"
    );
}

/// Review #1: `value`, `type` and `description` are the format's own field names.
#[test]
fn a1_review_tokens_named_like_tokens_studio_fields_are_rejected() {
    // `a.value` beside `a.other`: an importer reads `a` as one token and loses `other`.
    let project = Project::themed(
        "studio-value",
        &json!({ "a": { "value": number(2.0), "other": number(1.0) } }),
        &json!({}),
        &target("tokens-studio", ""),
    );
    let found = project.collisions();
    assert_eq!(found.len(), 1, "{found:#?}");
    expect(
        &found,
        CollisionKind::Reserved,
        "Tokens Studio set 'light'",
        &[
            "token 'a.value'",
            "'value'",
            "misread or lost on import",
            "exclude",
        ],
    );

    // Alone, and as a group on the way to a token; `type` and `description` likewise.
    for path in [
        json!({ "a": { "value": number(1.0) } }),
        json!({ "value": { "x": number(1.0) } }),
        json!({ "a": { "type": number(1.0) } }),
        json!({ "description": { "x": { "y": number(1.0) } } }),
    ] {
        let project = Project::themed(
            "studio-field",
            &path,
            &json!({}),
            &target("tokens-studio", ""),
        );
        let found = project.collisions();
        assert!(
            found.iter().all(|c| c.kind == CollisionKind::Reserved) && found.len() == 1,
            "{path}: {found:#?}"
        );
    }
}

/// Review #6: a set is a key of the document, next to `$themes` and `$metadata`.
#[test]
fn a1_review_a_context_named_like_a_document_key_is_rejected() {
    for name in ["$themes", "$metadata"] {
        let project = Project::new(
            "studio-set",
            &json!({ "a": number(1.0) }),
            &[("light", json!({})), (name, json!({ "a": number(2.0) }))],
            &target("tokens-studio", ""),
        );
        let found = project.collisions();
        assert_eq!(found.len(), 1, "{found:#?}");
        expect(
            &found,
            CollisionKind::Generated,
            "Tokens Studio document keys",
            &[
                &format!("'{name}'"),
                "a token set",
                // `$themes` is Tokens Studio's key whether or not this document has the list.
                if name == "$themes" {
                    "the `$themes` list of the document"
                } else {
                    "the generated `$metadata` object"
                },
            ],
        );
    }
}

// ---------------------------------------------------------------------------------------------
// A2: Figma export
// ---------------------------------------------------------------------------------------------

#[test]
fn a2_figma_variables_with_one_name_in_a_collection_collide() {
    let base = json!({ "a/b": color(1.0), "a": { "b": color(0.0) } });
    let project = Project::themed("figma", &base, &json!({}), &target("figma", ""));
    let found = project.collisions();
    expect(
        &found,
        CollisionKind::Name,
        "Figma variable names",
        &["'a.b'", "'a/b'", "collection", "exclude"],
    );

    let flat = Project::themed("figma-direct", &base, &json!({}), "");
    let (config, base_dir) = Config::load_or_discover(Some(&flat.dir)).unwrap();
    let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
    let modes = BTreeMap::from([("default".to_owned(), check.resolved.clone())]);
    let report = ledger::checked_export("export", "figma", Path::new("out.json"), || {
        export_figma_variables(&check.graph, "default", &modes, false)
    })
    .expect_err("collision");
    assert!(report.to_string().contains("a/b"), "{report}");
}

#[test]
fn a2_figma_one_variable_across_modes_is_one_name() {
    let project = Project::themed(
        "figma-ok",
        &json!({ "a": { "b": color(0.0), "c": color(1.0) } }),
        &json!({ "a": { "b": color(0.5) } }),
        &target("figma", ""),
    );
    project
        .build()
        .expect("a variable with two mode values is legal");
}

// ---------------------------------------------------------------------------------------------
// A3: Android qualifier files
// ---------------------------------------------------------------------------------------------

#[test]
fn a3_android_qualifier_collision_survives_the_base_comparison() {
    // Dark adds `a-b` (white), which shares `a_b` with the unchanged base token (black). The
    // black entry wins the map and equals the base, so the qualifier diff is empty.
    let project = Project::themed(
        "android",
        &json!({ "a_b": color(0.0) }),
        &json!({ "a-b": color(1.0) }),
        &target("android-xml", ""),
    );
    let found = project.collisions();
    expect(
        &found,
        CollisionKind::Name,
        "Android @color resources",
        &["'a_b'", "'a-b'", "android-xml", "exclude"],
    );
}

#[test]
fn a3_android_unchanged_qualifier_entries_stay_out_of_the_ledger() {
    let project = Project::themed(
        "android-ok",
        &json!({ "a": color(0.0), "b": color(0.2) }),
        &json!({ "b": color(0.8) }),
        &target("android-xml", ""),
    );
    let build = project.build().expect("legal qualifier override");
    let night = file(&build, "values-night/tokens.xml");
    assert!(
        night.contains("name=\"b\"") && !night.contains("name=\"a\""),
        "{night}"
    );
    let night_records: Vec<&str> = build
        .ledger
        .records()
        .iter()
        .filter(|r| {
            build
                .ledger
                .files_of(r)
                .any(|f| f.to_string_lossy().contains("values-night"))
        })
        .map(|r| r.name.as_str())
        .collect();
    assert!(
        night_records.iter().all(|name| *name == "b"),
        "{night_records:?}"
    );

    // No override at all: no qualifier file and nothing recorded for one.
    let same = Project::themed(
        "android-same",
        &json!({ "a": color(0.0) }),
        &json!({}),
        &target("android-xml", ""),
    );
    let build = same.build().expect("builds");
    assert_eq!(build.files.len(), 1);
}

// ---------------------------------------------------------------------------------------------
// A4: generated helper and context identifiers
// ---------------------------------------------------------------------------------------------

fn varying(contexts: &[&str], targets: &str, label: &str) -> Project {
    let mut all = vec![("light", json!({}))];
    for (n, context) in contexts.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        all.push((context, json!({ "x": number(2.0 + n as f64) })));
    }
    Project::new(label, &json!({ "x": number(1.0) }), &all, targets)
}

#[test]
fn a4_context_names_that_take_a_generated_helper_name_collide() {
    for (plugin, contexts, name, scope) in [
        ("flutter", &["lerp"][..], "lerp", "class KentoTheme"),
        (
            "flutter",
            &["copy-with"][..],
            "copyWith",
            "class KentoTheme",
        ),
        (
            "kotlin",
            &["local"][..],
            "LocalKentoTheme",
            "Kotlin properties",
        ),
        (
            "swift",
            &["dark", "adaptive"][..],
            "adaptive",
            "extension KentoTheme",
        ),
    ] {
        let project = varying(contexts, &target(plugin, ""), "helper");
        let found = project.collisions();
        let hit = expect(
            &found,
            CollisionKind::Generated,
            scope,
            &[name, plugin, "context"],
        );
        assert_eq!(hit.name, name, "{plugin}");
    }
}

#[test]
fn a4_contexts_that_fold_to_one_identifier_collide() {
    let twins = &["high-contrast", "high_contrast"][..];
    for (plugin, extra, contexts, name) in [
        ("flutter", "", twins, "highContrast"),
        ("swift", "", twins, "highContrast"),
        ("kotlin", "", twins, "HighContrastKentoTheme"),
        ("stylex", "", twins, "highContrastTheme"),
        ("vanilla-extract", "", twins, "highContrastTheme"),
        ("scss", "mixins = true", twins, "high-contrast"),
        // Panda folds `hc` and `high-contrast` into one condition and loses an override.
        ("panda", "", &["hc", "high-contrast"][..], "_highContrast"),
    ] {
        let project = varying(contexts, &target(plugin, extra), "twins");
        let found = project.collisions();
        let hit = found
            .iter()
            .find(|c| c.kind == CollisionKind::Generated && c.name.contains(name))
            .unwrap_or_else(|| panic!("{plugin}: no generated-name collision: {found:#?}"));
        let text = hit.to_string();
        for context in contexts {
            assert!(
                text.contains(&format!("'{context}'")) || text.contains(&format!("={context}'")),
                "{plugin}: {text}"
            );
        }
        assert!(text.contains("Rename one of the contexts"), "{text}");
    }
}

#[test]
fn a4_legal_repeats_of_generated_names_still_build() {
    let plugins = [
        "flutter",
        "swift",
        "kotlin",
        "stylex",
        "vanilla-extract",
        "scss",
        "panda",
    ];
    // Distinct contexts, with every helper present (light + dark gives Swift `adaptive`).
    let targets: String = plugins
        .iter()
        .map(|p| target(p, if *p == "scss" { "mixins = true" } else { "" }))
        .collect();
    varying(&["dark", "high-contrast"], &targets, "distinct")
        .build()
        .expect("distinct contexts are legal");

    // The same context's name in every split file is one declaration per file.
    let split: String = plugins
        .iter()
        .map(|p| target(p, "split_by_group = true"))
        .collect();
    let project = Project::new(
        "split-repeat",
        &json!({ "a": { "x": number(1.0) }, "b": { "y": number(1.0) } }),
        &[
            ("light", json!({})),
            (
                "high-contrast",
                json!({ "a": { "x": number(2.0) }, "b": { "y": number(2.0) } }),
            ),
        ],
        &split,
    );
    project
        .build()
        .expect("one context across split files is legal");

    // `'high-contrast'` and `'high_contrast'` are different Sass map keys; only mixins fold.
    varying(
        &["high-contrast", "high_contrast"],
        &target("scss", ""),
        "sass-keys",
    )
    .build()
    .expect("distinct map keys are legal without mixins");

    // Panda: two contexts that share a condition, but only one of them overrides anything.
    Project::new(
        "panda-one-override",
        &json!({ "x": number(1.0) }),
        &[
            ("light", json!({})),
            ("hc", json!({})),
            ("high-contrast", json!({ "x": number(2.0) })),
        ],
        &target("panda", ""),
    )
    .build()
    .expect("an unused condition is not emitted");
}

// ---------------------------------------------------------------------------------------------
// A5: Panda `tokens` vs `semanticTokens`
// ---------------------------------------------------------------------------------------------

#[test]
fn a5_panda_token_and_semantic_token_behind_one_lookup_collide_without_roles() {
    // Varying `a` goes to `semanticTokens.colors.a`, invariant `color.a` to `tokens.colors.a`:
    // both are `token("colors.a")`.
    let project = Project::themed(
        "panda-shadow",
        &json!({ "a": color(0.0), "color": { "a": color(1.0) } }),
        &json!({ "a": color(0.5) }),
        &target("panda", ""),
    );
    let found = project.collisions();
    expect(
        &found,
        CollisionKind::Name,
        "token() lookups",
        &["'a'", "'color.a'", "colors.a", "exclude"],
    );
}

#[test]
fn a5_panda_distinct_lookups_and_promotion_still_build() {
    let project = Project::themed(
        "panda-ok",
        &json!({
            "color": { "a": { "$root": color(1.0), "b": color(0.9) }, "c": color(0.2) },
            "other": color(0.3)
        }),
        &json!({ "color": { "c": color(0.7) } }),
        &target("panda", ""),
    );
    let build = project.build().expect("distinct lookups are legal");
    let ts = file(&build, "tokens.txt");
    assert!(ts.contains("\"DEFAULT\"") && ts.contains("_dark"), "{ts}");
}

/// Review #2: one generated name from two (axis, context) pairs.
#[test]
fn a4_review_contexts_of_different_axes_behind_one_generated_name_collide() {
    let two_axes = |label: &str, first: (&str, &str), second: (&str, &str), plugin: &str| {
        Project::axes(
            label,
            &json!({ "x": number(1.0) }),
            &[
                (first.0, first.1, json!({ "x": number(2.0) })),
                (second.0, second.1, json!({ "x": number(4.0) })),
            ],
            &target(plugin, ""),
        )
    };

    // Panda: `dark` on two axes is one `_dark` condition; the later value replaced the other.
    let found = two_axes("axes-panda", ("one", "dark"), ("one_two", "dark"), "panda").collisions();
    assert_eq!(found.len(), 1, "{found:#?}");
    expect(
        &found,
        CollisionKind::Generated,
        "semanticTokens condition keys",
        &["'_dark'", "'one=dark'", "'one_two=dark'"],
    );

    // StyleX and vanilla-extract: `one` + `two_dark` and `one_two` + `dark` are one export.
    for plugin in ["stylex", "vanilla-extract"] {
        let project = two_axes(
            "axes-theme",
            ("one", "two_dark"),
            ("one_two", "dark"),
            plugin,
        );
        let found = project.collisions();
        assert_eq!(found.len(), 1, "{plugin}: {found:#?}");
        expect(
            &found,
            CollisionKind::Generated,
            "module exports",
            &["'oneTwoDarkTheme'", "'one=two_dark'", "'one_two=dark'"],
        );
    }

    // Distinct names on two axes build, and every context keeps its own value.
    for plugin in ["panda", "stylex", "vanilla-extract"] {
        let project = two_axes("axes-ok", ("one", "dark"), ("two", "dim"), plugin);
        let build = project.build().unwrap_or_else(|e| panic!("{plugin}: {e}"));
        let text = file(&build, "tokens.txt");
        assert!(
            text.contains("\"2\"") && text.contains("\"4\""),
            "{plugin}: {text}"
        );
    }
    // One owner repeating its name (each file of a split target) is one declaration.
    for plugin in ["panda", "stylex", "vanilla-extract"] {
        let project = Project::themed(
            "axes-repeat",
            &json!({ "a": { "x": number(1.0) }, "b": { "x": number(1.0) } }),
            &json!({ "a": { "x": number(2.0) }, "b": { "x": number(3.0) } }),
            &target(plugin, "split_by_group = true"),
        );
        project.build().unwrap_or_else(|e| panic!("{plugin}: {e}"));
    }
}

// ---------------------------------------------------------------------------------------------
// A6: split_by_group with contexts
// ---------------------------------------------------------------------------------------------

/// The text of `contents` after the base block, where the context output lives.
fn after<'a>(contents: &'a str, marker: &str) -> &'a str {
    &contents[contents
        .find(marker)
        .unwrap_or_else(|| panic!("no '{marker}' in {contents}"))..]
}

#[test]
fn a6_split_files_hold_only_their_own_group_in_every_context() {
    let split = "split_by_group = true";
    let targets =
        |plugins: &[&str]| -> String { plugins.iter().map(|p| target(p, split)).collect() };
    let base = json!({
        "alpha": { "one": color(0.1), "two": color(0.2) },
        "beta": { "one": color(0.3) }
    });
    let project = Project::themed(
        "split",
        &base,
        // `alpha.three` exists only in dark: it belongs to the alpha file.
        &json!({
            "alpha": { "one": color(0.6), "three": color(0.7) },
            "beta": { "one": color(0.8) }
        }),
        &targets(&["android-xml", "scss", "lit"]),
    );
    let build = project.build().expect("split build");
    // Formats that declare every token from the default context get no context-only token
    // here; `a6_review_context_only_tokens_are_rejected_where_nothing_declares_them` has it.
    let declared = Project::themed(
        "split-declared",
        &base,
        &json!({ "alpha": { "one": color(0.6) }, "beta": { "one": color(0.8) } }),
        &targets(&["stylex", "vanilla-extract", "panda"]),
    );
    let declared = declared.build().expect("split build");

    // Android: one qualifier file per group, each with its own group's overrides.
    let night_alpha = file(&build, "android-xml/values-night/alpha.xml");
    let night_beta = file(&build, "android-xml/values-night/beta.xml");
    assert!(night_alpha.contains("alpha_one") && night_alpha.contains("alpha_three"));
    assert!(!night_alpha.contains("beta_"), "{night_alpha}");
    assert!(
        night_beta.contains("beta_one") && !night_beta.contains("alpha_"),
        "{night_beta}"
    );

    // SCSS: every key of a theme map is a variable of the same file.
    for (name, own, other) in [
        ("alpha.txt", "alpha-", "beta-"),
        ("beta.txt", "beta-", "alpha-"),
    ] {
        let scss = file(&build, &format!("scss/{name}"));
        let themes = after(scss, "$kento-themes");
        assert!(themes.contains(&format!("'{own}one'")), "{scss}");
        assert!(!themes.contains(other), "{scss}");
    }
    assert!(after(file(&build, "scss/alpha.txt"), "$kento-themes").contains("'alpha-three'"));

    // Lit: the dark block overrides this sheet's own properties.
    let lit_alpha = file(&build, "lit/alpha.txt");
    let lit_beta = file(&build, "lit/beta.txt");
    assert!(after(lit_alpha, "dark").contains("--alpha-one") && !lit_alpha.contains("--beta"));
    assert!(after(lit_beta, "dark").contains("--beta-one") && !lit_beta.contains("--alpha"));

    // StyleX: `createTheme(tokens, {...})` may only override keys `tokens` defines.
    let stylex_beta = file(&declared, "stylex/beta.txt");
    assert!(
        after(stylex_beta, "createTheme").contains("betaOne"),
        "{stylex_beta}"
    );
    assert!(!stylex_beta.contains("alpha"), "{stylex_beta}");

    // vanilla-extract: each theme fulfils its own file's contract.
    let ve_beta = file(&declared, "vanilla-extract/beta.txt");
    assert!(
        after(ve_beta, "darkTheme").contains("\"beta\""),
        "{ve_beta}"
    );
    assert!(!ve_beta.contains("alpha"), "{ve_beta}");

    // Panda: conditions sit on this file's tokens.
    let panda_beta = file(&declared, "panda/beta.txt");
    assert!(
        panda_beta.contains("_dark") && !panda_beta.contains("alpha"),
        "{panda_beta}"
    );

    // Every record of a split file belongs to the file's group, and everything a file
    // refers to is declared in that same file.
    for build in [&build, &declared] {
        for record in build.ledger.records() {
            for path in build.ledger.files_of(record) {
                let group = path.file_stem().unwrap().to_string_lossy();
                assert!(
                    record.path.as_str().starts_with(&*group),
                    "{} ({}) recorded in {}",
                    record.name,
                    record.path,
                    path.display()
                );
            }
        }
        for generated in &build.files {
            assert_references_resolve(&generated.path, &generated.contents);
        }
    }
}

/// The body of `export const <name> = <call>({...});` as JSON.
fn exported_object(contents: &str, name: &str) -> Option<Value> {
    let start = contents.find(&format!("export const {name} = "))?;
    let body = &contents[start..];
    let open = body.find('{')?;
    let close = body.find("\n}")? + 1;
    Some(serde_json::from_str(&body[open..=close]).expect("object literal"))
}

/// Dotted paths of the leaves of a nested object.
fn leaves(value: &Value, prefix: &str, out: &mut Vec<String>) {
    match value.as_object() {
        Some(map) => {
            for (key, child) in map {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                leaves(child, &path, out);
            }
        }
        None => out.push(prefix.to_owned()),
    }
}

/// What a generated module refers to must be declared in that module: a Sass `$variable`
/// used in a map, a `createTheme` key of `defineVars`, a theme value of the contract.
fn assert_references_resolve(path: &Path, contents: &str) {
    let plugin = path
        .parent()
        .and_then(Path::file_name)
        .map_or_else(String::new, |dir| dir.to_string_lossy().into_owned());
    let theme_exports = || {
        contents
            .lines()
            .filter_map(|line| line.strip_prefix("export const "))
            .filter_map(|rest| rest.split(' ').next())
            .filter(|name| name.ends_with("Theme"))
    };
    match plugin.as_str() {
        "scss" => {
            let declared: Vec<&str> = contents
                .lines()
                .filter(|line| line.starts_with('$'))
                .filter_map(|line| line.split(':').next())
                .collect();
            for line in contents.lines().filter(|line| line.starts_with(' ')) {
                let Some((_, value)) = line.split_once(':') else {
                    continue;
                };
                for used in value.split(|c: char| !(c.is_alphanumeric() || "$-_".contains(c))) {
                    assert!(
                        !used.starts_with('$') || declared.contains(&used),
                        "{}: {used} is used but not declared",
                        path.display()
                    );
                }
            }
        }
        "stylex" => {
            let vars = exported_object(contents, "tokens").expect("defineVars");
            for theme in theme_exports() {
                let overrides = exported_object(contents, theme).expect("createTheme");
                for key in overrides.as_object().unwrap().keys() {
                    assert!(
                        vars.get(key).is_some(),
                        "{}: {theme} overrides '{key}', which `tokens` does not define",
                        path.display()
                    );
                }
            }
        }
        "vanilla-extract" => {
            let mut contract = Vec::new();
            leaves(
                &exported_object(contents, "vars").expect("contract"),
                "",
                &mut contract,
            );
            for theme in theme_exports() {
                let mut values = Vec::new();
                leaves(
                    &exported_object(contents, theme).expect("theme"),
                    "",
                    &mut values,
                );
                assert_eq!(
                    values,
                    contract,
                    "{}: {theme} does not match the contract",
                    path.display()
                );
            }
        }
        _ => {}
    }
}

/// Review #4: a context-only token in a format that declares tokens from the default context.
#[test]
fn a6_review_context_only_tokens_are_rejected_where_nothing_declares_them() {
    let base = json!({ "a": { "x": number(1.0) }, "b": number(1.0) });
    let dark = json!({ "a": { "y": number(2.0) } });
    for (plugin, needs) in [
        ("stylex", "`stylex.defineVars` entry"),
        ("vanilla-extract", "`createThemeContract` entry"),
        ("panda", "`base` value"),
    ] {
        // Split or not, `a.y` has a file but no declaration in it.
        for extra in ["", "split_by_group = true"] {
            let project = Project::themed("context-only", &base, &dark, &target(plugin, extra));
            let Err(CompileError::StrandedTokens(report)) = project.build() else {
                panic!("{plugin} ({extra}): a.y was dropped or left undeclared");
            };
            assert_eq!(report.0.len(), 1, "{report}");
            assert_eq!(
                report.0[0].reason,
                StrandedReason::NoDeclaration(report_needs(&report))
            );
            let text = report.to_string();
            for needle in [
                "'a.y'",
                "theme=dark",
                needs,
                "exclude",
                "no files were written",
            ] {
                assert!(text.contains(needle), "{plugin}: lacks '{needle}': {text}");
            }
            assert!(!project.dir.join("out").exists());
        }
        // Excluding it, as the message says, builds, and the output refers to nothing else.
        let excluded = Project::themed(
            "context-only-x",
            &base,
            &dark,
            &target(plugin, "exclude = [\"a.y\"]"),
        );
        let build = excluded.build().expect("excluded");
        for generated in &build.files {
            assert!(!generated.contents.contains("aY") && !generated.contents.contains("\"y\""));
            assert_references_resolve(&generated.path, &generated.contents);
        }
    }

    // Formats with a place for it keep building: a dark block, a theme map, a qualifier file.
    let holders: String = ["css", "scss", "lit", "android-xml", "typescript"]
        .iter()
        .map(|p| target(p, ""))
        .collect();
    let build = Project::themed("context-only-ok", &base, &dark, &holders)
        .build()
        .expect("formats that can hold a context-only token");
    assert!(file(&build, "css/tokens.txt").contains("--a-y: 2;"));
}

fn report_needs(report: &StrandedTokenReport) -> &'static str {
    match report.0[0].reason {
        StrandedReason::NoDeclaration(needs) => needs,
        _ => panic!("expected a missing declaration: {report}"),
    }
}

/// Review #4: a preserved Sass reference to a variable the module does not declare.
#[test]
fn a6_review_sass_inlines_an_alias_whose_variable_the_module_lacks() {
    let base = json!({
        "a": {
            "x": number(1.0),
            "z": number(5.0),
            "k": number(7.0),
            "r": { "$type": "number", "$value": "{a.k}" }
        },
        "b": number(2.0)
    });
    // In dark, `a.x` aliases the dark-only `a.y`, and `a.z` aliases `a.x`, whose variable is
    // declared but holds the default context's value, not dark's. `a.r` aliases `a.k`, which
    // dark leaves alone.
    let dark = json!({
        "a": {
            "x": { "$type": "number", "$value": "{a.y}" },
            "y": number(3.0),
            "z": { "$type": "number", "$value": "{a.x}" }
        },
        "b": { "$type": "number", "$value": "{a.y}" }
    });
    for extra in [
        "preserve_references = true",
        "preserve_references = true\nsplit_by_group = true",
    ] {
        let project = Project::themed("sass-alias", &base, &dark, &target("scss", extra));
        let build = project.build().expect("builds");
        for generated in &build.files {
            assert_references_resolve(&generated.path, &generated.contents);
        }
        let all: String = build.files.iter().map(|f| f.contents.as_str()).collect();
        let themes = after(&all, "'dark': (");
        assert!(themes.contains("'a-x': 3,"), "inlined: {all}");
        assert!(themes.contains("'a-z': 3,"), "inlined, `$a-x` is 1: {all}");
        assert!(themes.contains("'a-r': $a-k,"), "kept: {all}");
        assert!(!all.contains("$a-y"), "{all}");
    }
}

/// Review #3: the check runs once per split target, also when no group has a file.
#[test]
fn a6_review_a_stranded_token_is_found_when_the_filtered_base_is_empty() {
    let base = json!({ "b": number(1.0) });
    let dark = json!({ "a": { "y": number(2.0) } });
    for plugin in [
        "scss",
        "lit",
        "android-xml",
        "stylex",
        "vanilla-extract",
        "css",
        "typescript",
    ] {
        // Only `a.*` is the target's, and the default context has none of it.
        let extra = "split_by_group = true\ninclude = [\"a.*\"]";
        let project = Project::themed("zero", &base, &dark, &target(plugin, extra));
        let Err(CompileError::StrandedTokens(report)) = project.build() else {
            panic!("{plugin}: a.y was dropped without a word");
        };
        assert_eq!(report.0.len(), 1, "{plugin}: {report}");
        let token = &report.0[0];
        // Where the format declares tokens from the default context, a file for the group
        // would not be enough: the token itself needs a default value.
        let reason = match plugin {
            "stylex" => StrandedReason::NoDeclaration("`stylex.defineVars` entry"),
            "vanilla-extract" => StrandedReason::NoDeclaration("`createThemeContract` entry"),
            _ => StrandedReason::NoGroupFile,
        };
        assert_eq!(
            (token.path.as_str(), token.group.as_str(), token.reason),
            ("a.y", "a", reason),
            "{plugin}"
        );
        assert!(report.to_string().contains("theme=dark"), "{report}");
        assert!(!project.dir.join("out").exists());

        // The filter that leaves the token out leaves nothing to report.
        let extra = "split_by_group = true\ninclude = [\"b\"]";
        let project = Project::themed("zero-ok", &base, &dark, &target(plugin, extra));
        project.build().unwrap_or_else(|e| panic!("{plugin}: {e}"));
    }
}

/// Review #5: only a token the generator would emit can be stranded.
#[test]
fn a6_review_a_token_the_generator_never_emits_is_not_stranded() {
    // An asset catalog holds colors. A dark-only number is none of its business.
    let project = Project::themed(
        "xcassets-number",
        &json!({ "b": color(0.0) }),
        &json!({ "a": number(2.0) }),
        &target("xcassets", "split_by_group = true"),
    );
    let build = project.build().expect("the catalog builds as before");
    assert!(
        build
            .files
            .iter()
            .any(|f| f.path.to_string_lossy().contains("B.colorset")),
        "no B.colorset"
    );
    // Tailwind v3 and UnoCSS place colors and dimensions; a number is not theirs either.
    for plugin in ["tailwind-v3", "unocss"] {
        let project = Project::themed(
            "uneligible",
            &json!({ "b": color(0.0) }),
            &json!({ "a": number(2.0) }),
            &target(plugin, "split_by_group = true"),
        );
        project.build().unwrap_or_else(|e| panic!("{plugin}: {e}"));
    }
    // The same number is a custom property for CSS, which has no `a` file to put it in.
    let project = Project::themed(
        "css-number",
        &json!({ "b": color(0.0) }),
        &json!({ "a": number(2.0) }),
        &target("css", "split_by_group = true"),
    );
    assert!(matches!(
        project.build(),
        Err(CompileError::StrandedTokens(_))
    ));
}

#[test]
fn a6_a_context_only_group_is_an_error_instead_of_a_dropped_token() {
    let project = Project::themed(
        "stranded",
        &json!({ "alpha": { "one": color(0.1) } }),
        &json!({ "gamma": { "one": color(0.9) } }),
        &target("scss", "split_by_group = true"),
    );
    match project.build() {
        Err(CompileError::StrandedTokens(report)) => {
            let text = report.to_string();
            for needle in [
                "gamma.one",
                "theme=dark",
                "'gamma'",
                "scss",
                "exclude",
                "no files were written",
            ] {
                assert!(text.contains(needle), "lacks '{needle}': {text}");
            }
        }
        Err(other) => panic!("expected stranded tokens, got: {other}"),
        Ok(_) => panic!("expected stranded tokens, build succeeded"),
    }
    assert!(!project.dir.join("out").exists());

    // Excluding the token, as the message says, builds.
    let excluded = Project::themed(
        "stranded-excluded",
        &json!({ "alpha": { "one": color(0.1) } }),
        &json!({ "gamma": { "one": color(0.9) } }),
        &target("scss", "split_by_group = true\nexclude = [\"gamma.*\"]"),
    );
    excluded.build().expect("excluded token is not stranded");
}

// ---------------------------------------------------------------------------------------------
// A8: split targets that read the shared multi-axis IR
// ---------------------------------------------------------------------------------------------

#[test]
fn a8_split_shared_ir_targets_keep_context_only_tokens_in_their_group() {
    let plugins = ["css", "tailwind", "typescript", "react-native"];
    let targets: String = plugins
        .iter()
        .map(|p| target(p, "split_by_group = true"))
        .collect();
    let project = Project::themed(
        "split-ir",
        &json!({ "alpha": { "one": number(1.0) }, "beta": { "one": number(2.0) } }),
        // `alpha.three` exists only in dark.
        &json!({ "alpha": { "one": number(5.0), "three": number(7.0) } }),
        &targets,
    );
    let build = project.build().expect("split build");
    for plugin in plugins {
        let alpha = file(&build, &format!("{plugin}/alpha.txt"));
        let beta = file(&build, &format!("{plugin}/beta.txt"));
        assert!(
            alpha.contains("three") && alpha.contains('7'),
            "{plugin}: {alpha}"
        );
        assert!(
            !beta.contains("three") && !beta.contains("alpha"),
            "{plugin}: {beta}"
        );
    }
}

#[test]
fn a8_a_context_only_group_is_an_error_for_shared_ir_targets() {
    for plugin in ["css", "tailwind", "typescript", "react-native", "flutter"] {
        let project = Project::themed(
            "stranded-ir",
            &json!({ "alpha": { "one": number(1.0) } }),
            &json!({ "gamma": { "one": number(9.0) } }),
            &target(plugin, "split_by_group = true"),
        );
        match project.build() {
            Err(CompileError::StrandedTokens(report)) => {
                let text = report.to_string();
                for needle in ["gamma.one", "theme=dark", plugin, "exclude"] {
                    assert!(text.contains(needle), "{plugin} lacks '{needle}': {text}");
                }
            }
            Err(other) => panic!("{plugin}: expected stranded tokens, got: {other}"),
            Ok(_) => panic!("{plugin}: expected stranded tokens, build succeeded"),
        }
        assert!(!project.dir.join("out").exists());

        // Without splitting, or with the token excluded, the same project builds. (Flutter
        // needs a default value for every theme field, split or not.)
        for extra in ["", "split_by_group = true\nexclude = [\"gamma.*\"]"] {
            if plugin == "flutter" && extra.is_empty() {
                continue;
            }
            Project::themed(
                "stranded-ir-ok",
                &json!({ "alpha": { "one": number(1.0) } }),
                &json!({ "gamma": { "one": number(9.0) } }),
                &target(plugin, extra),
            )
            .build()
            .unwrap_or_else(|err| panic!("{plugin} ({extra}): {err}"));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// A7: public render helpers called directly
// ---------------------------------------------------------------------------------------------

#[test]
fn a7_public_render_helpers_fail_on_a_failed_context_run() {
    for broken in [true, false] {
        let dark = if broken {
            json!({ "a": alias("missing") })
        } else {
            json!({ "a": color(0.5) })
        };
        let project = Project::themed("direct", &json!({ "a": color(1.0) }), &dark, "");
        let (config, base_dir) = Config::load_or_discover(Some(&project.dir)).unwrap();
        let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
        assert_eq!(check.error_count(), 0);
        let resolver = base_dir.join("system.resolver.json");
        let doc = ResolverDocument::load(&resolver).unwrap();
        let resolve =
            |inputs: &BTreeMap<String, String>| resolve_document_file(&resolver, inputs, false);
        let base = &check.active_contexts;

        let mut results: Vec<(&str, Result<(), CompileError>)> = Vec::new();
        let mut run =
            |plugin: &'static str,
             call: &dyn Fn(&GenerateContext<'_>) -> Result<(), CompileError>| {
                let target = kento_core::TargetConfig {
                    plugin: plugin.to_owned(),
                    output: PathBuf::from("out/tokens.txt"),
                    contexts: true,
                    ..kento_core::TargetConfig::default()
                };
                let ctx = GenerateContext {
                    graph: &check.graph,
                    resolved: &check.resolved,
                    target: &target,
                };
                results.push((plugin, call(&ctx)));
            };
        run("scss", &|ctx| {
            generate_multi_context_scss(ctx, &doc, base, resolve).map(drop)
        });
        run("stylex", &|ctx| {
            generate_multi_context_stylex(ctx, &doc, base, resolve).map(drop)
        });
        run("vanilla-extract", &|ctx| {
            generate_multi_context_vanilla_extract(ctx, &doc, base, resolve).map(drop)
        });
        run("android-xml", &|ctx| {
            generate_multi_context_android_xml(ctx, &doc, base, resolve).map(drop)
        });
        run("xcassets", &|ctx| {
            generate_multi_context_xcassets(ctx, &doc, base, resolve).map(drop)
        });
        run("lit", &|ctx| {
            generate_multi_context_lit(ctx, &doc, base, resolve).map(drop)
        });
        run("panda", &|ctx| {
            generate_multi_context_panda(ctx, &doc, base, resolve).map(drop)
        });
        run("css", &|ctx| {
            generate_context_stylesheet(ctx, &doc, base, resolve).map(drop)
        });
        let ir = |ctx: &GenerateContext<'_>| {
            let baseline = ContextSnapshot {
                inputs: base.clone(),
                graph: check.graph.clone(),
                resolved: ctx.resolved.clone(),
                context_origins: check.context_origins.clone(),
            };
            MultiAxisIR::build(&doc, base, baseline, &resolve)
        };
        run("tailwind", &|ctx| {
            generate_context_stylesheet_from_ir(ctx, &ir(ctx)).map(drop)
        });
        run("typescript", &|ctx| {
            render_multi_axis_typescript(&ir(ctx), ctx.target).map(drop)
        });
        run("react-native", &|ctx| {
            render_multi_axis_rn(&ir(ctx), 16.0).map(drop)
        });

        assert_eq!(results.len(), 11);
        for (plugin, result) in results {
            match (broken, result) {
                (false, Ok(())) => {}
                (true, Err(CompileError::ContextResolution(report))) => {
                    let text = report.to_string();
                    assert!(
                        text.contains("axis 'theme', context 'dark'") && text.contains("missing"),
                        "{plugin}: {text}"
                    );
                }
                (_, other) => panic!("{plugin} (broken = {broken}): {other:?}"),
            }
        }
    }
}
