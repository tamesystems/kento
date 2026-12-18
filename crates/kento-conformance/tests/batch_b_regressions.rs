//! Regressions for Batch B: special files, audit value pairing, the docs root font size,
//! Panda's `DEFAULT` names and the vendored Apple HIG data.
//!
//! Every fixture is a resolver project built or checked through the real pipeline.

use kento_compiler::{
    AuditOptions, AuditRule, CollisionKind, CompileError, DriftStatus, audit_sources,
    build_audit_manifest, build_targets, check_outputs_on_disk, check_project, docs_rem_base,
    render_html_catalog, render_html_catalog_with_rem_base, render_multi_context_html_catalog,
    render_multi_context_html_catalog_with_rem_base,
};
use kento_core::{Config, DiagnosticCode, Severity};
use kento_plugin::GeneratedFile;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn rgb(r: f64, g: f64, b: f64) -> Value {
    json!({ "$type": "color", "$value": { "colorSpace": "srgb", "components": [r, g, b] } })
}

static PROJECT_ID: AtomicUsize = AtomicUsize::new(0);

/// A `theme` axis with `light` (default, empty) and `dark`.
struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(label: &str, base: &Value, dark: &Value, targets: &str) -> Self {
        let id = PROJECT_ID.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kento-batch-b-{label}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let resolver = json!({
            "version": "2025.10",
            "name": "batch-b",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": { "theme": { "default": "light", "contexts": {
                "light": [{ "$ref": "light.tokens.json" }],
                "dark": [{ "$ref": "dark.tokens.json" }]
            } } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
        });
        std::fs::write(dir.join("system.resolver.json"), resolver.to_string()).unwrap();
        std::fs::write(dir.join("base.tokens.json"), base.to_string()).unwrap();
        std::fs::write(dir.join("light.tokens.json"), "{}").unwrap();
        std::fs::write(dir.join("dark.tokens.json"), dark.to_string()).unwrap();
        std::fs::write(
            dir.join("kento.toml"),
            format!(
                "[project]\nname = \"batch-b\"\nresolver = \"system.resolver.json\"\n\n[validation]\nstrict = false\n{targets}"
            ),
        )
        .unwrap();
        Self { dir }
    }

    fn loaded(&self) -> (Config, PathBuf, kento_compiler::CheckOutput) {
        let (config, base_dir) = Config::load_or_discover(Some(&self.dir)).expect("load config");
        let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
        assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
        (config, base_dir, check)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The CLI binary, built once for this test process: tests run in parallel, and a second
/// build may replace the binary while the first test is running it.
fn cli() -> PathBuf {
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

/// Runs the CLI and fails, instead of hanging the suite, if it does not finish.
fn run_within(bin: &Path, dir: &Path, args: &[&str], limit: Duration) -> Output {
    let mut child = Command::new(bin)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run kento");
    let started = Instant::now();
    while child.try_wait().expect("wait").is_none() {
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`kento {}` did not finish within {limit:?}", args.join(" "));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("output")
}

// ---------------------------------------------------------------------------------------------
// B1: special files are never opened
// ---------------------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn b1_build_check_reports_a_fifo_output_as_stale_without_reading_it() {
    let project = Project::new(
        "fifo",
        &json!({ "a": { "$type": "number", "$value": 1 } }),
        &json!({}),
        "\n[targets.css]\nplugin = \"css\"\noutput = \"out/tokens.css\"\n",
    );
    let bin = cli();
    let limit = Duration::from_secs(60);
    assert!(
        run_within(&bin, &project.dir, &["build"], limit)
            .status
            .success()
    );
    assert!(
        run_within(&bin, &project.dir, &["build", "--check"], limit)
            .status
            .success()
    );

    // Opening a FIFO for reading blocks until a writer appears; none ever does.
    let output = project.dir.join("out/tokens.css");
    std::fs::remove_file(&output).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(&output)
            .status()
            .unwrap()
            .success()
    );

    let out = run_within(&bin, &project.dir, &["build", "--check"], limit);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "{text}");
    assert!(text.to_lowercase().contains("stale"), "{text}");
    assert!(
        std::fs::symlink_metadata(&output).is_ok_and(|m| !m.is_file()),
        "check mode replaced the FIFO"
    );

    // The library call, for a FIFO and for a directory: stale, and nothing was read.
    let expected = |path: &Path| GeneratedFile {
        path: path.to_path_buf(),
        contents: "x".to_owned(),
    };
    let (send, receive) = std::sync::mpsc::channel();
    let files = [expected(&output), expected(&project.dir.join("out"))];
    std::thread::spawn(move || send.send(check_outputs_on_disk(&files)));
    let report = receive
        .recv_timeout(Duration::from_secs(20))
        .expect("check_outputs_on_disk blocked on a special file");
    assert_eq!(report.files.len(), 2);
    for file in &report.files {
        assert_eq!(file.status, DriftStatus::Stale, "{}", file.path.display());
        assert_eq!(file.actual_bytes, None);
    }
}

// ---------------------------------------------------------------------------------------------
// B3: an audit literal is matched against the value its variable really has
// ---------------------------------------------------------------------------------------------

#[test]
fn b3_audit_pairs_a_name_only_with_a_value_the_stylesheet_declares_for_it() {
    let base = json!({ "a": rgb(0.0, 0.0, 0.0) });
    let dark = json!({ "a": rgb(1.0, 0.0, 0.0) });
    let css = |contexts: bool| {
        format!(
            "\n[targets.css]\nplugin = \"css\"\noutput = \"out/t.css\"\nprefix = \"app\"\ncontexts = {contexts}\n"
        )
    };
    // `(is there an exact suggestion, the suggested variable)` for one literal.
    let audit = |project: &Project, literal: &str| {
        let (config, base_dir, check) = project.loaded();
        let manifest = build_audit_manifest(&config, &check, &base_dir).expect("audit manifest");
        let sources =
            BTreeMap::from([("app.css".to_owned(), format!(".x {{ color: {literal}; }}"))]);
        let options = AuditOptions {
            report_unused: false,
            baseline: None,
        };
        let report = audit_sources(&manifest, &sources, &options);
        let finding = report
            .findings
            .into_iter()
            .find(|f| f.rule == AuditRule::RawColor)
            .unwrap_or_else(|| panic!("{literal} is not reported as a raw color"));
        let exact = finding.suggestion.as_ref().is_some_and(|s| s.exact);
        let reds: Vec<String> = manifest
            .colors
            .iter()
            .filter(|c| c.hex.eq_ignore_ascii_case("#ff0000"))
            .map(|c| c.css_var.clone())
            .collect();
        (exact, finding.suggestion.map(|s| s.css_var), reds)
    };

    // Contexts off: only black `--app-a` is written, so red is no token value at all.
    let off = Project::new("audit-off", &base, &dark, &css(false));
    let build = {
        let (config, base_dir, check) = off.loaded();
        build_targets(&config, &check, &base_dir).expect("builds")
    };
    let sheet = &build.files[0].contents;
    assert!(
        sheet.contains("--app-a: ") && sheet.matches("--app-a").count() == 1,
        "{sheet}"
    );
    let (exact, _, reds) = audit(&off, "#ff0000");
    assert!(!exact, "red matched a variable that is black");
    assert!(reds.is_empty(), "red is paired with {reds:?}");
    let (exact, var, _) = audit(&off, "#000000");
    assert!(exact, "black is the declared value");
    assert_eq!(var.as_deref(), Some("--app-a"));

    // Contexts on: the dark block declares `--app-a` as red, so the match is real.
    let on = Project::new("audit-on", &base, &dark, &css(true));
    let (exact, var, reds) = audit(&on, "#ff0000");
    assert!(exact, "red is declared for dark");
    assert_eq!(var.as_deref(), Some("--app-a"));
    assert_eq!(reds, ["--app-a"]);
}

// ---------------------------------------------------------------------------------------------
// B6: the docs catalog is drawn at the configured root font size
// ---------------------------------------------------------------------------------------------

#[test]
fn b6_kento_docs_and_the_public_renderers_use_the_configured_rem_base() {
    let base = json!({
        "space": { "rem": { "$type": "dimension", "$value": { "value": 2, "unit": "rem" } } }
    });
    let docs_target =
        "\n[targets.docs]\nplugin = \"docs\"\noutput = \"out/index.html\"\nrem_base = 10\n";
    let bin = cli();
    let limit = Duration::from_secs(60);
    let docs = |project: &Project, contexts: &[&str]| {
        let mut args = vec!["docs", "--output", "catalog.html"];
        for context in contexts {
            args.extend(["-c", context]);
        }
        let out = run_within(&bin, &project.dir, &args, limit);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        std::fs::read_to_string(project.dir.join("catalog.html")).unwrap()
    };

    let compact = Project::new("docs-10", &base, &json!({}), docs_target);
    let (config, base_dir, check) = compact.loaded();
    assert!((docs_rem_base(&config) - 10.0).abs() < f64::EPSILON);
    // Both the multi-context catalog (no `-c`) and the single-context one.
    for contexts in [&[][..], &["theme=dark"][..]] {
        let html = docs(&compact, contexts);
        assert!(html.contains("style=\"width:20px\""), "2rem is not 20px");
        assert!(!html.contains("style=\"width:32px\""), "drawn at 16px");
    }
    // `kento docs` draws what the docs target of a build draws.
    let built = build_targets(&config, &check, &base_dir).expect("builds");
    assert!(built.files[0].contents.contains("style=\"width:20px\""));

    // Without a docs target the default stays 16.
    let plain = Project::new("docs-16", &base, &json!({}), "");
    assert!((docs_rem_base(&plain.loaded().0) - 16.0).abs() < f64::EPSILON);
    assert!(docs(&plain, &[]).contains("style=\"width:32px\""));

    // The public renderers: 16 as before, and the given size when asked.
    let none = BTreeMap::new();
    let single = render_html_catalog("p", &check.graph, &check.resolved, &none);
    assert!(single.contains("style=\"width:32px\""));
    let single = render_html_catalog_with_rem_base("p", &check.graph, &check.resolved, &none, 10.0);
    assert!(single.contains("style=\"width:20px\"") && !single.contains("style=\"width:32px\""));
    let snapshots = BTreeMap::from([
        (
            "light".to_owned(),
            (check.graph.clone(), check.resolved.clone()),
        ),
        (
            "dark".to_owned(),
            (check.graph.clone(), check.resolved.clone()),
        ),
    ]);
    let multi = render_multi_context_html_catalog("p", "light", &snapshots);
    assert!(multi.contains("style=\"width:32px\""));
    let multi = render_multi_context_html_catalog_with_rem_base("p", "light", &snapshots, 10.0);
    assert!(multi.contains("style=\"width:20px\"") && !multi.contains("style=\"width:32px\""));
}

// ---------------------------------------------------------------------------------------------
// B8: `DEFAULT.DEFAULT`
// ---------------------------------------------------------------------------------------------

/// The keys under `export const <name> = {...} as const;`.
fn exported(contents: &str, name: &str) -> Value {
    let start = contents
        .find(&format!("export const {name} = "))
        .unwrap_or_else(|| panic!("no export {name}"));
    let body = &contents[start..];
    let open = body.find('{').unwrap();
    let close = body.find("} as const;").unwrap();
    serde_json::from_str(&body[open..=close]).unwrap()
}

#[test]
fn b8_a_root_token_beside_a_default_group_stays_reachable_or_is_a_collision() {
    let targets = "\n[targets.panda]\nplugin = \"panda\"\noutput = \"out/panda.ts\"\ncontexts = true\n\
                   \n[targets.tw]\nplugin = \"tailwind-v3\"\noutput = \"out/tw.ts\"\n";
    let white = rgb(1.0, 1.0, 1.0);
    let black = rgb(0.0, 0.0, 0.0);
    let double = json!({ "color": { "a": { "$root": white, "DEFAULT": { "b": black } } } });

    // Alone, both tokens keep a place and a name. Panda drops every `DEFAULT` segment from a
    // token's name (checked against @pandacss/dev 2.7), so the two are `colors.a` and
    // `colors.a.b`. Tailwind v3 (3.4) serves `bg-a`, `bg-a-DEFAULT-b` and both `theme()` paths.
    let project = Project::new("double", &double, &json!({}), targets);
    let (config, base_dir, check) = project.loaded();
    let build = build_targets(&config, &check, &base_dir).expect("the pair alone builds");
    let file = |suffix: &str| {
        let found = build.files.iter().find(|f| f.path.ends_with(suffix));
        found.unwrap().contents.as_str()
    };
    let nested = json!({ "a": { "DEFAULT": {
        "DEFAULT": { "value": "color(srgb 1 1 1)" },
        "b": { "value": "color(srgb 0 0 0)" }
    } } });
    assert_eq!(exported(file("out/panda.ts"), "tokens")["colors"], nested);
    assert_eq!(
        exported(file("out/tw.ts"), "kentoPreset")["theme"]["extend"]["colors"],
        json!({ "a": { "DEFAULT": {
            "DEFAULT": "color(srgb 1 1 1)", "b": "color(srgb 0 0 0)"
        } } })
    );
    let recorded = |target: &str, path: &str| -> Vec<(String, String)> {
        let records = build.ledger.records().iter();
        records
            .filter(|r| &*r.target == target && r.path.as_str() == path)
            .map(|r| (r.name.clone(), r.access.clone().unwrap_or_default()))
            .collect()
    };
    assert_eq!(
        recorded("panda", "color.a.$root"),
        [
            ("colors.a".to_owned(), String::new()),
            (
                "a.DEFAULT.DEFAULT".to_owned(),
                "token(\"colors.a\")".to_owned()
            )
        ]
    );
    assert_eq!(
        recorded("panda", "color.a.DEFAULT.b"),
        [
            ("colors.a.b".to_owned(), String::new()),
            ("a.DEFAULT.b".to_owned(), "token(\"colors.a.b\")".to_owned())
        ]
    );
    assert_eq!(
        recorded("tw", "color.a.$root"),
        [(
            "a.DEFAULT.DEFAULT".to_owned(),
            "theme(\"colors.a.DEFAULT.DEFAULT\")".to_owned()
        )]
    );

    // With `color.a.b` as well, Panda has one name, `colors.a.b`, for two tokens: one of
    // them can no longer be reached. Tailwind keeps three distinct keys.
    let mut clash = double.clone();
    clash["color"]["a"]["b"] = rgb(0.5, 0.5, 0.5);
    let project = Project::new("double-clash", &clash, &json!({}), targets);
    let (config, base_dir, check) = project.loaded();
    let Err(CompileError::Collisions(report)) = build_targets(&config, &check, &base_dir) else {
        panic!("two tokens behind one Panda name built");
    };
    assert_eq!(report.0.len(), 1, "{report}");
    let found = &report.0[0];
    assert_eq!(found.kind, CollisionKind::Name);
    assert_eq!(
        (found.target.as_str(), found.name.as_str()),
        ("panda", "colors.a.b")
    );
    assert_eq!(found.paths, ["color.a.DEFAULT.b", "color.a.b"]);
    assert!(report.to_string().contains("exclude"), "{report}");

    let tw_only = "\n[targets.tw]\nplugin = \"tailwind-v3\"\noutput = \"out/tw.ts\"\n";
    let project = Project::new("double-tw", &clash, &json!({}), tw_only);
    let (config, base_dir, check) = project.loaded();
    let build = build_targets(&config, &check, &base_dir).expect("tailwind keeps all three");
    assert_eq!(
        exported(&build.files[0].contents, "kentoPreset")["theme"]["extend"]["colors"]["a"],
        json!({
            "b": "color(srgb 0.5 0.5 0.5)",
            "DEFAULT": { "DEFAULT": "color(srgb 1 1 1)", "b": "color(srgb 0 0 0)" }
        })
    );
}

// ---------------------------------------------------------------------------------------------
// B9: the Apple HIG example fails because of its data
// ---------------------------------------------------------------------------------------------

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), dest).unwrap();
        }
    }
}

#[test]
fn b9_apple_hig_aliases_resolve_once_its_resolver_lists_the_typography_set() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/real-world/apple-hig");
    let unresolved = |dir: &Path| {
        let (mut config, base_dir) = Config::load_or_discover(Some(dir)).expect("discover");
        config.validation.strict = false;
        let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check");
        let errors = check.diagnostics.into_iter();
        errors
            .filter(|d| d.code == DiagnosticCode::UnresolvedAlias && d.severity == Severity::Error)
            .count()
    };
    // As vendored: `sets.typography` is defined but `resolutionOrder` never refers to it, so
    // `font.design.default` is not part of any resolution and 11 text styles point at nothing.
    assert_eq!(unresolved(&example), 11);
    let resolver_path = example.join("apple-hig.resolver.json");
    let mut resolver: Value =
        serde_json::from_str(&std::fs::read_to_string(&resolver_path).unwrap()).unwrap();
    assert!(resolver["sets"]["typography"].is_object());
    let order = resolver["resolutionOrder"].as_array_mut().unwrap();
    assert!(
        order
            .iter()
            .all(|entry| entry["$ref"] != "#/sets/typography")
    );

    // The same files with the set listed: the resolver finds every alias.
    let copy = std::env::temp_dir().join(format!("kento-batch-b-hig-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&copy);
    copy_dir(&example, &copy);
    order.insert(0, json!({ "$ref": "#/sets/typography" }));
    std::fs::write(copy.join("apple-hig.resolver.json"), resolver.to_string()).unwrap();
    let after = unresolved(&copy);
    let _ = std::fs::remove_dir_all(&copy);
    assert_eq!(after, 0);
}
