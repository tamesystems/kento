//! A modifier context that fails to resolve fails the build for every target that needs that
//! run, before anything is written. Targets that do not use the run keep building.

use kento_compiler::{
    BuildOutput, CompileError, ContextFailure, build_audit_manifest, build_targets, check_project,
};
use kento_core::Config;
use kento_mcp::McpServer;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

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
    /// `modifiers`: `(axis, [(context, tokens)])`; the first context of each axis is its default.
    fn new(
        label: &str,
        base: &Value,
        modifiers: &[(&str, &[(&str, Value)])],
        targets: &str,
    ) -> Self {
        let id = PROJECT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kento-ctxfail-{label}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut axes = serde_json::Map::new();
        let mut order = vec![json!({ "$ref": "#/sets/base" })];
        for (axis, contexts) in modifiers {
            let mut map = serde_json::Map::new();
            for (context, tokens) in *contexts {
                let file = format!("{axis}-{context}.tokens.json");
                std::fs::write(dir.join(&file), tokens.to_string()).unwrap();
                map.insert((*context).to_owned(), json!([{ "$ref": file }]));
            }
            axes.insert(
                (*axis).to_owned(),
                json!({ "default": contexts[0].0, "contexts": map }),
            );
            order.push(json!({ "$ref": format!("#/modifiers/{axis}") }));
        }
        let resolver = json!({
            "version": "2025.10",
            "name": "ctxfail",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": axes,
            "resolutionOrder": order
        });
        std::fs::write(dir.join("system.resolver.json"), resolver.to_string()).unwrap();
        std::fs::write(dir.join("base.tokens.json"), base.to_string()).unwrap();
        std::fs::write(
            dir.join("kento.toml"),
            format!(
                "[project]\nname = \"ctxfail\"\nresolver = \"system.resolver.json\"\n\n[validation]\nstrict = false\n{targets}"
            ),
        )
        .unwrap();
        Self { dir }
    }

    /// Codex's reproduction: light `a = 1`, dark `a = {missing}`.
    fn broken_dark(label: &str, targets: &str) -> Self {
        Self::new(
            label,
            &json!({ "a": color(1.0) }),
            &[(
                "theme",
                &[
                    ("light", json!({})),
                    ("dark", json!({ "a": alias("missing") })),
                ],
            )],
            targets,
        )
    }

    fn build(&self) -> Result<BuildOutput, CompileError> {
        let (config, base_dir) = Config::load_or_discover(Some(&self.dir)).expect("load config");
        let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
        assert_eq!(check.error_count(), 0, "default context is valid");
        build_targets(&config, &check, &base_dir)
    }

    fn failures(&self) -> Vec<ContextFailure> {
        match self.build() {
            Err(CompileError::ContextResolution(report)) => {
                assert!(
                    report.to_string().contains("no files were written"),
                    "{report}"
                );
                assert!(!self.dir.join("out").exists(), "failed build wrote output");
                report.0
            }
            Err(other) => panic!("expected a context failure, got: {other}"),
            Ok(_) => panic!("expected a context failure, build succeeded"),
        }
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn target(id: &str, contexts: bool) -> String {
    let file = match id {
        "docs" => "index.html",
        "xcassets" => "Tokens.xcassets",
        "android-xml" => "values/tokens.xml",
        _ => "tokens.txt",
    };
    format!(
        "\n[targets.{id}]\nplugin = \"{id}\"\noutput = \"out/{id}/{file}\"\ncontexts = {contexts}\n"
    )
}

/// Every built-in generator that consumes context runs.
const CONTEXT_TARGETS: [&str; 15] = [
    "css",
    "tailwind",
    "typescript",
    "react-native",
    "scss",
    "lit",
    "stylex",
    "vanilla-extract",
    "android-xml",
    "xcassets",
    "swift",
    "kotlin",
    "flutter",
    "panda",
    "docs",
];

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

#[test]
fn a_failing_context_fails_every_target_that_consumes_it() {
    for id in CONTEXT_TARGETS {
        let project = Project::broken_dark(id, &target(id, true));
        let failures = project.failures();
        assert_eq!(failures.len(), 1, "{id}: {failures:#?}");
        let failure = &failures[0];
        assert_eq!(
            failure.varied,
            BTreeMap::from([("theme".to_owned(), "dark".to_owned())]),
            "{id}"
        );
        assert!(failure.targets.contains(id), "{id}: {failure:#?}");
        // Names the axis, the context, the target and the resolver's own diagnostic.
        let text = failure.to_string();
        for needle in ["axis 'theme'", "context 'dark'", id, "missing"] {
            assert!(
                text.contains(needle),
                "{id}: diagnostic lacks {needle}: {text}"
            );
        }
    }

    // The joint build reports the one failed run once, with every target that needs it.
    let all: String = CONTEXT_TARGETS.iter().map(|id| target(id, true)).collect();
    let joint = Project::broken_dark("joint", &all);
    let failures = joint.failures();
    assert_eq!(failures.len(), 1, "{failures:#?}");
    for id in CONTEXT_TARGETS {
        assert!(
            failures[0].targets.contains(id),
            "{id} missing: {failures:#?}"
        );
    }
}

#[test]
fn a_target_that_does_not_use_the_failing_run_still_builds() {
    // `contexts = false` targets only read the default context.
    let restricted: String = ["css", "scss", "typescript", "json", "docs"]
        .iter()
        .map(|id| target(id, false))
        .collect();
    let alone = Project::broken_dark("restricted", &restricted);
    let build = alone.build().expect("no target needs the dark run");
    assert_eq!(build.files.len(), 5);

    // Next to a target that does need it, only that target is blamed.
    let mixed = Project::broken_dark("mixed", &format!("{restricted}{}", target("kotlin", true)));
    let failures = mixed.failures();
    assert_eq!(
        failures[0].targets.iter().collect::<Vec<_>>(),
        ["kotlin"],
        "{failures:#?}"
    );
}

#[test]
fn multi_axis_failures_reach_only_the_generators_that_read_that_run() {
    // `a -> p` in dark and `p -> a` in compact are each fine alone; together they are a cycle,
    // so only the dark + compact combination fails.
    let combo = |targets: &str| {
        Project::new(
            "combo",
            &json!({ "a": color(1.0), "p": color(0.0) }),
            &[
                (
                    "theme",
                    &[("light", json!({})), ("dark", json!({ "a": alias("p") }))],
                ),
                (
                    "density",
                    &[
                        ("comfortable", json!({})),
                        ("compact", json!({ "p": alias("a") })),
                    ],
                ),
            ],
            targets,
        )
    };
    for id in ["css", "typescript", "react-native"] {
        let failures = combo(&target(id, true)).failures();
        assert_eq!(failures.len(), 1, "{id}: {failures:#?}");
        assert_eq!(
            failures[0].varied,
            BTreeMap::from([
                ("density".to_owned(), "compact".to_owned()),
                ("theme".to_owned(), "dark".to_owned()),
            ])
        );
        let text = failures[0].to_string();
        for needle in [
            "axis 'theme', context 'dark'",
            "axis 'density', context 'compact'",
            id,
        ] {
            assert!(text.contains(needle), "{id}: {text}");
        }
    }
    // Generators that read single-axis runs only never ask for the combination.
    for id in ["flutter", "swift", "kotlin", "scss", "panda", "docs"] {
        combo(&target(id, true))
            .build()
            .unwrap_or_else(|err| panic!("{id} does not use the combination: {err}"));
    }

    // A failing context on the second axis: primary-axis-only generators do not use it.
    let secondary = |targets: &str| {
        Project::new(
            "secondary",
            &json!({ "a": color(1.0) }),
            &[
                (
                    "theme",
                    &[("light", json!({})), ("dark", json!({ "a": color(0.0) }))],
                ),
                (
                    "density",
                    &[
                        ("comfortable", json!({})),
                        ("compact", json!({ "a": alias("missing") })),
                    ],
                ),
            ],
            targets,
        )
    };
    for id in ["css", "typescript", "scss", "android-xml"] {
        let failures = secondary(&target(id, true)).failures();
        assert_eq!(
            failures[0].varied.get("density").map(String::as_str),
            Some("compact"),
            "{id}: {failures:#?}"
        );
        assert!(
            failures
                .iter()
                .all(|f| !f.varied.is_empty() && f.targets.contains(id))
        );
    }
    for id in ["flutter", "swift", "kotlin", "docs"] {
        secondary(&target(id, true))
            .build()
            .unwrap_or_else(|err| panic!("{id} only reads the theme axis: {err}"));
    }
}

#[test]
fn audit_and_mcp_report_a_failing_context() {
    let project = Project::broken_dark("tools", &target("css", true));
    let (config, base_dir) = Config::load_or_discover(Some(&project.dir)).unwrap();
    let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
    match build_audit_manifest(&config, &check, &base_dir) {
        Err(CompileError::ContextResolution(report)) => {
            let text = report.to_string();
            assert!(text.contains("axis 'theme', context 'dark'"), "{text}");
            assert!(text.contains("missing"), "{text}");
        }
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("audit indexed a project with an unresolvable context"),
    }

    let server = McpServer::new(&project.dir);
    let call = |arguments: Value| -> Value {
        let request = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "inspect_token", "arguments": arguments }
        });
        serde_json::from_str(&server.handle_message(&request.to_string()).unwrap()).unwrap()
    };
    let dark = call(json!({ "path": "a", "context": { "theme": "dark" } }));
    assert_eq!(dark["result"]["isError"], json!(true), "{dark}");
    let text = dark["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("axis 'theme', context 'dark'"), "{text}");
    assert!(text.contains("missing"), "{text}");
}

#[test]
fn cli_build_and_docs_fail_without_writing() {
    let bin = cli();
    let project = Project::broken_dark(
        "cli",
        &format!("{}{}", target("css", true), target("scss", true)),
    );
    for args in [vec!["build"], vec!["docs", "-o", "catalog/index.html"]] {
        let out = Command::new(&bin)
            .args(&args)
            .current_dir(&project.dir)
            .output()
            .expect("run kento");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?} exited 0: {stderr}");
        for needle in ["axis 'theme'", "context 'dark'", "missing"] {
            assert!(
                stderr.contains(needle),
                "{args:?}: stderr lacks {needle}: {stderr}"
            );
        }
        assert!(!project.dir.join("out").exists(), "{args:?} wrote targets");
        assert!(
            !project.dir.join("catalog").exists(),
            "{args:?} wrote a catalog"
        );
    }

    // The docs command resolves its own snapshots: it fails even when no target uses contexts.
    let no_contexts = Project::broken_dark("cli-docs", &target("css", false));
    let out = Command::new(&bin)
        .args(["docs", "-o", "catalog/index.html"])
        .current_dir(&no_contexts.dir)
        .output()
        .expect("run kento docs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("axis 'theme', context 'dark'"), "{stderr}");
    assert!(!no_contexts.dir.join("catalog").exists());

    // A valid project is unaffected.
    let valid = Project::new(
        "cli-valid",
        &json!({ "a": color(1.0) }),
        &[(
            "theme",
            &[("light", json!({})), ("dark", json!({ "a": color(0.0) }))],
        )],
        &target("css", true),
    );
    let out = Command::new(&bin)
        .args(["docs", "-o", "catalog/index.html"])
        .current_dir(&valid.dir)
        .output()
        .expect("run kento docs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(valid.dir.join("catalog/index.html").is_file());
}

// ---------------------------------------------------------------------------------------------
// Review of Phase 1b
// ---------------------------------------------------------------------------------------------

/// `a -> p` in dark and `p -> a` in compact: only dark + compact fails.
fn combination_only(label: &str, targets: &str) -> Project {
    Project::new(
        label,
        &json!({ "a": color(1.0), "p": color(0.0) }),
        &[
            (
                "theme",
                &[("light", json!({})), ("dark", json!({ "a": alias("p") }))],
            ),
            (
                "density",
                &[
                    ("comfortable", json!({})),
                    ("compact", json!({ "p": alias("a") })),
                ],
            ),
        ],
        targets,
    )
}

fn raw_target(plugin: &str, extra: &str) -> String {
    format!(
        "\n[targets.test]\nplugin = \"{plugin}\"\noutput = \"out/test.txt\"\ncontexts = true\n{extra}\n"
    )
}

#[test]
fn fast_paths_fail_only_on_the_runs_they_render() {
    let modes = [
        ("tailwind", "uniwind = true"),
        ("css", "light_dark = true"),
        ("lit", "light_dark = true"),
    ];
    for (plugin, extra) in modes {
        // These branches render single-axis slices: the broken combination is never read.
        combination_only("fast", &raw_target(plugin, extra))
            .build()
            .unwrap_or_else(|err| panic!("{plugin} {extra}: {err}"));

        // A single-axis failure is still fatal.
        let single = Project::new(
            "fast-single",
            &json!({ "a": color(1.0) }),
            &[
                (
                    "theme",
                    &[
                        ("light", json!({})),
                        ("dark", json!({ "a": alias("missing") })),
                    ],
                ),
                (
                    "density",
                    &[("comfortable", json!({})), ("compact", json!({}))],
                ),
            ],
            &raw_target(plugin, extra),
        );
        let failures = single.failures();
        assert!(
            failures
                .iter()
                .any(|f| f.varied == BTreeMap::from([("theme".to_owned(), "dark".to_owned())])),
            "{plugin} {extra}: {failures:#?}"
        );
    }

    // The regular renderers read every combination.
    for (plugin, extra) in [("css", ""), ("tailwind", ""), ("lit", "")] {
        let failures = combination_only("regular", &raw_target(plugin, extra)).failures();
        assert_eq!(failures[0].varied.len(), 2, "{plugin}: {failures:#?}");
    }

    // `light_dark` without a light/dark pair falls back to the regular renderer.
    let fallback = Project::new(
        "fallback",
        &json!({ "a": color(1.0), "p": color(0.0) }),
        &[
            (
                "brand",
                &[("one", json!({})), ("two", json!({ "a": alias("p") }))],
            ),
            (
                "density",
                &[
                    ("comfortable", json!({})),
                    ("compact", json!({ "p": alias("a") })),
                ],
            ),
        ],
        &raw_target("css", "light_dark = true"),
    );
    assert_eq!(fallback.failures()[0].varied.len(), 2);
}

fn mcp(project: &Project, name: &str, arguments: &Value) -> (bool, String) {
    let server = McpServer::new(&project.dir);
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": name, "arguments": arguments }
    });
    let response: Value =
        serde_json::from_str(&server.handle_message(&request.to_string()).unwrap()).unwrap();
    (
        response["result"]["isError"] == json!(true),
        response["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    )
}

#[test]
fn mcp_lookups_fail_only_for_the_requested_snapshot() {
    let projects = [
        ("json", false, false),
        ("typescript", false, false),
        ("css", true, true),
        ("css", false, true),
    ];
    for (plugin, contexts, stylesheet) in projects {
        let project = Project::new(
            "mcp",
            &json!({ "a": color(1.0), "p": color(0.0) }),
            &[(
                "theme",
                &[
                    ("light", json!({})),
                    ("dark", json!({ "a": alias("missing") })),
                ],
            )],
            &target(plugin, contexts),
        );
        let label = format!("{plugin} contexts={contexts}");
        // The default and an explicitly requested valid context answer normally.
        for context in [json!({}), json!({ "theme": "light" })] {
            for (tool, arguments) in [
                ("list_tokens", json!({ "context": context })),
                ("inspect_token", json!({ "path": "p", "context": context })),
                ("search_tokens", json!({ "query": "p", "context": context })),
            ] {
                let (is_error, text) = mcp(&project, tool, &arguments);
                assert!(!is_error, "{label} {tool} {context}: {text}");
                if tool == "inspect_token" && stylesheet {
                    assert!(text.contains("--p"), "{label}: {text}");
                }
            }
        }
        // The broken context, when asked for, is an error in every lookup.
        let dark = json!({ "theme": "dark" });
        for (tool, arguments) in [
            ("list_tokens", json!({ "context": dark })),
            ("inspect_token", json!({ "path": "p", "context": dark })),
            ("search_tokens", json!({ "query": "p", "context": dark })),
            (
                "check_contrast",
                json!({ "foreground": "p", "background": "p", "context": dark }),
            ),
        ] {
            let (is_error, text) = mcp(&project, tool, &arguments);
            assert!(is_error, "{label} {tool}: {text}");
            assert!(text.contains("axis 'theme', context 'dark'"), "{text}");
        }
        let (is_error, text) = mcp(
            &project,
            "check_contrast",
            &json!({ "foreground": "p", "background": "a" }),
        );
        assert!(!is_error, "{label}: {text}");

        // Audit indexes the whole build, so it stays strict where the target reads the run.
        let (config, base_dir) = Config::load_or_discover(Some(&project.dir)).unwrap();
        let check = check_project(&config, &base_dir, &BTreeMap::new()).unwrap();
        let audit = build_audit_manifest(&config, &check, &base_dir);
        if plugin == "css" && contexts {
            assert!(
                matches!(audit, Err(CompileError::ContextResolution(_))),
                "{label}"
            );
        }
    }
}

#[test]
fn cli_names_the_axis_of_a_failing_selected_context() {
    let bin = cli();
    let project = Project::broken_dark("cli-selected", &target("css", false));
    let out = Command::new(&bin)
        .args(["build", "-c", "theme=dark"])
        .current_dir(&project.dir)
        .output()
        .expect("run kento");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("axis 'theme', context 'dark'"), "{stderr}");
    assert!(stderr.contains("missing"), "{stderr}");
    assert!(!project.dir.join("out").exists());

    // The resolver error is printed once, inside the labelled report, by build and docs.
    for args in [
        vec!["build", "-c", "theme=dark"],
        vec!["docs", "-c", "theme=dark", "-o", "catalog/index.html"],
    ] {
        let out = Command::new(&bin)
            .args(&args)
            .current_dir(&project.dir)
            .output()
            .expect("run kento");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?}: {stderr}");
        assert_eq!(stderr.matches("K101").count(), 1, "{args:?}: {stderr}");
        assert!(stderr.contains("axis 'theme', context 'dark'"), "{stderr}");
    }
}

#[test]
fn independent_axes_match_exhaustive_css_ts_and_native_including_ledger() {
    use kento_compiler::{build_targets_with_resolver, load_target_resolver};
    use kento_parser::extends::expansion_count;
    let targets = ["css", "typescript", "react-native"]
        .map(|id| target(id, true))
        .concat();
    let project = Project::new(
        "independent",
        &json!({"a":color(1.0),"b":color(0.0),"alias":alias("a")}),
        &[
            (
                "theme",
                &[("light", json!({})), ("dark", json!({"a":color(0.25)}))],
            ),
            (
                "density",
                &[
                    ("normal", json!({})),
                    ("compact", json!({"b":color(0.75),"extra":color(0.1)})),
                ],
            ),
        ],
        &targets,
    );
    let (config, dir) = Config::load_or_discover(Some(&project.dir)).unwrap();
    let check = check_project(&config, &dir, &BTreeMap::new()).unwrap();
    let session = load_target_resolver(&config, &dir).unwrap();
    let start = expansion_count();
    let optimized = build_targets(&config, &check, &dir).unwrap();
    assert_eq!(
        expansion_count() - start,
        2,
        "only the two single-axis variations"
    );
    let exhaustive = build_targets_with_resolver(
        &config,
        &check,
        Some(&dir),
        Some(session.document()),
        |inputs| session.resolve(inputs, false),
    )
    .unwrap();
    assert_eq!(expansion_count() - start, 5);
    let files = |build: &BuildOutput| {
        build
            .files
            .iter()
            .map(|file| (file.path.clone(), file.contents.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(files(&optimized), files(&exhaustive));
    assert_eq!(
        format!("{:?}", optimized.ledger.records()),
        format!("{:?}", exhaustive.ledger.records())
    );
}

#[test]
fn shared_writes_extends_and_composites_keep_compound_runs() {
    use kento_parser::extends::expansion_count;
    let number = |n| json!({"$type":"number","$value":n});
    for (base, a, b, compound) in [
        (
            json!({"x":number(0)}),
            json!({"x":number(1)}),
            json!({"x":number(0)}),
            true,
        ),
        (
            json!({"g":{"x":number(0)},"h":{"$extends":"{g}"},"y":number(0)}),
            json!({"g":{"x":number(1)}}),
            json!({"y":number(1)}),
            false,
        ),
        (
            json!({"g":{"x":number(0)},"h":{}}),
            json!({"g":{"x":number(1)}}),
            json!({"h":{"$extends":"{g}"}}),
            true,
        ),
        (
            json!({"x":number(0),"y":number(0),"pair":{"$value":["{x}","{y}"]}}),
            json!({"x":number(1)}),
            json!({"y":number(2)}),
            true,
        ),
        (
            json!({"x":number(0),"y":number(0)}),
            json!({"x":{"$value":"{y}"}}),
            json!({"y":number(2)}),
            true,
        ),
    ] {
        let project = Project::new(
            "dependent",
            &base,
            &[
                ("theme", &[("light", json!({})), ("dark", a)]),
                ("density", &[("normal", json!({})), ("compact", b)]),
            ],
            &target("typescript", true),
        );
        let start = expansion_count();
        let build = project.build().unwrap();
        assert_eq!(
            expansion_count() - start,
            4,
            "baseline, both slices and compound for {base}"
        );
        assert_eq!(
            build.files[0]
                .contents
                .contains("export const compoundOverrides ="),
            compound,
            "{base}"
        );
    }
}

#[test]
fn file_session_reuses_parsed_modifiers_and_new_sessions_see_edits() {
    use kento_resolver::PreparedResolver;
    let project = Project::new(
        "cache",
        &json!({"x":color(0.0)}),
        &[("mode", &[("a", json!({"x":color(1.0)}))])],
        &target("css", true),
    );
    let path = project.dir.join("system.resolver.json");
    let session = PreparedResolver::file(&path).unwrap();
    let run = || session.resolve(&BTreeMap::new(), true);
    let first = run();
    assert_eq!(first.loaded_files, 2);
    std::fs::write(project.dir.join("mode-a.tokens.json"), "invalid").unwrap();
    let second = run();
    assert_eq!(second.loaded_files, 2);
    assert!(second.diagnostics.is_empty(), "{:?}", second.diagnostics);
    assert_eq!(first.context_origins, second.context_origins);
    assert_eq!(first.context_tokens, second.context_tokens);
    let fresh = PreparedResolver::file(&path)
        .unwrap()
        .resolve(&BTreeMap::new(), true);
    assert_eq!(
        fresh.diagnostics[0].code,
        kento_core::DiagnosticCode::InvalidJson
    );
}
