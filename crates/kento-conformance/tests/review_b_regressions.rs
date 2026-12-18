//! Regressions for the review of Batch B and the Batch A follow-up: one test per reproduction.
//!
//! Every fixture is a resolver project built through the real pipeline, or handed to the
//! public function the reproduction called.

use kento_compiler::{
    BuildOutput, CollisionKind, CompileError, StrandedReason, StrandedTokenReport, build_targets,
    check_project, docs_rem_base, export_tokens_studio_checked, generate_multi_context_panda,
    generate_multi_context_stylex, generate_multi_context_vanilla_extract,
    generate_multi_context_xcassets, generate_targets_with_resolver, import_tokens_studio,
    render_multi_context_flutter, render_multi_context_flutter_checked,
    render_multi_context_kotlin, render_multi_context_kotlin_checked, render_multi_context_swift,
    render_multi_context_swift_checked,
};
use kento_core::Config;
use kento_plugin::GenerateContext;
use kento_resolver::{ResolverDocument, resolve_document_file};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

fn number(value: f64) -> Value {
    json!({ "$type": "number", "$value": value })
}

fn number_alias(to: &str) -> Value {
    json!({ "$type": "number", "$value": format!("{{{to}}}") })
}

fn color(l: f64) -> Value {
    json!({ "$type": "color", "$value": { "colorSpace": "srgb", "components": [l, l, l] } })
}

static PROJECT_ID: AtomicUsize = AtomicUsize::new(0);

struct Project {
    dir: PathBuf,
}

impl Project {
    /// One `theme` axis; the first context is its default.
    fn new(label: &str, base: &Value, contexts: &[(&str, Value)], targets: &str) -> Self {
        let id = PROJECT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kento-review-b-{label}-{}-{id}",
            std::process::id()
        ));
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
            "name": "review-b",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": { "theme": { "default": contexts[0].0, "contexts": map } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
        });
        std::fs::write(dir.join("system.resolver.json"), resolver.to_string()).unwrap();
        std::fs::write(dir.join("base.tokens.json"), base.to_string()).unwrap();
        std::fs::write(
            dir.join("kento.toml"),
            format!(
                "[project]\nname = \"review-b\"\nresolver = \"system.resolver.json\"\n\n[validation]\nstrict = false\n{targets}"
            ),
        )
        .unwrap();
        Self { dir }
    }

    /// Axes `theme` and `other`, each `light` (default, empty) and `dark`, in the order
    /// given; `axes` holds the tokens of each axis's `dark`.
    fn two_axes(label: &str, base: &Value, axes: &[(&str, Value)], targets: &str) -> Self {
        let project = Self::new(label, base, &[("light", json!({}))], targets);
        let mut modifiers = serde_json::Map::new();
        let mut order = vec![json!({ "$ref": "#/sets/base" })];
        for (axis, tokens) in axes {
            let file = format!("{axis}-dark.tokens.json");
            std::fs::write(project.dir.join(&file), tokens.to_string()).unwrap();
            modifiers.insert(
                (*axis).to_owned(),
                json!({ "default": "light", "contexts": {
                    "light": [], "dark": [{ "$ref": file }]
                } }),
            );
            order.push(json!({ "$ref": format!("#/modifiers/{axis}") }));
        }
        let resolver = json!({
            "version": "2025.10",
            "name": "review-b",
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

    fn loaded(&self) -> (Config, PathBuf, kento_compiler::CheckOutput) {
        let (config, base_dir) = Config::load_or_discover(Some(&self.dir)).expect("load config");
        let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
        assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
        (config, base_dir, check)
    }

    fn build(&self) -> Result<BuildOutput, CompileError> {
        let (config, base_dir, check) = self.loaded();
        let built = build_targets(&config, &check, &base_dir);
        if built.is_err() {
            assert!(!self.dir.join("out").exists(), "failed build wrote output");
        }
        built
    }

    fn stranded(&self) -> StrandedTokenReport {
        match self.build() {
            Err(CompileError::StrandedTokens(report)) => report,
            Err(other) => panic!("expected stranded tokens, got error: {other}"),
            Ok(_) => panic!("expected stranded tokens, build succeeded"),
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

/// Every plugin that writes a context besides the default one.
const CONTEXT_PLUGINS: [&str; 17] = [
    "css",
    "tailwind",
    "typescript",
    "react-native",
    "flutter",
    "swift",
    "kotlin",
    "figma",
    "tokens-studio",
    "docs",
    "scss",
    "lit",
    "android-xml",
    "xcassets",
    "stylex",
    "vanilla-extract",
    "panda",
];

// ---------------------------------------------------------------------------------------------
// #2: a context that does not resolve fails the build even when a target has no run
// ---------------------------------------------------------------------------------------------

/// The default context has nothing the target includes, so a split target has no group and
/// no run. A dark-only `a.y` is a stranded token; the same token with a broken value used to
/// make the build succeed with no files.
#[test]
fn r2_a_broken_context_fails_a_split_target_that_has_no_group_to_write() {
    let split = "split_by_group = true\ninclude = [\"a.*\"]";
    for plugin in CONTEXT_PLUGINS {
        let broken = Project::themed(
            "broken-zero",
            &json!({ "b": number(1.0) }),
            &json!({ "a": { "y": number_alias("missing") } }),
            &target(plugin, split),
        );
        match broken.build() {
            Err(CompileError::ContextResolution(report)) => {
                let text = report.to_string();
                assert!(
                    text.contains("axis 'theme', context 'dark'") && text.contains(plugin),
                    "{plugin}: {text}"
                );
            }
            Err(other) => panic!("{plugin}: expected a failed context, got error: {other}"),
            Ok(build) => panic!(
                "{plugin}: a broken context built {} file(s)",
                build.files.len()
            ),
        }

        // The same layout with a value that resolves: the token is reported, except where
        // the format never writes it (a number in an asset catalog) and for docs, which
        // show a context-only token on the page they already write.
        let valid = Project::themed(
            "valid-zero",
            &json!({ "b": number(1.0) }),
            &json!({ "a": { "y": number(2.0) } }),
            &target(plugin, split),
        );
        match (plugin, valid.build()) {
            ("xcassets" | "docs", Ok(build)) => assert!(build.files.is_empty(), "{plugin}"),
            (_, Err(CompileError::StrandedTokens(report))) => {
                assert_eq!(report.0.len(), 1, "{plugin}: {report}");
                assert_eq!(report.0[0].path, "a.y", "{plugin}");
                assert_eq!(report.0[0].context, "theme=dark", "{plugin}");
            }
            (_, other) => panic!("{plugin}: {:?}", other.map(|b| b.files.len())),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// #3: the public multi-context helpers do not return Ok without a context-only token
// ---------------------------------------------------------------------------------------------

#[test]
fn r3_public_helpers_reject_a_token_their_format_cannot_declare() {
    for context_only in [true, false] {
        let dark = if context_only {
            json!({ "a": { "y": number(2.0) }, "c": color(0.1) })
        } else {
            json!({ "a": { "x": number(2.0) } })
        };
        let project = Project::themed("direct", &json!({ "a": { "x": number(1.0) } }), &dark, "");
        let (_, base_dir, check) = project.loaded();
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
        run("stylex", &|ctx| {
            generate_multi_context_stylex(ctx, &doc, base, resolve).map(drop)
        });
        run("vanilla-extract", &|ctx| {
            generate_multi_context_vanilla_extract(ctx, &doc, base, resolve).map(drop)
        });
        run("panda", &|ctx| {
            generate_multi_context_panda(ctx, &doc, base, resolve).map(drop)
        });
        run("xcassets", &|ctx| {
            generate_multi_context_xcassets(ctx, &doc, base, resolve).map(drop)
        });

        assert_eq!(results.len(), 4);
        for (plugin, result) in results {
            match (context_only, result) {
                (false, Ok(())) => {}
                (true, Err(CompileError::StrandedTokens(report))) => {
                    let paths: Vec<&str> = report.0.iter().map(|t| t.path.as_str()).collect();
                    // An asset catalog holds colors only: the number is not its to write.
                    let expected: &[&str] = if plugin == "xcassets" {
                        &["c"]
                    } else {
                        &["a.y", "c"]
                    };
                    assert_eq!(paths, expected, "{plugin}");
                    assert!(
                        report
                            .0
                            .iter()
                            .all(|t| matches!(t.reason, StrandedReason::NoDeclaration(_))),
                        "{plugin}: {report}"
                    );
                    // There is no target table to point a direct caller at.
                    let text = report.to_string();
                    assert!(
                        text.contains("theme=dark")
                            && text.contains("Give the token a value in the default context")
                            && !text.contains("[targets."),
                        "{plugin}: {text}"
                    );
                }
                (_, other) => panic!("{plugin} (context_only = {context_only}): {other:?}"),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// #4 and #11: formats that declare tokens from the default context say so
// ---------------------------------------------------------------------------------------------

/// Every `required this.<field>` of `KentoTheme` is passed to every `static const` instance.
fn assert_dart_instances_are_complete(contents: &str) -> usize {
    let required: Vec<&str> = contents
        .lines()
        .filter_map(|line| line.trim().strip_prefix("required this."))
        .map(|field| field.trim_end_matches(','))
        .collect();
    let mut instances = 0;
    for chunk in contents.split("static const KentoTheme ").skip(1) {
        let (name, rest) = chunk.split_once(" = KentoTheme(").expect("an instance");
        let body = rest.split_once("\n  );").expect("instance end").0;
        let passed: Vec<&str> = body
            .lines()
            .filter_map(|line| line.trim().split_once(':'))
            .map(|(field, _)| field)
            .collect();
        assert_eq!(passed, required, "arguments of KentoTheme.{name}");
        instances += 1;
    }
    assert!(instances == 0 || !required.is_empty());
    instances
}

#[test]
fn r4_flutter_rejects_a_field_some_theme_has_no_value_for() {
    let base = json!({ "a": { "x": number(1.0) }, "b": number(1.0) });
    for extra in ["", "split_by_group = true"] {
        // `a.y` exists only in dark: `KentoTheme.light` would lack a required argument.
        let project = Project::themed(
            "flutter",
            &base,
            &json!({ "a": { "y": number(2.0) } }),
            &target("flutter", extra),
        );
        let report = project.stranded();
        assert_eq!(report.0.len(), 1, "{report}");
        assert_eq!(
            (report.0[0].path.as_str(), report.0[0].context.as_str()),
            ("a.y", "theme=dark")
        );
        assert_eq!(
            report.0[0].reason,
            StrandedReason::NoDeclaration("default `KentoTheme` value")
        );

        // A token both contexts define is a field every instance passes.
        let project = Project::themed(
            "flutter-ok",
            &base,
            &json!({ "a": { "x": number(2.0) }, "b": number(3.0) }),
            &target("flutter", extra),
        );
        let build = project.build().expect("varying tokens build");
        let instances: usize = build
            .files
            .iter()
            .map(|f| assert_dart_instances_are_complete(&f.contents))
            .sum();
        assert_eq!(instances, if extra.is_empty() { 2 } else { 4 }, "{extra:?}");
    }
}

#[test]
fn r11_swift_kotlin_and_asset_catalogs_reject_what_they_have_no_declaration_for() {
    let needs = |plugin: &str| match plugin {
        "xcassets" => "default color for its color set",
        _ => "`KentoTokens` member",
    };
    for plugin in ["swift", "kotlin", "xcassets"] {
        // In a group that has a file, in a group that has none, and unsplit.
        for (extra, base) in [
            ("", json!({ "a": { "x": color(1.0) } })),
            ("split_by_group = true", json!({ "a": { "x": color(1.0) } })),
            (
                "split_by_group = true\ninclude = [\"a.*\"]",
                json!({ "b": color(1.0) }),
            ),
        ] {
            let project = Project::themed(
                "native",
                &base,
                &json!({ "a": { "y": color(0.2) } }),
                &target(plugin, extra),
            );
            let report = project.stranded();
            assert_eq!(report.0.len(), 1, "{plugin} {extra:?}: {report}");
            assert_eq!(report.0[0].path, "a.y", "{plugin} {extra:?}");
            assert_eq!(report.0[0].context, "theme=dark", "{plugin} {extra:?}");
            assert_eq!(
                report.0[0].reason,
                StrandedReason::NoDeclaration(needs(plugin)),
                "{plugin} {extra:?}"
            );
        }
    }

    // A number is nothing an asset catalog writes, with or without a default value.
    let project = Project::themed(
        "catalog-number",
        &json!({ "b": color(1.0) }),
        &json!({ "a": number(2.0) }),
        &target("xcassets", "split_by_group = true"),
    );
    let build = project.build().expect("an unrelated number builds");
    assert!(
        build
            .files
            .iter()
            .any(|f| f.path.to_string_lossy().contains("B.colorset"))
    );
}

/// A group file from some other token would still leave these formats without a declaration
/// for the token, so the advice is to give the token itself a default value.
#[test]
fn r11_the_hint_for_a_fileless_group_asks_for_the_token_where_the_format_needs_it() {
    let split = "split_by_group = true\ninclude = [\"a.*\"]";
    for plugin in ["stylex", "vanilla-extract", "panda"] {
        let project = Project::themed(
            "hint",
            &json!({ "b": number(1.0) }),
            &json!({ "a": { "y": number(2.0) } }),
            &target(plugin, split),
        );
        let report = project.stranded();
        let text = report.to_string();
        assert!(
            matches!(report.0[0].reason, StrandedReason::NoDeclaration(_)),
            "{plugin}: {text}"
        );
        assert!(
            text.contains("Give the token a value in the default context")
                && !text.contains("Give the group a token"),
            "{plugin}: {text}"
        );

        // Following the advice builds.
        let project = Project::themed(
            "hint-followed",
            &json!({ "b": number(1.0), "a": { "y": number(1.0) } }),
            &json!({ "a": { "y": number(2.0) } }),
            &target(plugin, split),
        );
        project.build().expect("a default value is enough");
    }

    // A stylesheet writes the token in a context block: a file for its group is all it needs.
    let project = Project::themed(
        "hint-css",
        &json!({ "b": number(1.0) }),
        &json!({ "a": { "y": number(2.0) } }),
        &target("css", split),
    );
    let report = project.stranded();
    assert_eq!(report.0[0].reason, StrandedReason::NoGroupFile);
    assert!(report.to_string().contains("Give the group a token"));
}

// ---------------------------------------------------------------------------------------------
// #5: Tokens Studio's own document keys are never a set
// ---------------------------------------------------------------------------------------------

#[test]
fn r5_a_set_named_like_a_tokens_studio_key_is_rejected_even_alone() {
    let project = Project::themed("sets", &json!({ "a": number(1.0) }), &json!({}), "");
    let (_, _, check) = project.loaded();
    let out = Path::new("out/tokens.json");
    let export = |sets: &[&str]| {
        let sets: BTreeMap<String, _> = sets
            .iter()
            .enumerate()
            .map(|(n, name)| {
                let mut tokens = check.resolved.clone();
                #[allow(clippy::cast_precision_loss)]
                for token in tokens.values_mut() {
                    token.value = json!(n as f64);
                    token.typed = Some(kento_core::TypedValue::Number(n as f64));
                }
                ((*name).to_owned(), tokens)
            })
            .collect();
        export_tokens_studio_checked(&check.graph, sets.keys().next().unwrap(), &sets, false, out)
    };

    // The only set, so no `$themes` list is written; the name is still not a set's to take.
    for name in ["$themes", "$metadata"] {
        let report = export(&[name]).expect_err("a reserved set name");
        assert!(
            report
                .0
                .iter()
                .any(|c| c.kind == CollisionKind::Generated && c.name == name),
            "{report}"
        );
    }
    // Any other `$` key is Tokens Studio's as well: the importer skips it.
    let report = export(&["light", "$night"]).expect_err("a `$`-prefixed set name");
    let text = report.to_string();
    assert!(
        text.contains("'$night'") && text.contains("not as a token set"),
        "{text}"
    );

    // An ordinary pair exports and comes back as two sets.
    let doc = export(&["light", "night"]).expect("ordinary names");
    let imported = import_tokens_studio(&doc.to_string()).expect("import");
    assert_eq!(imported.sets_imported, 2);

    // The same through a build, where the names are context names.
    let project = Project::new(
        "sets-build",
        &json!({ "a": number(1.0) }),
        &[
            ("light", json!({})),
            ("$night", json!({ "a": number(2.0) })),
        ],
        &target("tokens-studio", ""),
    );
    match project.build() {
        Err(CompileError::Collisions(report)) => {
            assert!(report.to_string().contains("'$night'"), "{report}");
        }
        other => panic!("{:?}", other.map(|b| b.files.len())),
    }
}

// ---------------------------------------------------------------------------------------------
// #6: a reference names the key its target is written at
// ---------------------------------------------------------------------------------------------

#[test]
fn r6_a_reference_to_a_lone_root_token_resolves_after_import() {
    let project = Project::themed(
        "root-alias",
        &json!({
            "a": { "$root": number(1.0) },
            "x": number_alias("a.$root"),
            "y": number_alias("x")
        }),
        &json!({}),
        &target("tokens-studio", "preserve_references = true"),
    );
    let build = project.build().expect("a lone root is representable");
    let exported = file(&build, "tokens.txt");
    let doc: Value = serde_json::from_str(exported).unwrap();
    assert_eq!(doc["light"]["a"]["value"], json!(1.0));
    assert_eq!(doc["light"]["x"]["value"], json!("{a}"));
    assert_eq!(doc["light"]["y"]["value"], json!("{x}"));

    // What was exported is a project whose references resolve.
    let imported = import_tokens_studio(exported).expect("import");
    let back = std::env::temp_dir().join(format!("kento-review-b-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&back);
    for (path, contents) in &imported.files {
        let dest = back.join(path);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(dest, contents).unwrap();
    }
    let (config, base_dir) = Config::load_or_discover(Some(&back)).expect("imported config");
    let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check imported");
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
    let value = |path: &str| {
        let token = check.resolved.iter().find(|(p, _)| p.as_str() == path);
        token
            .unwrap_or_else(|| panic!("{path} missing"))
            .1
            .value
            .clone()
    };
    assert_eq!(value("x"), json!(1.0));
    assert_eq!(value("y"), json!(1.0));
    let _ = std::fs::remove_dir_all(&back);

    // A target the exported set does not hold is written as its value, not as a reference
    // to nothing.
    let project = Project::themed(
        "root-alias-filtered",
        &json!({ "a": { "$root": number(1.0) }, "x": number_alias("a.$root") }),
        &json!({}),
        &target(
            "tokens-studio",
            "preserve_references = true\ninclude = [\"x\"]",
        ),
    );
    let build = project.build().expect("filtered export");
    let doc: Value = serde_json::from_str(file(&build, "tokens.txt")).unwrap();
    assert_eq!(doc["light"]["x"]["value"], json!(1.0));
    assert!(doc["light"].get("a").is_none());
}

// ---------------------------------------------------------------------------------------------
// #8: every spelling of the docs plugin sets the catalog's root font size
// ---------------------------------------------------------------------------------------------

#[test]
fn r8_docs_rem_base_reads_every_spelling_of_the_docs_plugin() {
    for plugin in ["docs", "documentation", "html"] {
        let project = Project::themed(
            "docs-alias",
            &json!({ "a": number(1.0) }),
            &json!({}),
            &format!(
                "\n[targets.css]\nplugin = \"css\"\noutput = \"out/t.css\"\nrem_base = 8\n\
                 \n[targets.site]\nplugin = \"{plugin}\"\noutput = \"out/site\"\nrem_base = 10\n"
            ),
        );
        let (config, _, _) = project.loaded();
        assert!(
            (docs_rem_base(&config) - 10.0).abs() < f64::EPSILON,
            "{plugin}"
        );
    }
    let project = Project::themed("docs-none", &json!({ "a": number(1.0) }), &json!({}), "");
    let (config, _, _) = project.loaded();
    assert!((docs_rem_base(&config) - 16.0).abs() < f64::EPSILON);
}

// ---------------------------------------------------------------------------------------------
// #10: a preserved Sass reference reads the value the theme means
// ---------------------------------------------------------------------------------------------

#[test]
fn r10_a_sass_theme_inlines_an_alias_whose_target_the_theme_changes() {
    let project = Project::themed(
        "sass-alias",
        &json!({ "a": {
            "x": number(1.0), "y": number(2.0), "w": number(5.0), "z": number_alias("a.w")
        } }),
        &json!({ "a": { "x": number_alias("a.y"), "y": number(3.0) } }),
        &target("scss", "preserve_references = true"),
    );
    let build = project.build().expect("sass builds");
    let scss = file(&build, "tokens.txt");
    let dark = scss
        .split_once("'dark': (")
        .expect("dark map")
        .1
        .split_once("),")
        .expect("dark map end")
        .0;
    // `$a-y` is the module variable, 2; dark's `a.y` is 3, and that is what `a.x` aliases.
    assert!(dark.contains("'a-x': 3,"), "{dark}");
    assert!(dark.contains("'a-y': 3,"), "{dark}");
    assert!(!dark.contains("$a-y"), "{dark}");
    // A target the theme leaves alone is still a reference to the module variable.
    assert!(dark.contains("'a-z': $a-w,"), "{dark}");
    assert!(scss.contains("$a-z: $a-w !default;"), "{scss}");
}

// ---------------------------------------------------------------------------------------------
// #12: targets that read no context are not generated a second time
// ---------------------------------------------------------------------------------------------

#[test]
fn r12_a_target_that_reads_no_context_costs_no_extra_resolver_runs() {
    let runs_for = |extra: &str| {
        let project = Project::themed(
            "probe-cost",
            &json!({ "b": number(1.0) }),
            &json!({ "a": { "y": number(2.0) } }),
            &["json", "tailwind-v3", "unocss", "dtcg-bundle"]
                .iter()
                .map(|plugin| target(plugin, extra))
                .collect::<String>(),
        );
        let (config, base_dir, check) = project.loaded();
        let resolver = base_dir.join("system.resolver.json");
        let doc = ResolverDocument::load(&resolver).unwrap();
        let runs = Cell::new(0usize);
        let files = generate_targets_with_resolver(
            &config,
            &check,
            Some(&base_dir),
            Some(&doc),
            |inputs| {
                runs.set(runs.get() + 1);
                resolve_document_file(&resolver, inputs, false)
            },
        )
        .expect("default-context targets build with a dark-only group");
        (runs.get(), files.len())
    };
    let (whole_runs, whole_files) = runs_for("");
    let (split_runs, split_files) = runs_for("split_by_group = true");
    assert_eq!(whole_files, 4);
    assert_eq!(split_files, 4, "one group, `b`, per target");
    assert_eq!(
        split_runs, whole_runs,
        "splitting adds no resolver runs for targets that write the default context only"
    );
}

// ---------------------------------------------------------------------------------------------
// Second review. #1: a mode keeps its own value for a token the base set writes as a reference
// ---------------------------------------------------------------------------------------------

/// Light has `x = {a.$root}` with `a` 1. Dark changes `a` to 2 and pins `x` to 1: the same
/// value `x` has in light, so the export used to leave it out of dark, where the inherited
/// `{a}` then read 2.
#[test]
fn rr1_a_mode_keeps_its_value_for_a_token_that_inherits_a_reference() {
    let project = Project::themed(
        "alias-override",
        &json!({
            "a": { "$root": number(1.0) },
            "x": number_alias("a.$root"),
            "plain": number(7.0)
        }),
        &json!({ "a": { "$root": number(2.0) }, "x": number(1.0) }),
        &target("tokens-studio", "preserve_references = true"),
    );
    let build = project.build().expect("export");
    let exported = file(&build, "tokens.txt");
    let doc: Value = serde_json::from_str(exported).unwrap();
    assert_eq!(doc["light"]["x"]["value"], json!("{a}"));
    assert_eq!(doc["dark"]["a"]["value"], json!(2.0));
    assert_eq!(doc["dark"]["x"]["value"], json!(1.0), "{exported}");
    // What a mode inherits as a plain value is still left out.
    assert!(doc["dark"].get("plain").is_none(), "{exported}");

    let imported = import_tokens_studio(exported).expect("import");
    let back = std::env::temp_dir().join(format!("kento-review-b-override-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&back);
    for (path, contents) in &imported.files {
        let dest = back.join(path);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(dest, contents).unwrap();
    }
    let (config, base_dir) = Config::load_or_discover(Some(&back)).expect("imported config");
    for (theme, a, x) in [("light", 1.0, 1.0), ("dark", 2.0, 1.0)] {
        let inputs = BTreeMap::from([("theme".to_owned(), theme.to_owned())]);
        let check = check_project(&config, &base_dir, &inputs).expect("check imported");
        assert_eq!(check.error_count(), 0, "{theme}: {:?}", check.diagnostics);
        let value = |path: &str| {
            let token = check.resolved.iter().find(|(p, _)| p.as_str() == path);
            token
                .unwrap_or_else(|| panic!("{path} missing"))
                .1
                .value
                .clone()
        };
        assert_eq!(value("a"), json!(a), "{theme}");
        assert_eq!(value("x"), json!(x), "{theme}");
        assert_eq!(value("plain"), json!(7.0), "{theme}");
    }
    let _ = std::fs::remove_dir_all(&back);

    // A mode that changes the target and lets the reference follow it inherits the
    // reference: read against dark's tokens it gives dark's value, and stays a reference.
    let project = Project::themed(
        "alias-follow",
        &json!({ "a": { "$root": number(1.0) }, "x": number_alias("a.$root") }),
        &json!({ "a": { "$root": number(2.0) } }),
        &target("tokens-studio", "preserve_references = true"),
    );
    let build = project.build().expect("export");
    let doc: Value = serde_json::from_str(file(&build, "tokens.txt")).unwrap();
    assert_eq!(doc["light"]["x"]["value"], json!("{a}"));
    assert_eq!(doc["dark"]["a"]["value"], json!(2.0));
    assert!(doc["dark"].get("x").is_none(), "{doc}");
}

// ---------------------------------------------------------------------------------------------
// Second review. #2 and #3: asset catalogs check every axis's context on its own
// ---------------------------------------------------------------------------------------------

fn rgb(r: f64, g: f64, b: f64) -> Value {
    json!({ "$type": "color", "$value": { "colorSpace": "srgb", "components": [r, g, b] } })
}

/// `theme=dark` alone defines `a`; `other=dark` is empty. The two used to be one `dark`,
/// with the last axis's tokens and the first axis's name.
#[test]
fn rr2_an_asset_catalog_blames_the_axis_whose_context_defines_the_color() {
    let red = rgb(1.0, 0.0, 0.0);
    for order in [["theme", "other"], ["other", "theme"]] {
        for extra in ["", "split_by_group = true"] {
            let axes: Vec<(&str, Value)> = order
                .iter()
                .map(|axis| {
                    let tokens = if *axis == "theme" {
                        json!({ "a": red })
                    } else {
                        json!({})
                    };
                    (*axis, tokens)
                })
                .collect();
            let project = Project::two_axes(
                "xc-axes",
                &json!({ "b": color(0.0) }),
                &axes,
                &target("xcassets", extra),
            );
            let report = project.stranded();
            assert_eq!(report.0.len(), 1, "{order:?} {extra:?}: {report}");
            assert_eq!(
                (report.0[0].path.as_str(), report.0[0].context.as_str()),
                ("a", "theme=dark"),
                "{order:?} {extra:?}"
            );
            assert_eq!(
                report.0[0].reason,
                StrandedReason::NoDeclaration("default color for its color set"),
                "{order:?} {extra:?}"
            );
        }
    }
}

/// Both axes have a `dark`, and both are Apple's one dark appearance.
#[test]
fn rr2_two_contexts_cannot_write_different_colors_to_one_appearance() {
    let base = json!({ "a": color(0.0), "b": color(1.0) });
    for order in [["theme", "other"], ["other", "theme"]] {
        let dark = |axis: &str, same: bool| {
            if axis == "theme" || same {
                json!({ "a": rgb(1.0, 0.0, 0.0) })
            } else {
                json!({ "a": rgb(0.0, 0.0, 1.0) })
            }
        };
        for extra in ["", "split_by_group = true"] {
            let axes: Vec<_> = order.iter().map(|a| (*a, dark(a, false))).collect();
            let project = Project::two_axes("xc-clash", &base, &axes, &target("xcassets", extra));
            let report = project.stranded();
            assert_eq!(report.0.len(), 1, "{order:?}: {report}");
            let token = &report.0[0];
            assert_eq!(token.path, "a");
            assert_eq!(
                token.reason,
                StrandedReason::Contested("the dark appearance of its color set")
            );
            // The axis written first holds the appearance; the other is the one refused.
            let [first, second] = order.map(|axis| format!("{axis}=dark"));
            assert_eq!(token.other_context.as_deref(), Some(first.as_str()));
            assert_eq!(token.context, second);
            let text = report.to_string();
            assert!(
                text.contains(&first) && text.contains(&second) && text.contains("exclude"),
                "{text}"
            );
        }

        // The same color from both is one entry.
        let axes: Vec<_> = order.iter().map(|a| (*a, dark(a, true))).collect();
        let project = Project::two_axes("xc-agree", &base, &axes, &target("xcassets", ""));
        let build = project.build().expect("agreeing contexts build");
        let set: Value = serde_json::from_str(file(&build, "A.colorset/Contents.json")).unwrap();
        assert_eq!(set["colors"].as_array().unwrap().len(), 2, "{set}");
    }
}

#[test]
fn rr3_a_color_over_a_default_that_is_not_a_color_is_a_type_mismatch() {
    for extra in ["", "split_by_group = true"] {
        let project = Project::themed(
            "xc-type",
            &json!({ "b": color(0.0), "a": number(2.0) }),
            &json!({ "a": rgb(1.0, 0.0, 0.0) }),
            &target("xcassets", extra),
        );
        let report = project.stranded();
        assert_eq!(report.0.len(), 1, "{extra:?}: {report}");
        assert_eq!(
            (report.0[0].path.as_str(), report.0[0].context.as_str()),
            ("a", "theme=dark")
        );
        assert_eq!(
            report.0[0].reason,
            StrandedReason::DefaultType {
                is: "color",
                needs: "default color for its color set"
            }
        );
        let text = report.to_string();
        assert!(
            text.contains("is a color in context theme=dark")
                && text.contains("has another type")
                && text.contains("Make the token a color in the default context"),
            "{text}"
        );

        // A number in every context is nothing a catalog writes; a color that turns into a
        // number in dark keeps its default color and gets no dark entry.
        let project = Project::themed(
            "xc-numbers",
            &json!({ "b": color(0.0), "a": number(2.0), "c": color(0.5) }),
            &json!({ "a": number(3.0), "c": number(1.0) }),
            &target("xcassets", extra),
        );
        let build = project.build().expect("numbers are ignored");
        let sets: Vec<String> = build
            .files
            .iter()
            .map(|f| f.path.to_string_lossy().into_owned())
            .filter(|p| p.contains(".colorset"))
            .collect();
        assert_eq!(sets.len(), 2, "{sets:?}");
        assert!(!sets.iter().any(|p| p.contains("A.colorset")), "{sets:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Second review. #4: checked entry points for the native renderers
// ---------------------------------------------------------------------------------------------

#[test]
fn rr4_checked_native_renderers_reject_what_the_string_helpers_cannot_report() {
    for context_only in [true, false] {
        let dark = if context_only {
            json!({ "a": { "y": number(2.0) } })
        } else {
            json!({ "a": { "x": number(2.0) } })
        };
        let project = Project::themed(
            "direct-native",
            &json!({ "a": { "x": number(1.0) } }),
            &dark,
            "",
        );
        let (config, base_dir, _) = project.loaded();
        let mut themes = BTreeMap::new();
        for theme in ["light", "dark"] {
            let inputs = BTreeMap::from([("theme".to_owned(), theme.to_owned())]);
            let check = check_project(&config, &base_dir, &inputs).expect("check");
            themes.insert(theme.to_owned(), check.resolved);
        }
        let base = themes["light"].clone();

        let results = [
            (
                "flutter",
                render_multi_context_flutter_checked(&base, &themes, 16.0),
                render_multi_context_flutter(&base, &themes, 16.0),
            ),
            (
                "swift",
                render_multi_context_swift_checked(&base, &themes, 16.0),
                render_multi_context_swift(&base, &themes, 16.0),
            ),
            (
                "kotlin",
                render_multi_context_kotlin_checked("light", &base, &themes, 16.0),
                render_multi_context_kotlin("light", &base, &themes, 16.0),
            ),
        ];
        for (plugin, checked, unchecked) in results {
            match (context_only, checked) {
                // Valid input: the checked call returns what the String helper returns.
                (false, Ok(text)) => {
                    assert_eq!(text, unchecked, "{plugin}");
                    if plugin == "flutter" {
                        assert_eq!(assert_dart_instances_are_complete(&text), 2);
                    }
                }
                (true, Err(CompileError::StrandedTokens(report))) => {
                    assert_eq!(report.0.len(), 1, "{plugin}: {report}");
                    assert_eq!(report.0[0].path, "a.y", "{plugin}");
                    assert_eq!(report.0[0].context, "dark", "{plugin}");
                    assert!(
                        matches!(report.0[0].reason, StrandedReason::NoDeclaration(_)),
                        "{plugin}"
                    );
                    assert!(!report.to_string().contains("[targets."), "{report}");
                }
                (_, other) => panic!("{plugin} (context_only = {context_only}): {other:?}"),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Third review: a color set's appearance, when a context sets the default color itself
// ---------------------------------------------------------------------------------------------

/// The color set of `a` as `(appearance clauses, red component)` per entry.
fn color_set_a(build: &BuildOutput) -> Vec<(Option<Value>, String)> {
    let set: Value = serde_json::from_str(file(build, "A.colorset/Contents.json")).unwrap();
    set["colors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry.get("appearances").cloned(),
                entry["color"]["components"]["red"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            )
        })
        .collect()
}

/// The two layouts in which two contexts are Apple's one dark appearance: a `dark` on each
/// of two axes (in either resolution order), and `dark` beside `night` on one axis. `first`
/// and `second` are what the two contexts define for themselves.
fn dark_twice(label: &str, first: &Value, second: &Value, extra: &str) -> Vec<(String, Project)> {
    let base = json!({ "a": rgb(0.0, 0.0, 0.0) });
    let targets = target("xcassets", extra);
    vec![
        (
            "theme=dark, other=dark".to_owned(),
            Project::two_axes(
                label,
                &base,
                &[("theme", first.clone()), ("other", second.clone())],
                &targets,
            ),
        ),
        (
            "other=dark, theme=dark".to_owned(),
            Project::two_axes(
                label,
                &base,
                &[("other", second.clone()), ("theme", first.clone())],
                &targets,
            ),
        ),
        (
            "theme=dark, theme=night".to_owned(),
            Project::new(
                label,
                &base,
                &[
                    ("light", json!({})),
                    ("dark", first.clone()),
                    ("night", second.clone()),
                ],
                &targets,
            ),
        ),
    ]
}

/// One context sets red and the other sets the default black itself. The black one used to
/// be dropped as redundant before the two were compared, so it silently got red.
#[test]
fn rrr1_a_context_that_sets_the_default_color_itself_still_contests_the_appearance() {
    let red = json!({ "a": rgb(1.0, 0.0, 0.0) });
    let black = json!({ "a": rgb(0.0, 0.0, 0.0) });
    let dark_entry = Some(json!([{ "appearance": "luminosity", "value": "dark" }]));
    for extra in ["", "split_by_group = true"] {
        for (layout, project) in dark_twice("pinned", &red, &black, extra) {
            let report = project.stranded();
            assert_eq!(report.0.len(), 1, "{layout} {extra:?}: {report}");
            let token = &report.0[0];
            assert_eq!(token.path, "a", "{layout}");
            assert_eq!(
                token.reason,
                StrandedReason::Contested("the dark appearance of its color set"),
                "{layout}"
            );
            // Both contexts are named, whichever is written first.
            let mut named = vec![
                token.context.clone(),
                token.other_context.clone().expect("the other context"),
            ];
            named.sort();
            let mut expected: Vec<String> = layout.split(", ").map(ToOwned::to_owned).collect();
            expected.sort();
            assert_eq!(named, expected, "{layout} {extra:?}");
        }

        // A context that defines nothing for the token inherits the default and says nothing
        // about the appearance: the other context's red is the dark color.
        for (layout, project) in dark_twice("inherits", &red, &json!({}), extra) {
            let build = project
                .build()
                .unwrap_or_else(|e| panic!("{layout} {extra:?}: {e}"));
            assert_eq!(
                color_set_a(&build),
                [
                    (None, "0.0000".to_owned()),
                    (dark_entry.clone(), "1.0000".to_owned())
                ],
                "{layout} {extra:?}"
            );
        }

        // Both set the default color: they agree, and there is no appearance to add.
        for (layout, project) in dark_twice("all-black", &black, &black, extra) {
            let build = project
                .build()
                .unwrap_or_else(|e| panic!("{layout} {extra:?}: {e}"));
            assert_eq!(
                color_set_a(&build),
                [(None, "0.0000".to_owned())],
                "{layout} {extra:?}"
            );
        }
    }
}

/// The same red from both contexts, one of them with the optional `hex`, which a catalog
/// does not carry: they agree.
#[test]
fn rrr2_colors_are_compared_as_the_catalog_writes_them() {
    let red = json!({ "a": rgb(1.0, 0.0, 0.0) });
    let red_with_hex = json!({ "a": { "$type": "color", "$value": {
        "colorSpace": "srgb", "components": [1.0, 0.0, 0.0], "hex": "#ff0000"
    } } });
    let dark_entry = Some(json!([{ "appearance": "luminosity", "value": "dark" }]));
    for extra in ["", "split_by_group = true"] {
        for (first, second) in [(&red, &red_with_hex), (&red_with_hex, &red)] {
            for (layout, project) in dark_twice("hex", first, second, extra) {
                let build = project
                    .build()
                    .unwrap_or_else(|e| panic!("{layout} {extra:?}: {e}"));
                assert_eq!(
                    color_set_a(&build),
                    [
                        (None, "0.0000".to_owned()),
                        (dark_entry.clone(), "1.0000".to_owned())
                    ],
                    "{layout} {extra:?}"
                );
            }
        }
        // Different colors still disagree.
        let blue = json!({ "a": rgb(0.0, 0.0, 1.0) });
        for (layout, project) in dark_twice("hex-differs", &red_with_hex, &blue, extra) {
            let report = project.stranded();
            assert!(
                matches!(report.0[0].reason, StrandedReason::Contested(_)),
                "{layout}: {report}"
            );
        }
    }
}

/// The names of the tokens a run's `theme` context supplies.
fn supplied(project: &Project, theme: &str) -> Vec<String> {
    let inputs = BTreeMap::from([("theme".to_owned(), theme.to_owned())]);
    let run = resolve_document_file(&project.dir.join("system.resolver.json"), &inputs, false);
    assert!(
        !run.diagnostics
            .iter()
            .any(|d| d.severity == kento_core::Severity::Error),
        "{:?}",
        run.diagnostics
    );
    run.context_tokens["theme"]
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// Night points `ui` at another group and so supplies `ui.a` (the default black) without
/// naming it. Only declared tokens were recorded, so night's `ui.a` looked inherited from
/// the base and dark's red was written for night, too.
#[test]
fn rrrr1_a_context_that_redirects_a_group_supplies_what_the_group_inherits() {
    let black = rgb(0.0, 0.0, 0.0);
    let red = rgb(1.0, 0.0, 0.0);
    let base = json!({
        "neutral": { "a": black },
        "alternate": { "a": black },
        "ui": { "$extends": "#/neutral" }
    });
    let dark = json!({ "ui": { "a": red } });
    let redirect = json!({ "alternate": { "a": black }, "ui": { "$extends": "#/alternate" } });
    let dark_entry = Some(json!([{ "appearance": "luminosity", "value": "dark" }]));
    let ui_a = |build: &BuildOutput| -> Vec<(Option<Value>, String)> {
        let set: Value = serde_json::from_str(file(build, "UiA.colorset/Contents.json")).unwrap();
        set["colors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry.get("appearances").cloned(),
                    entry["color"]["components"]["red"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                )
            })
            .collect()
    };

    for extra in ["", "split_by_group = true"] {
        let targets = target("xcassets", extra);
        let themes = |night: &Value| {
            [
                ("light", json!({})),
                ("dark", dark.clone()),
                ("night", night.clone()),
            ]
        };

        let project = Project::new("extends", &base, &themes(&redirect), &targets);
        assert_eq!(supplied(&project, "night"), ["alternate.a", "ui.a"]);
        assert_eq!(supplied(&project, "dark"), ["ui.a"]);
        let report = project.stranded();
        assert_eq!(report.0.len(), 1, "{extra:?}: {report}");
        let token = &report.0[0];
        assert_eq!(token.path, "ui.a");
        assert_eq!(
            token.reason,
            StrandedReason::Contested("the dark appearance of its color set")
        );
        let mut named = vec![
            token.context.clone(),
            token.other_context.clone().expect("the other context"),
        ];
        named.sort();
        assert_eq!(named, ["theme=dark", "theme=night"], "{extra:?}");
        let message = report.to_string();
        assert!(
            message.contains("theme=dark") && message.contains("theme=night"),
            "{message}"
        );

        // Only the base declares the inheritance and night supplies nothing: night says
        // nothing about `ui.a`, and dark's red is the dark color.
        let project = Project::new("extends-base", &base, &themes(&json!({})), &targets);
        assert_eq!(supplied(&project, "night"), [] as [&str; 0]);
        let build = project.build().unwrap_or_else(|e| panic!("{extra:?}: {e}"));
        assert_eq!(
            ui_a(&build),
            [
                (None, "0.0000".to_owned()),
                (dark_entry.clone(), "1.0000".to_owned())
            ],
            "{extra:?}"
        );

        // A token the group has of its own is not what the redirect supplies. Night gives
        // `ui.b` through `alternate`, but `ui.a` stays the base's.
        let base = json!({
            "neutral": { "b": black },
            "alternate": { "a": red, "b": black },
            "ui": { "$extends": "#/neutral", "a": black }
        });
        let night = json!({ "ui": { "$extends": "#/alternate" } });
        let project = Project::new("extends-local", &base, &themes(&night), &targets);
        assert_eq!(supplied(&project, "night"), ["ui.b"]);
        let build = project.build().unwrap_or_else(|e| panic!("{extra:?}: {e}"));
        assert_eq!(
            ui_a(&build),
            [
                (None, "0.0000".to_owned()),
                (dark_entry.clone(), "1.0000".to_owned())
            ],
            "{extra:?}"
        );
    }
}

/// A redirect that a later layer replaces supplies nothing.
#[test]
fn rrrr1_an_extends_that_a_later_axis_replaces_supplies_nothing() {
    let black = rgb(0.0, 0.0, 0.0);
    let base = json!({
        "neutral": { "a": black },
        "alternate": { "a": black },
        "third": { "a": black },
        "ui": { "$extends": "#/neutral" }
    });
    let project = Project::two_axes(
        "extends-replaced",
        &base,
        &[
            ("theme", json!({ "ui": { "$extends": "#/alternate" } })),
            ("other", json!({ "ui": { "$extends": "#/third" } })),
        ],
        &target("xcassets", ""),
    );
    let inputs = BTreeMap::from([
        ("theme".to_owned(), "dark".to_owned()),
        ("other".to_owned(), "dark".to_owned()),
    ]);
    let run = resolve_document_file(&project.dir.join("system.resolver.json"), &inputs, false);
    let names = |axis: &str| -> Vec<String> {
        run.context_tokens[axis]
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert_eq!(names("theme"), [] as [&str; 0]);
    assert_eq!(names("other"), ["ui.a"]);
}

/// What the catalog for `a` was before explicit default assignments took part in the
/// agreement check: default, high contrast, dark.
const ORDER_COLOR_SET: &str = r#"{
  "colors": [
    {
      "color": {
        "color-space": "srgb",
        "components": {
          "alpha": "1.0000",
          "blue": "0.0000",
          "green": "0.0000",
          "red": "0.0000"
        }
      },
      "idiom": "universal"
    },
    {
      "appearances": [
        {
          "appearance": "contrast",
          "value": "high"
        }
      ],
      "color": {
        "color-space": "srgb",
        "components": {
          "alpha": "1.0000",
          "blue": "0.0000",
          "green": "0.0000",
          "red": "1.0000"
        }
      },
      "idiom": "universal"
    },
    {
      "appearances": [
        {
          "appearance": "luminosity",
          "value": "dark"
        }
      ],
      "color": {
        "color-space": "srgb",
        "components": {
          "alpha": "1.0000",
          "blue": "0.0000",
          "green": "0.0000",
          "red": "0.0000"
        }
      },
      "idiom": "universal"
    }
  ],
  "info": {
    "author": "kento",
    "version": 1
  }
}
"#;

/// Dark restates the default black, high-contrast is red, and night is black with a `hex`.
/// Only night makes the dark appearance worth writing, so its entry belongs after
/// high-contrast's; dark's restated default had reserved the place before it.
#[test]
fn rrrr2_a_restated_default_does_not_move_an_appearance_entry() {
    let base = json!({ "a": rgb(0.0, 0.0, 0.0) });
    let night = json!({ "a": { "$type": "color", "$value": {
        "colorSpace": "srgb", "components": [0.0, 0.0, 0.0], "hex": "#000000"
    } } });
    for extra in ["", "split_by_group = true"] {
        let project = Project::new(
            "order",
            &base,
            &[
                ("light", json!({})),
                ("dark", base.clone()),
                ("night", night.clone()),
                ("high-contrast", json!({ "a": rgb(1.0, 0.0, 0.0) })),
            ],
            &target("xcassets", extra),
        );
        let build = project.build().unwrap_or_else(|e| panic!("{extra:?}: {e}"));
        assert_eq!(
            file(&build, "A.colorset/Contents.json"),
            ORDER_COLOR_SET,
            "{extra:?}"
        );
    }
}

/// Which directive a traced token belongs to: the one that places it. Nothing is reported
/// for the groups an inherited subtree was built from, or for a group's own tokens.
#[test]
fn perf1_one_expansion_says_which_extends_places_each_token() {
    let token = json!({ "$type": "number", "$value": 1 });
    let mut doc = json!({
        "palette": { "a": token, "b": token },
        "alt": { "sub": { "$extends": "#/palette" }, "x": token, "$root": token },
        "ui": {
            "$extends": "#/alt",
            "x": token,
            "sub": { "b": token },
            "own": { "$extends": "#/palette", "b": token }
        },
        // Both the outer and the nested directive bring `both.sub.a`; the outer one's is kept.
        "both": { "$extends": "#/alt", "sub": { "$extends": "#/palette" } }
    });
    let mut diagnostics = Vec::new();
    let mut traced: Vec<(String, String)> =
        kento_parser::expand_extends_traced(&mut doc, None, &mut diagnostics)
            .into_iter()
            .map(|token| (token.path, token.group))
            .collect();
    traced.sort();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let expected = [
        ("alt.sub.a", "/alt/sub"),
        ("alt.sub.b", "/alt/sub"),
        ("both.$root", "/both"),
        ("both.sub.a", "/both"),
        ("both.sub.b", "/both"),
        ("both.x", "/both"),
        ("ui.$root", "/ui"),
        ("ui.own.a", "/ui/own"),
        ("ui.sub.a", "/ui"),
    ];
    let expected: Vec<(String, String)> = expected
        .iter()
        .map(|(path, group)| ((*path).to_owned(), (*group).to_owned()))
        .collect();
    assert_eq!(traced, expected);

    // The traced expansion is the plain one.
    let mut plain = json!({
        "palette": { "a": token, "b": token },
        "ui": { "$extends": "#/palette", "b": token }
    });
    let mut same = plain.clone();
    kento_parser::expand_extends(&mut plain, None, &mut diagnostics);
    kento_parser::expand_extends_traced(&mut same, None, &mut diagnostics);
    assert_eq!(plain, same);
}

/// Resolves `count` groups that a context points at a palette, beside `count` plain tokens:
/// how many documents were expanded for it, and how many tokens the context supplies.
fn redirect_run(count: usize) -> (usize, usize) {
    let token = json!({ "$type": "number", "$value": 1 });
    let plain: serde_json::Map<String, Value> = (0..count)
        .map(|i| (format!("n{i}"), token.clone()))
        .collect();
    let groups: serde_json::Map<String, Value> = (0..count)
        .map(|i| (format!("ui{i}"), json!({ "$extends": "#/palette" })))
        .collect();
    let project = Project::new(
        "extends-scale",
        &json!({ "palette": { "a": token }, "other": plain }),
        &[("light", json!({})), ("dark", Value::Object(groups))],
        "",
    );
    let resolver = project.dir.join("system.resolver.json");
    let inputs = BTreeMap::from([("theme".to_owned(), "dark".to_owned())]);
    // The count is this thread's, so other tests do not move it.
    let before = kento_parser::extends::expansion_count();
    let run = resolve_document_file(&resolver, &inputs, false);
    let expansions = kento_parser::extends::expansion_count() - before;
    (expansions, run.context_tokens["theme"].len())
}

/// Tracking what `$extends` supplies costs the one expansion a run needs anyway, however
/// many directives a context declares. It used to expand the whole document again for each
/// directive, which is what made the work quadratic.
#[test]
fn perf1_tracking_inherited_tokens_expands_the_document_once() {
    assert_eq!(redirect_run(0), (1, 0));
    assert_eq!(redirect_run(250), (1, 250));
    assert_eq!(redirect_run(2000), (1, 2000));
}

/// A nested group inherits black through the base's own `$extends`, and night points the
/// outer group at another group that has the same black token. Night's directive is the
/// one that places the token, so night supplies it and contests dark's red. With either
/// directive removed the document was the same, so neither used to own the token and dark's
/// red was written for night.
#[test]
fn perf1_an_outer_redirect_owns_a_token_a_nested_extends_would_also_bring() {
    let black = rgb(0.0, 0.0, 0.0);
    let base = json!({
        "palette": { "a": black },
        "alt": { "sub": { "a": black } },
        "ui": { "sub": { "$extends": "#/palette" } }
    });
    for extra in ["", "split_by_group = true"] {
        let project = Project::new(
            "extends-both",
            &base,
            &[
                ("light", json!({})),
                (
                    "dark",
                    json!({ "ui": { "sub": { "a": rgb(1.0, 0.0, 0.0) } } }),
                ),
                ("night", json!({ "ui": { "$extends": "#/alt" } })),
            ],
            &target("xcassets", extra),
        );
        assert_eq!(supplied(&project, "night"), ["ui.sub.a"]);
        let report = project.stranded();
        assert_eq!(report.0.len(), 1, "{extra:?}: {report}");
        let token = &report.0[0];
        assert_eq!(token.path, "ui.sub.a");
        assert!(
            matches!(token.reason, StrandedReason::Contested(_)),
            "{report}"
        );
        let mut named = vec![
            token.context.clone(),
            token.other_context.clone().expect("the other context"),
        ];
        named.sort();
        assert_eq!(named, ["theme=dark", "theme=night"], "{extra:?}");
    }
}
