//! Token roles: one classifier decides what a token is for, and every consumer reads it.
//!
//! One matrix of tokens (spellings, false friends, explicit roles, scopes, aliases) is
//! asserted against the classifier and against every role-aware emitter, with `roles` off
//! (the frozen output, substring guesses included) and on.

use kento_compiler::{
    BuildOutput, CompileError, build_audit_manifest, build_targets, check_project,
    import_css_variables, import_figma_variables,
};
use kento_core::{Config, RoleSource, Severity, TokenRole};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn dim(px: f64) -> Value {
    json!({ "$type": "dimension", "$value": { "value": px, "unit": "px" } })
}

fn num(value: f64) -> Value {
    json!({ "$type": "number", "$value": value })
}

fn with_ext(mut token: Value, key: &str, value: &Value) -> Value {
    token["$extensions"] = json!({ key: value });
    token
}

/// `(path, token, role, source)`.
fn matrix() -> Vec<(&'static str, Value, TokenRole, RoleSource)> {
    use RoleSource::{Alias, Explicit, Fallback, Path, Scope, Type};
    use TokenRole::{
        Blur, BorderWidth, Breakpoint, Color, FontSize, LetterSpacing, LineHeight, Opacity, Radius,
        Shadow, Size, Spacing, Unknown, ZIndex,
    };
    let shadow = json!({ "$type": "shadow", "$value": {
        "color": { "colorSpace": "srgb", "components": [0, 0, 0] },
        "offsetX": { "value": 0, "unit": "px" }, "offsetY": { "value": 1, "unit": "px" },
        "blur": { "value": 2, "unit": "px" }, "spread": { "value": 0, "unit": "px" }
    } });
    let color =
        json!({ "$type": "color", "$value": { "colorSpace": "srgb", "components": [0, 0, 1] } });
    vec![
        // Split, camelCase and kebab-case spellings.
        ("font.size.md", dim(16.0), FontSize, Path),
        ("fontSize.lg", dim(20.0), FontSize, Path),
        ("font-size.sm", dim(14.0), FontSize, Path),
        ("font.letterSpacing.tight", dim(1.0), LetterSpacing, Path),
        ("tracking.caps", dim(2.0), LetterSpacing, Path),
        ("blur.frosted", dim(32.0), Blur, Path),
        ("radius.md", dim(8.0), Radius, Path),
        ("breakpoint.md", dim(768.0), Breakpoint, Path),
        ("borderWidth.thin", dim(1.0), BorderWidth, Path),
        ("spacing.md", dim(16.0), Spacing, Path),
        ("lineHeight.body", num(1.5), LineHeight, Path),
        ("opacity.disabled", num(0.4), Opacity, Path),
        ("zIndex.modal", num(1400.0), ZIndex, Path),
        // False friends: substrings are not names.
        ("workspace.md", dim(24.0), Unknown, Fallback),
        ("newsletter.md", dim(12.0), Unknown, Fallback),
        ("blurple.md", dim(4.0), Unknown, Fallback),
        ("size.radiusless", dim(40.0), Size, Path),
        ("heading.misleading", num(3.0), Unknown, Fallback),
        ("alphabet.ratio", num(0.5), Unknown, Fallback),
        // `$type` decides before any path word.
        ("color.spacing", color, Color, Type),
        ("shadow.sm", shadow, Shadow, Type),
        // An explicit role beats a contradicting path.
        (
            "radius.gap",
            with_ext(dim(4.0), "org.kento.role", &json!("spacing")),
            Spacing,
            Explicit,
        ),
        // Imported scopes: one compatible role, or nothing.
        (
            "scoped.caption",
            with_ext(dim(11.0), "org.kento.figmaScopes", &json!(["FONT_SIZE"])),
            FontSize,
            Scope,
        ),
        (
            "scoped.mixed",
            with_ext(
                dim(6.0),
                "org.kento.figmaScopes",
                &json!(["GAP", "CORNER_RADIUS"]),
            ),
            Unknown,
            Fallback,
        ),
        // A whole-token alias takes its target's role unless its own path names one.
        (
            "card.corner-ish",
            json!({ "$type": "dimension", "$value": "{radius.md}" }),
            Radius,
            Alias,
        ),
        (
            "spacing.inherited",
            json!({ "$type": "dimension", "$value": "{radius.md}" }),
            Spacing,
            Path,
        ),
        // The explicit role of a primitive is its own: an alias with a path role keeps that.
        (
            "radius.fromGap",
            json!({ "$type": "dimension", "$value": "{radius.gap}" }),
            Radius,
            Path,
        ),
    ]
}

fn nest(tokens: &[(&str, Value)]) -> Value {
    let mut root = serde_json::Map::new();
    for (path, token) in tokens {
        let mut cur = &mut root;
        let parts: Vec<&str> = path.split('.').collect();
        for part in &parts[..parts.len() - 1] {
            cur = cur
                .entry((*part).to_owned())
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .expect("group");
        }
        cur.insert(parts[parts.len() - 1].to_owned(), token.clone());
    }
    Value::Object(root)
}

static PROJECT_ID: AtomicUsize = AtomicUsize::new(0);

struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(base: &Value, dark: &Value, targets: &str) -> Self {
        Self::with_modes(base, &[("dark", dark)], targets)
    }

    /// A `theme` axis with `light` (the base tokens alone) and one context per entry of
    /// `modes`.
    fn with_modes(base: &Value, modes: &[(&str, &Value)], targets: &str) -> Self {
        let id = PROJECT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("kento-roles-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut contexts = serde_json::Map::new();
        contexts.insert("light".to_owned(), json!([]));
        for (mode, tokens) in modes {
            contexts.insert(
                (*mode).to_owned(),
                json!([{ "$ref": format!("{mode}.tokens.json") }]),
            );
            std::fs::write(dir.join(format!("{mode}.tokens.json")), tokens.to_string()).unwrap();
        }
        let resolver = json!({
            "version": "2025.10", "name": "roles",
            "sets": { "base": { "sources": [{ "$ref": "base.tokens.json" }] } },
            "modifiers": { "theme": { "default": "light", "contexts": contexts } },
            "resolutionOrder": [{ "$ref": "#/sets/base" }, { "$ref": "#/modifiers/theme" }]
        });
        for (name, contents) in [
            (
                "kento.toml",
                format!(
                    "[project]\nname = \"roles\"\nresolver = \"system.resolver.json\"\n{targets}"
                ),
            ),
            ("system.resolver.json", resolver.to_string()),
            ("base.tokens.json", base.to_string()),
        ] {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        Self { dir }
    }

    /// The matrix as a project with every role-aware target, `roles` on or off.
    fn of_matrix(roles: bool, extra: &str) -> Self {
        let tokens: Vec<(&str, Value)> = matrix()
            .into_iter()
            .map(|(path, token, _, _)| (path, token))
            .collect();
        let mut targets = String::new();
        for (plugin, file) in [
            ("panda", "panda.ts"),
            ("unocss", "uno.ts"),
            ("tailwind", "theme.css"),
            ("android-xml", "values/tokens.xml"),
            ("kotlin", "Tokens.kt"),
            ("figma", "figma.json"),
            ("docs", "index.html"),
        ] {
            let _ = write!(
                targets,
                "\n[targets.{plugin}]\nplugin = \"{plugin}\"\noutput = \"out/{plugin}/{file}\"\nroles = {roles}\n{extra}\n"
            );
        }
        Self::new(&nest(&tokens), &json!({}), &targets)
    }

    fn check(&self) -> (Config, PathBuf, kento_compiler::CheckOutput) {
        let (config, base_dir) = Config::load_or_discover(Some(&self.dir)).expect("load config");
        let check = check_project(&config, &base_dir, &BTreeMap::new()).expect("check project");
        (config, base_dir, check)
    }

    fn build(&self) -> Result<BuildOutput, CompileError> {
        let (config, base_dir, check) = self.check();
        assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
        build_targets(&config, &check, &base_dir)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn file<'a>(build: &'a BuildOutput, suffix: &str) -> &'a str {
    build
        .files
        .iter()
        .find(|f| f.path.to_string_lossy().ends_with(suffix))
        .map_or_else(|| panic!("no output ending in {suffix}"), |f| &f.contents)
}

/// The object literal assigned to `export const <name>` in a generated TypeScript module.
fn ts_object(source: &str, name: &str) -> Value {
    let start = source
        .find(&format!("export const {name} = "))
        .unwrap_or_else(|| panic!("no export {name}"));
    let body = &source[start..];
    let open = body.find('{').unwrap();
    let close = body.find("} as const;").expect("object end");
    serde_json::from_str(&body[open..=close]).expect("object literal")
}

#[test]
fn the_classifier_follows_the_matrix() {
    let (_, _, check) = Project::of_matrix(false, "").check();
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
    for (path, _, role, source) in matrix() {
        let tok = check
            .resolved
            .iter()
            .find(|(p, _)| p.as_str() == path)
            .map_or_else(|| panic!("{path} did not resolve"), |(_, tok)| tok);
        assert_eq!((tok.role, tok.role_source), (role, source), "{path}");
    }
}

#[test]
fn panda_buckets_follow_roles_only_when_asked() {
    let category_of = |build: &BuildOutput, key: &str| -> Vec<String> {
        let tokens = ts_object(file(build, "panda.ts"), "tokens");
        tokens
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, group)| group.pointer(key).is_some())
            .map(|(category, _)| category.clone())
            .collect()
    };
    // Frozen: substring guesses, wrong buckets included.
    let off = Project::of_matrix(false, "").build().expect("builds");
    assert_eq!(category_of(&off, "/workspace/md"), ["spacing"]);
    assert_eq!(category_of(&off, "/font/letterSpacing/tight"), ["spacing"]);
    assert_eq!(category_of(&off, "/blur/frosted"), ["sizes"]);
    assert_eq!(category_of(&off, "/size/radiusless"), ["radii"]);

    let on = Project::of_matrix(true, "").build().expect("builds");
    assert_eq!(category_of(&on, "/workspace/md"), ["sizes"]);
    assert_eq!(category_of(&on, "/blurple/md"), ["sizes"]);
    assert_eq!(
        category_of(&on, "/font/letterSpacing/tight"),
        ["letterSpacings"]
    );
    assert_eq!(category_of(&on, "/frosted"), ["blurs"]);
    assert_eq!(category_of(&on, "/radiusless"), ["sizes"]);
    assert_eq!(category_of(&on, "/font/size/md"), ["fontSizes"]);
    assert_eq!(category_of(&on, "/breakpoint/md"), Vec::<String>::new());
    assert_eq!(category_of(&on, "/md"), ["breakpoints", "radii", "spacing"]);
    // Explicit role, scopes and alias target reach the emitter too.
    assert_eq!(category_of(&on, "/radius/gap"), ["spacing"]);
    assert_eq!(category_of(&on, "/scoped/caption"), ["fontSizes"]);
    assert_eq!(category_of(&on, "/card/corner-ish"), ["radii"]);
    assert_eq!(category_of(&on, "/scoped/mixed"), ["sizes"]);
}

#[test]
fn unocss_sections_follow_roles_only_when_asked() {
    let section_of = |build: &BuildOutput, key: &str| -> Vec<String> {
        let theme = ts_object(file(build, "uno.ts"), "kentoUnoTheme");
        theme
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, group)| group.get(key).is_some())
            .map(|(section, _)| section.clone())
            .collect()
    };
    let off = Project::of_matrix(false, "").build().expect("builds");
    assert_eq!(section_of(&off, "font-letterSpacing-tight"), ["spacing"]);
    assert_eq!(section_of(&off, "blur-frosted"), ["spacing"]);
    assert_eq!(section_of(&off, "size-radiusless"), ["borderRadius"]);

    let on = Project::of_matrix(true, "").build().expect("builds");
    assert_eq!(
        section_of(&on, "font-letterSpacing-tight"),
        ["letterSpacing"]
    );
    assert_eq!(section_of(&on, "frosted"), ["blur"]);
    assert_eq!(section_of(&on, "size-radiusless"), ["spacing"]);
    assert_eq!(section_of(&on, "workspace-md"), ["spacing"]);
    assert_eq!(section_of(&on, "borderWidth-thin"), ["lineWidth"]);
    // Number tokens are still not part of the preset (see the README).
    assert_eq!(section_of(&on, "zIndex-modal"), Vec::<String>::new());
}

#[test]
fn tailwind_namespaces_follow_roles_only_when_asked() {
    let names = |build: &BuildOutput| -> Vec<String> {
        file(build, "theme.css")
            .lines()
            .filter_map(|line| line.trim().strip_prefix("--"))
            .filter_map(|line| line.split_once(':'))
            .map(|(name, _)| format!("--{name}"))
            .collect()
    };
    // Frozen, with a prefix: every dimension is "spacing".
    let off = names(
        &Project::of_matrix(false, "prefix = \"ds\"")
            .build()
            .expect("builds"),
    );
    for name in [
        "--spacing-ds-radius-md",
        "--spacing-ds-blur-frosted",
        "--spacing-ds-font-size-md",
        "--spacing-ds-workspace-md",
        "--ds-shadow-sm",
    ] {
        assert!(off.contains(&name.to_owned()), "{name} not in {off:#?}");
    }

    let on = names(
        &Project::of_matrix(true, "prefix = \"ds\"")
            .build()
            .expect("builds"),
    );
    for name in [
        // The prefix sits inside the namespace; one redundant leading group is dropped.
        "--radius-ds-md",
        "--tracking-ds-caps",
        "--shadow-ds-sm",
        "--blur-ds-frosted",
        "--text-ds-md",
        "--text-ds-lg",
        "--leading-ds-body",
        "--breakpoint-ds-md",
        "--spacing-ds-md",
        "--color-ds-spacing",
        // A group that does not spell the role stays.
        "--tracking-ds-font-letterSpacing-tight",
        "--radius-ds-card-corner-ish",
        "--spacing-ds-radius-gap",
        // Generic and unknown dimensions stay neutral.
        "--ds-workspace-md",
        "--ds-newsletter-md",
        "--ds-size-radiusless",
        "--ds-borderWidth-thin",
        "--ds-zIndex-modal",
    ] {
        assert!(on.contains(&name.to_owned()), "{name} not in {on:#?}");
    }

    // Without a prefix the frozen names are unchanged where they were already right.
    let plain = names(&Project::of_matrix(true, "").build().expect("builds"));
    for name in [
        "--spacing-md",
        "--shadow-sm",
        "--color-spacing",
        "--radius-md",
    ] {
        assert!(plain.contains(&name.to_owned()), "{name} not in {plain:#?}");
    }
}

#[test]
fn android_and_kotlin_text_units_follow_roles_only_when_asked() {
    let off = Project::of_matrix(false, "").build().expect("builds");
    let xml = file(&off, "values/tokens.xml");
    // Frozen: `newsletter` contains "letter".
    assert!(
        xml.contains("<dimen name=\"newsletter_md\">12sp</dimen>"),
        "{xml}"
    );
    assert!(xml.contains("<dimen name=\"font_size_md\">16sp</dimen>"));
    assert!(xml.contains("<dimen name=\"scoped_caption\">11dp</dimen>"));
    let kt = file(&off, "Tokens.kt");
    assert!(kt.contains("val fontSizeMd: Dp = 16.dp"), "{kt}");

    let on = Project::of_matrix(true, "").build().expect("builds");
    let xml = file(&on, "values/tokens.xml");
    assert!(
        xml.contains("<dimen name=\"newsletter_md\">12dp</dimen>"),
        "{xml}"
    );
    assert!(xml.contains("<dimen name=\"font_size_md\">16sp</dimen>"));
    assert!(xml.contains("<dimen name=\"tracking_caps\">2sp</dimen>"));
    assert!(xml.contains("<dimen name=\"scoped_caption\">11sp</dimen>"));
    assert!(xml.contains("<dimen name=\"radius_md\">8dp</dimen>"));
    let kt = file(&on, "Tokens.kt");
    // Font sizes are text units, as in Android XML; layout dimensions stay Dp.
    assert!(kt.contains("val fontSizeMd: TextUnit = 16.sp"), "{kt}");
    assert!(kt.contains("val scopedCaption: TextUnit = 11.sp"), "{kt}");
    assert!(kt.contains("val radiusMd: Dp = 8.dp"), "{kt}");
    assert!(kt.contains("val newsletterMd: Dp = 12.dp"), "{kt}");
}

#[test]
fn figma_scopes_follow_roles_only_when_asked() {
    let scopes = |build: &BuildOutput, name: &str| -> Value {
        let payload: Value = serde_json::from_str(file(build, "figma.json")).unwrap();
        payload["meta"]["variables"]
            .as_object()
            .unwrap()
            .values()
            .find(|v| v["name"] == json!(name))
            .map_or_else(|| panic!("no variable {name}"), |v| v["scopes"].clone())
    };
    let off = Project::of_matrix(false, "").build().expect("builds");
    for name in [
        "radius/md",
        "font/size/md",
        "workspace/md",
        "scoped/caption",
    ] {
        assert_eq!(
            scopes(&off, name),
            json!(["GAP", "WIDTH_HEIGHT", "CORNER_RADIUS"]),
            "{name}"
        );
    }

    let on = Project::of_matrix(true, "").build().expect("builds");
    assert_eq!(scopes(&on, "radius/md"), json!(["CORNER_RADIUS"]));
    assert_eq!(scopes(&on, "font/size/md"), json!(["FONT_SIZE"]));
    assert_eq!(scopes(&on, "spacing/md"), json!(["GAP"]));
    assert_eq!(scopes(&on, "blur/frosted"), json!(["EFFECT_FLOAT"]));
    assert_eq!(scopes(&on, "opacity/disabled"), json!(["OPACITY"]));
    assert_eq!(scopes(&on, "workspace/md"), json!(["ALL_SCOPES"]));
    // Imported scopes that fit the type are written back as they were, ambiguous or not.
    assert_eq!(scopes(&on, "scoped/caption"), json!(["FONT_SIZE"]));
    assert_eq!(scopes(&on, "scoped/mixed"), json!(["GAP", "CORNER_RADIUS"]));
    assert_eq!(
        scopes(&on, "color/spacing"),
        json!(["ALL_FILLS", "STROKE_COLOR"])
    );
}

#[test]
fn docs_and_audit_read_roles_without_opting_in() {
    let project = Project::of_matrix(false, "");
    let build = project.build().expect("builds");
    let html = file(&build, "index.html");
    let start = html.find("{\"defaultContext\"").expect("catalog payload");
    let end = html[start..].find("</script>").unwrap() + start;
    let payload: Value = serde_json::from_str(&html[start..end].replace("<\\/", "</")).unwrap();
    let shown = payload["defaultContext"].as_str().expect("default context");
    // The catalog draws each token by its role: the inspector preview shows which.
    let kind = |path: &str| -> &str {
        let id = payload["contexts"][shown][path]["preview"]
            .as_u64()
            .unwrap_or_else(|| panic!("{path} has a preview"));
        let open = format!("<template id=\"pv-{id}\">");
        let body = &html[html.find(&open).expect("preview template") + open.len()..];
        let body = &body[..body.find("</template>").expect("template end")];
        [
            ("blur-stage-lg", "blur"),
            ("radius-preview-lg", "radius"),
            ("fs-sample", "fontSize"),
            ("dim-bar-lg", "dimension"),
            ("z-list", "zIndex"),
            ("num-hero", "number"),
        ]
        .into_iter()
        .find(|(class, _)| body.contains(class))
        .map_or_else(|| panic!("{path}: {body}"), |(_, kind)| kind)
    };
    assert_eq!(kind("blur.frosted"), "blur");
    assert_eq!(kind("blurple.md"), "dimension");
    assert_eq!(kind("workspace.md"), "dimension");
    assert_eq!(kind("font.size.md"), "fontSize");
    assert_eq!(kind("radius.gap"), "dimension");
    assert_eq!(kind("scoped.caption"), "fontSize");
    assert_eq!(kind("card.corner-ish"), "radius");
    assert_eq!(kind("heading.misleading"), "number");
    assert_eq!(kind("zIndex.modal"), "zIndex");

    let (config, base_dir, check) = project.check();
    let manifest = build_audit_manifest(&config, &check, &base_dir).expect("audit manifest");
    let mut sizes: Vec<&str> = manifest
        .font_sizes
        .iter()
        .map(|e| e.path.as_str())
        .collect();
    sizes.sort_unstable();
    assert_eq!(
        sizes,
        [
            "font-size.sm",
            "font.size.md",
            "fontSize.lg",
            "scoped.caption"
        ]
    );
    let z: Vec<&str> = manifest.z_indices.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(z, ["zIndex.modal"]);
}

#[test]
fn a_build_that_leaves_roles_off_says_what_opting_in_would_change() {
    let off = Project::of_matrix(false, "").build().expect("builds");
    for target in [
        "panda",
        "unocss",
        "tailwind",
        "android-xml",
        "kotlin",
        "figma",
    ] {
        let note = off
            .notes
            .iter()
            .find(|note| note.contains(&format!("target '{target}'")))
            .unwrap_or_else(|| panic!("no note for {target}: {:#?}", off.notes));
        assert!(note.contains("roles = true"), "{note}");
        let count: usize = note
            .split_whitespace()
            .find_map(|word| word.parse().ok())
            .unwrap_or_else(|| panic!("no count in {note}"));
        assert!(count > 0, "{note}");
    }
    assert!(!off.notes.iter().any(|note| note.contains("'docs'")));
    // Android: `newsletter.md` stops being `sp`; `tracking.caps` and `scoped.caption` become it.
    let android = off
        .notes
        .iter()
        .find(|n| n.contains("'android-xml'"))
        .unwrap();
    assert!(android.contains(": 3 token(s)"), "{android}");

    let on = Project::of_matrix(true, "").build().expect("builds");
    assert!(on.notes.is_empty(), "{:#?}", on.notes);
}

#[test]
fn an_incompatible_explicit_role_is_a_diagnostic() {
    let bad = nest(&[
        (
            "radius.md",
            with_ext(dim(8.0), "org.kento.role", &json!("opacity")),
        ),
        (
            "spacing.md",
            with_ext(dim(8.0), "org.kento.role", &json!("Spacing")),
        ),
    ]);
    // Like a value that does not fit its `$type`: an error under strict validation, a
    // warning otherwise.
    for (validation, severity) in [
        ("", Severity::Warning),
        ("\n[validation]\nstrict = true\n", Severity::Error),
    ] {
        let (_, _, check) = Project::new(&bad, &json!({}), validation).check();
        let found: Vec<String> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .map(ToString::to_string)
            .collect();
        assert_eq!(found.len(), 2, "{found:#?}");
        assert!(
            found.iter().any(|e| e.contains("radius.md")
                && e.contains("\"opacity\"")
                && e.contains("dimension")),
            "{found:#?}"
        );
        assert!(
            found
                .iter()
                .any(|e| e.contains("spacing.md") && e.contains("not a token role")),
            "{found:#?}"
        );
    }
}

#[test]
fn a_role_that_differs_between_modes_fails_role_aware_targets() {
    // `x` is a radius in light and a spacing in dark, through its alias target.
    let base = nest(&[
        ("radius.md", dim(8.0)),
        ("spacing.md", dim(16.0)),
        (
            "x",
            json!({ "$type": "dimension", "$value": "{radius.md}" }),
        ),
    ]);
    let dark = nest(&[(
        "x",
        json!({ "$type": "dimension", "$value": "{spacing.md}" }),
    )]);
    let target = |roles: bool| {
        format!(
            "\n[targets.tw]\nplugin = \"tailwind\"\noutput = \"out/theme.css\"\ncontexts = true\nroles = {roles}\n"
        )
    };
    match Project::new(&base, &dark, &target(true)).build() {
        Err(CompileError::RoleConflicts(report)) => {
            assert_eq!(report.0.len(), 1, "{report}");
            let text = report.to_string();
            for needle in [
                "token 'x'",
                "radius",
                "spacing",
                "theme=dark",
                "target 'tw'",
                "no files were written",
                "org.kento.role",
            ] {
                assert!(text.contains(needle), "{text} lacks {needle}");
            }
        }
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("one token under two Tailwind names built"),
    }
    // Frozen output never looked at roles, so it keeps building.
    Project::new(&base, &dark, &target(false))
        .build()
        .expect("roles off");
    // An explicit role on the token settles it.
    let settled = nest(&[
        ("radius.md", dim(8.0)),
        ("spacing.md", dim(16.0)),
        (
            "x",
            json!({ "$type": "dimension", "$value": "{radius.md}",
                    "$extensions": { "org.kento.role": "radius" } }),
        ),
    ]);
    let dark = nest(&[(
        "x",
        json!({ "$type": "dimension", "$value": "{spacing.md}",
                "$extensions": { "org.kento.role": "radius" } }),
    )]);
    Project::new(&settled, &dark, &target(true))
        .build()
        .expect("explicit role agrees in every mode");
}

#[test]
fn imports_classify_names_as_before_and_keep_figma_scopes() {
    let css = ":root {\n  --font-weight-bold: 700;\n  --fontWeight-light: 300;\n  \
               --lightweight-panel: 400;\n  --z-index-modal: 0;\n  --dozindex-a: 0;\n  \
               --opacity-none: 0;\n}\n";
    let imported = import_css_variables(css).expect("import css");
    let all: String = imported.files.values().cloned().collect();
    let tokens: Value = imported
        .files
        .iter()
        .find(|(path, _)| path.to_string_lossy().ends_with(".tokens.json"))
        .map_or_else(
            || panic!("no token file in {all}"),
            |(_, body)| serde_json::from_str(body).unwrap(),
        );
    let type_of = |pointer: &str| -> Value {
        tokens.pointer(pointer).map_or_else(
            || panic!("no {pointer} in {tokens}"),
            |t| t["$type"].clone(),
        )
    };
    assert_eq!(type_of("/font/weight/bold"), json!("fontWeight"));
    assert_eq!(type_of("/fontWeight/light"), json!("fontWeight"));
    // Import classification is unchanged, substring matches included.
    assert_eq!(type_of("/lightweight/panel"), json!("fontWeight"));
    assert_eq!(type_of("/z/index/modal"), json!("number"));
    assert_eq!(type_of("/dozindex/a"), json!("dimension"));
    assert_eq!(type_of("/opacity/none"), json!("number"));

    let figma = json!({ "meta": {
        "variableCollections": { "c": {
            "id": "c", "name": "Tokens", "defaultModeId": "m",
            "modes": [{ "modeId": "m", "name": "Default" }], "variableIds": ["a", "b", "c"]
        } },
        "variables": {
            "a": { "id": "a", "name": "type/caption", "variableCollectionId": "c",
                   "resolvedType": "FLOAT", "scopes": ["FONT_SIZE", "LINE_HEIGHT"],
                   "valuesByMode": { "m": 11 } },
            "b": { "id": "b", "name": "resize/handle", "variableCollectionId": "c",
                   "resolvedType": "FLOAT", "scopes": [], "valuesByMode": { "m": 3 } },
            "c": { "id": "c", "name": "iconSize/md", "variableCollectionId": "c",
                   "resolvedType": "FLOAT", "scopes": [], "valuesByMode": { "m": 24 } }
        }
    } });
    let imported = import_figma_variables(&figma.to_string()).expect("import figma");
    let all: String = imported.files.values().cloned().collect();
    assert!(
        all.contains("\"org.kento.figmaScopes\""),
        "scopes dropped: {all}"
    );
    assert!(all.contains("\"FONT_SIZE\"") && all.contains("\"LINE_HEIGHT\""));
    let find = |name: &str| -> Value {
        imported
            .files
            .values()
            .filter_map(|body| serde_json::from_str::<Value>(body).ok())
            .find_map(|doc| doc.pointer(name).cloned())
            .unwrap_or_else(|| panic!("no {name} in {all}"))
    };
    assert_eq!(find("/type/caption")["$type"], json!("dimension"));
    // Unchanged: the name fallback still reads `resize` as a size.
    assert_eq!(find("/resize/handle")["$type"], json!("dimension"));
    assert_eq!(find("/iconSize/md")["$type"], json!("dimension"));
}

fn one_target(id: &str, plugin: &str, file: &str, roles: bool, extra: &str) -> String {
    format!(
        "\n[targets.{id}]\nplugin = \"{plugin}\"\noutput = \"out/{file}\"\ncontexts = true\nroles = {roles}\n{extra}\n"
    )
}

fn explicit(token: Value, role: &str) -> Value {
    with_ext(token, "org.kento.role", &json!(role))
}

fn conflicts(project: &Project) -> Vec<kento_compiler::RoleConflict> {
    match project.build() {
        Err(CompileError::RoleConflicts(report)) => report.0,
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("built"),
    }
}

#[test]
fn a_role_or_type_is_checked_across_every_mode_a_target_writes() {
    // `x` is not in the baseline at all: a font size in dark, a radius in dim.
    let base = nest(&[("n", num(1.0))]);
    let dark = nest(&[("x", explicit(dim(10.0), "fontSize"))]);
    let dim_mode = nest(&[("x", explicit(dim(12.0), "radius"))]);
    let modes = [("dark", &dark), ("dim", &dim_mode)];
    for (plugin, file) in [("tailwind", "theme.css"), ("figma", "figma.json")] {
        let on = one_target("t", plugin, file, true, "");
        let found = conflicts(&Project::with_modes(&base, &modes, &on));
        assert_eq!(found.len(), 1, "{plugin}: {found:#?}");
        assert_eq!(found[0].path, "x", "{plugin}");
        assert!(found[0].baseline.1.starts_with("fontSize"), "{found:#?}");
        assert!(found[0].other.1.starts_with("radius"), "{found:#?}");
        assert!(found[0].baseline.0.contains("dark"), "{found:#?}");
        assert!(found[0].other.0.contains("dim"), "{found:#?}");
        // The check is part of the opt-in.
        let off = one_target("t", plugin, file, false, "");
        Project::with_modes(&base, &modes, &off)
            .build()
            .unwrap_or_else(|err| panic!("{plugin} with roles off: {err}"));
    }

    // One role, two types: Kotlin would declare `TextUnit` and assign a `Float`.
    let base = nest(&[("lineHeight.body", dim(24.0))]);
    let dark = nest(&[("lineHeight.body", num(1.5))]);
    let found = conflicts(&Project::new(
        &base,
        &dark,
        &one_target("kt", "kotlin", "Tokens.kt", true, ""),
    ));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].baseline.1, "lineHeight (dimension)");
    assert_eq!(found[0].other.1, "lineHeight (number)");
    // A font size that turns into a plain number loses its role as well.
    let base = nest(&[("x", explicit(dim(16.0), "fontSize"))]);
    let dark = nest(&[("x", num(2.0))]);
    let found = conflicts(&Project::new(
        &base,
        &dark,
        &one_target("kt", "kotlin", "Tokens.kt", true, ""),
    ));
    assert_eq!(found[0].other.1, "unknown (number)", "{found:#?}");
    // No role anywhere: `val x: Dp` must not be assigned `2f`. The type alone decides, and
    // the remedy is the type, not a role.
    let base = nest(&[("x", dim(8.0))]);
    let project = |roles: bool| {
        Project::new(
            &base,
            &dark,
            &one_target("kt", "kotlin", "Tokens.kt", roles, ""),
        )
    };
    let report = match project(true).build() {
        Err(CompileError::RoleConflicts(report)) => report,
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("Dp declared, Float assigned"),
    };
    assert_eq!(report.0[0].baseline.1, "unknown (dimension)");
    assert_eq!(report.0[0].other.1, "unknown (number)");
    assert!(report.0[0].type_differs);
    let text = report.to_string();
    assert!(text.contains("same $type in every mode"), "{text}");
    assert!(!text.contains("org.kento.role"), "{text}");
    // Unchanged with roles off.
    let kt = project(false).build().expect("roles off");
    assert!(file(&kt, "Tokens.kt").contains("x = 2f"));
}

#[test]
fn a_token_a_target_never_writes_cannot_conflict() {
    // UnoCSS writes neither numbers nor other modes.
    let base = nest(&[
        ("spacing.md", dim(8.0)),
        ("x", explicit(num(10.0), "zIndex")),
    ]);
    let dark = nest(&[("x", explicit(num(1.5), "lineHeight"))]);
    Project::new(
        &base,
        &dark,
        &one_target("uno", "unocss", "uno.ts", true, ""),
    )
    .build()
    .expect("UnoCSS emits no number and no dark mode");
}

#[test]
fn panda_checks_the_overrides_it_writes_under_the_baseline_key() {
    let panda = one_target("panda", "panda", "panda.ts", true, "");
    // A dark value written under the baseline's key must be the same kind of thing.
    let base = nest(&[("x", explicit(dim(8.0), "fontSize"))]);
    for (dark, other, type_differs) in [
        (explicit(dim(12.0), "radius"), "radius (dimension)", false),
        (num(2.0), "unknown (number)", true),
    ] {
        let found = conflicts(&Project::new(&base, &nest(&[("x", dark)]), &panda));
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].baseline.1, "fontSize (dimension)");
        assert_eq!(found[0].other, ("dark".to_owned(), other.to_owned()));
        assert_eq!(found[0].type_differs, type_differs);
    }
    // The same through an alias: a radius in light, a spacing in dark.
    let base = nest(&[
        ("radius.md", dim(8.0)),
        ("spacing.md", dim(16.0)),
        ("spacing.sm", dim(8.0)),
        (
            "x",
            json!({ "$type": "dimension", "$value": "{radius.md}" }),
        ),
    ]);
    let dark_alias =
        |target: &str| nest(&[("x", json!({ "$type": "dimension", "$value": target }))]);
    let found = conflicts(&Project::new(&base, &dark_alias("{spacing.md}"), &panda));
    assert_eq!(found[0].other.1, "spacing (dimension)", "{found:#?}");
    // A dark token whose value equals the baseline's is omitted, so there is nothing
    // written under the key that could disagree.
    let build = Project::new(&base, &dark_alias("{spacing.sm}"), &panda)
        .build()
        .expect("the dark value is not written");
    let tokens = ts_object(file(&build, "panda.ts"), "tokens");
    assert_eq!(
        tokens.pointer("/radii/x/value"),
        Some(&json!("8px")),
        "{tokens}"
    );
    // With roles off nothing is checked.
    let off = one_target("panda", "panda", "panda.ts", false, "");
    Project::new(&base, &dark_alias("{spacing.md}"), &off)
        .build()
        .expect("roles off");
}

#[test]
fn the_note_counts_tokens_written_only_for_other_modes() {
    let base = nest(&[("n", num(1.0))]);
    let dark = nest(&[("x", explicit(dim(10.0), "fontSize"))]);
    let mut targets = String::new();
    for (plugin, file) in [
        ("tailwind", "theme.css"),
        ("android-xml", "values/tokens.xml"),
        ("figma", "figma.json"),
    ] {
        targets.push_str(&one_target(plugin, plugin, file, false, ""));
    }
    let build = Project::new(&base, &dark, &targets)
        .build()
        .expect("builds");
    for plugin in ["tailwind", "android-xml", "figma"] {
        let note = build
            .notes
            .iter()
            .find(|note| note.contains(&format!("target '{plugin}'")))
            .unwrap_or_else(|| panic!("no note for {plugin}: {:#?}", build.notes));
        assert!(note.contains(": 1 token(s)"), "{note}");
    }
    // A token written in several modes is still one token.
    let base = nest(&[("x", explicit(dim(10.0), "fontSize"))]);
    let dark = nest(&[("x", explicit(dim(12.0), "fontSize"))]);
    let build = Project::new(&base, &dark, &targets)
        .build()
        .expect("builds");
    assert_eq!(build.notes.len(), 3, "{:#?}", build.notes);
    for note in &build.notes {
        assert!(note.contains(": 1 token(s)"), "{note}");
    }
}

#[test]
fn a_figma_alias_exports_its_own_role_not_its_targets_scopes() {
    let tokens = nest(&[
        (
            "base.unit",
            with_ext(dim(4.0), "org.kento.figmaScopes", &json!(["GAP"])),
        ),
        (
            "radius.sm",
            json!({ "$type": "dimension", "$value": "{base.unit}" }),
        ),
        (
            "caption",
            json!({ "$type": "dimension", "$value": "{base.unit}",
                    "$extensions": { "org.kento.role": "fontSize" } }),
        ),
        // Its own array, kept as it is; an explicit role on the token overrides one.
        (
            "own",
            json!({ "$type": "dimension", "$value": "{base.unit}",
                    "$extensions": { "org.kento.figmaScopes": ["WIDTH_HEIGHT", "GAP"] } }),
        ),
        (
            "settled",
            json!({ "$type": "dimension", "$value": { "value": 2, "unit": "px" },
                    "$extensions": { "org.kento.figmaScopes": ["GAP"],
                                     "org.kento.role": "borderWidth" } }),
        ),
    ]);
    let targets = "\n[targets.figma]\nplugin = \"figma\"\noutput = \"out/figma.json\"\nroles = true\n\
                   \n[targets.tw]\nplugin = \"tailwind\"\noutput = \"out/theme.css\"\nroles = true\n";
    let project = Project::new(&tokens, &json!({}), targets);
    // Unrelated consumers still see the alias target's extensions merged in.
    let (_, _, check) = project.check();
    let radius = check
        .resolved
        .iter()
        .find(|(path, _)| path.as_str() == "radius.sm")
        .map(|(_, tok)| tok)
        .unwrap();
    assert!(radius.extensions.contains_key("org.kento.figmaScopes"));
    let build = project.build().expect("builds");
    let payload: Value = serde_json::from_str(file(&build, "figma.json")).unwrap();
    let scopes = |name: &str| -> Value {
        payload["meta"]["variables"]
            .as_object()
            .unwrap()
            .values()
            .find(|v| v["name"] == json!(name))
            .map_or_else(|| panic!("no variable {name}"), |v| v["scopes"].clone())
    };
    assert_eq!(scopes("base/unit"), json!(["GAP"]));
    assert_eq!(scopes("radius/sm"), json!(["CORNER_RADIUS"]));
    assert_eq!(scopes("caption"), json!(["FONT_SIZE"]));
    assert_eq!(scopes("own"), json!(["WIDTH_HEIGHT", "GAP"]));
    assert_eq!(scopes("settled"), json!(["STROKE_FLOAT"]));
    let css = file(&build, "theme.css");
    assert!(
        css.contains("--radius-sm:") && css.contains("--text-caption:"),
        "{css}"
    );
}

#[test]
fn panda_lookups_shared_by_tokens_and_semantic_tokens_collide() {
    // Both are `token("letterSpacings.sm")`: one static, one with a dark value.
    let base = nest(&[("letter-spacing.sm", dim(10.0)), ("tracking.sm", dim(8.0))]);
    let dark = nest(&[("tracking.sm", dim(9.0))]);
    let project = |roles: bool| {
        Project::new(
            &base,
            &dark,
            &one_target("panda", "panda", "panda.ts", roles, ""),
        )
    };
    match project(true).build() {
        Err(CompileError::Collisions(report)) => {
            let text = report.to_string();
            for needle in ["letterSpacings.sm", "letter-spacing.sm", "tracking.sm"] {
                assert!(text.contains(needle), "{text} lacks {needle}");
            }
        }
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("two tokens behind one token() lookup built"),
    }
    // Frozen placement keeps them apart.
    project(false).build().expect("roles off");
    // A leaf written as DEFAULT keeps the lookup of its group, in either export.
    let base = nest(&[("tracking.sm", dim(8.0)), ("spacing.md", dim(4.0))]);
    project_of(&base, &dark).build().expect("no collision");
}

fn project_of(base: &Value, dark: &Value) -> Project {
    Project::new(
        base,
        dark,
        &one_target("panda", "panda", "panda.ts", true, ""),
    )
}

#[test]
fn tailwind_slugs_a_dotted_prefix_inside_the_role_namespace() {
    let tokens = nest(&[
        ("radius.md", dim(8.0)),
        ("cornerRadius.lg", dim(12.0)),
        ("size.md", dim(40.0)),
        ("workspace.md", dim(24.0)),
        (
            "card.radius",
            json!({ "$type": "dimension", "$value": "{radius.md}" }),
        ),
    ]);
    let target = |roles: bool| {
        format!(
            "\n[targets.tw]\nplugin = \"tailwind\"\noutput = \"out/theme.css\"\nprefix = \"brand.ds\"\npreserve_references = true\nroles = {roles}\n"
        )
    };
    let on = Project::new(&tokens, &json!({}), &target(true))
        .build()
        .expect("builds");
    let css = file(&on, "theme.css");
    for needle in [
        "--radius-brand-ds-md: 8px",
        "--radius-brand-ds-lg: 12px",
        "--brand-ds-size-md: 40px",
        "--brand-ds-workspace-md: 24px",
        "--radius-brand-ds-card-radius: var(--radius-brand-ds-md)",
    ] {
        assert!(css.contains(needle), "{css} lacks {needle}");
    }
    assert!(!css.contains("brand.ds"), "{css}");
    let off = Project::new(&tokens, &json!({}), &target(false))
        .build()
        .expect("builds");
    assert!(!file(&off, "theme.css").contains("brand.ds"));
    // The slugged spelling is the one checked for collisions.
    let clash = nest(&[("radius.md", dim(8.0)), ("radii.md", dim(9.0))]);
    assert!(matches!(
        Project::new(&clash, &json!({}), &target(true)).build(),
        Err(CompileError::Collisions(_))
    ));
}

#[test]
fn figma_scopes_round_trip_through_import_resolve_and_export() {
    let variable = |name: &str, scopes: Option<Value>, value: f64| {
        let mut var = json!({ "id": name, "name": name, "variableCollectionId": "c",
                              "resolvedType": "FLOAT", "valuesByMode": { "m": value } });
        if let Some(scopes) = scopes {
            var["scopes"] = scopes;
        }
        (name.to_owned(), var)
    };
    let variables: serde_json::Map<String, Value> = [
        variable("soft", Some(json!(["EFFECT_FLOAT"])), 8.0),
        variable("indent", Some(json!(["PARAGRAPH_INDENT"])), 12.0),
        variable("hidden", Some(json!([])), 3.0),
        variable("free", None, 5.0),
        variable("gutter", Some(json!(["GAP"])), 16.0),
        variable("caption", Some(json!(["FONT_SIZE", "LINE_HEIGHT"])), 11.0),
    ]
    .into_iter()
    .collect();
    let ids: Vec<&String> = variables.keys().collect();
    let figma = json!({ "meta": {
        "variableCollections": { "c": {
            "id": "c", "name": "Tokens", "defaultModeId": "m",
            "modes": [{ "modeId": "m", "name": "Default" }], "variableIds": ids
        } },
        "variables": variables
    } });
    let imported = import_figma_variables(&figma.to_string()).expect("import figma");
    let tokens = imported
        .files
        .values()
        .filter_map(|body| serde_json::from_str::<Value>(body).ok())
        .find(|doc| doc.pointer("/soft/$value").is_some())
        .expect("imported token file");
    // The import policy is unchanged: only the scopes that always meant a length make a
    // dimension, so these two stay numbers and carry their scopes along.
    assert_eq!(tokens["soft"]["$type"], json!("number"));
    assert_eq!(tokens["indent"]["$type"], json!("number"));
    assert_eq!(tokens["gutter"]["$type"], json!("dimension"));
    // Present-but-empty is not absent.
    assert_eq!(
        tokens["hidden"]["$extensions"]["org.kento.figmaScopes"],
        json!([])
    );
    assert!(tokens["free"].get("$extensions").is_none(), "{tokens}");

    let target =
        "\n[targets.figma]\nplugin = \"figma\"\noutput = \"out/figma.json\"\nroles = true\n";
    let project = Project::new(&tokens, &json!({}), target);
    let (_, _, check) = project.check();
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
    assert!(
        !check
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Warning),
        "{:?}",
        check.diagnostics
    );
    let build = project.build().expect("builds");
    let payload: Value = serde_json::from_str(file(&build, "figma.json")).unwrap();
    let scopes = |name: &str| -> Value {
        payload["meta"]["variables"]
            .as_object()
            .unwrap()
            .values()
            .find(|v| v["name"] == json!(name))
            .map_or_else(|| panic!("no variable {name}"), |v| v["scopes"].clone())
    };
    assert_eq!(scopes("soft"), json!(["EFFECT_FLOAT"]));
    assert_eq!(scopes("indent"), json!(["PARAGRAPH_INDENT"]));
    assert_eq!(scopes("hidden"), json!([]));
    assert_eq!(scopes("gutter"), json!(["GAP"]));
    assert_eq!(scopes("caption"), json!(["FONT_SIZE", "LINE_HEIGHT"]));
    // Nothing was imported for it, so its (unknown) role decides.
    assert_eq!(scopes("free"), json!(["ALL_SCOPES"]));
}

const CSS_VALUES: &[&str] = &[
    "0",
    "1",
    "0.5",
    "400",
    "600",
    "700",
    "1400",
    "16px",
    "1.5rem",
    "bold",
    "\"Inter\", sans-serif",
    "Inter, system-ui, sans-serif",
    "#ff0000",
    "200ms",
];
/// `(property, HEAD's type for each of CSS_VALUES)`.
const CSS_AT_HEAD: &[(&str, &str)] = &[
    ("--font-weight-bold", "nwnwwwndd---cu"),
    ("--font-weight600", "nwnwwwndd---cu"),
    ("--font-weight-600", "nwnwwwndd---cu"),
    ("--font_weight_bold", "nwnwwwndd---cu"),
    ("--fontWeight-bold", "nwnwwwndd---cu"),
    ("--fontweight-bold", "nwnwwwndd---cu"),
    ("--fontweights-bold", "nwnwwwndd---cu"),
    ("--FONT-WEIGHT-BOLD", "nwnwwwndd---cu"),
    ("--weight-regular", "nwnwwwndd---cu"),
    ("--weights-bold", "nwnwwwndd---cu"),
    ("--typography-weight-700", "nwnwwwndd---cu"),
    ("--text-weight-strong", "nwnwwwndd---cu"),
    ("--strokeweight", "nwnwwwndd---cu"),
    ("--iconweight", "nwnwwwndd---cu"),
    ("--lineWeight-thin", "nwnwwwndd---cu"),
    ("--opacity-50", "nnnnnnndd---cu"),
    ("--opacity50", "nnnnnnndd---cu"),
    ("--opacity-disabled", "nnnnnnndd---cu"),
    ("--overlay-opacity", "nnnnnnndd---cu"),
    ("--fillOpacity", "nnnnnnndd---cu"),
    ("--fillopacity", "nnnnnnndd---cu"),
    ("--buttonopacity", "nnnnnnndd---cu"),
    ("--o-pacity", "dnnnnnndd---cu"),
    ("--opacities-low", "dnnnnnndd---cu"),
    ("--alpha-low", "dnnnnnndd---cu"),
    ("--z-index-modal", "nnnnnnndd---cu"),
    ("--z_index_modal", "nnnnnnndd---cu"),
    ("--zIndex-x", "dnnnnnndd---cu"),
    ("--zindex-x", "dnnnnnndd---cu"),
    ("--layer-z-index", "nnnnnnndd---cu"),
    ("--font-family-base", "dnnnnnnddfffcu"),
    ("--font_family_base", "dnnnnnnddfffcu"),
    ("--fontFamily-base", "dnnnnnndd---cu"),
    ("--fontfamily-base", "dnnnnnndd---cu"),
    ("--font-stack-mono", "dnnnnnnddfffcu"),
    ("--spacing-0", "dnnnnnndd---cu"),
    ("--size-0", "dnnnnnndd---cu"),
    ("--line-height-tight", "dnnnnnndd---cu"),
    ("--color-brand", "dnnnnnndd---cu"),
    ("--ratio-golden", "dnnnnnndd---cu"),
    ("--lightweight", "nwnwwwndd---cu"),
    ("--lightweight-panel", "nwnwwwndd---cu"),
    ("--heavyweights", "nwnwwwndd---cu"),
    ("--weighted-average", "nwnwwwndd---cu"),
];
/// `(variable name, HEAD's type for each of FIGMA_SCOPES)`.
const FIGMA_AT_HEAD: &[(&str, &str)] = &[
    ("fontsize/sm", "dddddd"),
    ("fontsizes/sm", "dddddd"),
    ("fontSize/sm", "dddddd"),
    ("font-size/sm", "dddddd"),
    ("font size/sm", "dddddd"),
    ("FontSize/SM", "dddddd"),
    ("letterspacing/tight", "dddddd"),
    ("letterSpacing/tight", "dddddd"),
    ("spacing2", "dddddd"),
    ("spacing/2", "dddddd"),
    ("Spacing/LG", "dddddd"),
    ("radius4", "dddddd"),
    ("radius/sm", "dddddd"),
    ("borderRadius/md", "dddddd"),
    ("cornerradius/md", "dddddd"),
    ("radii/md", "nnnndd"),
    ("size/md", "dddddd"),
    ("sizes/md", "dddddd"),
    ("SIZE_LG", "dddddd"),
    ("s-ize", "nnnndd"),
    ("iconSize/md", "dddddd"),
    ("iconsize/md", "dddddd"),
    ("buttonsize/md", "dddddd"),
    ("padding/x", "dddddd"),
    ("paddingX", "dddddd"),
    ("paddings/x", "dddddd"),
    ("width/full", "dddddd"),
    ("maxwidth/page", "dddddd"),
    ("max-width/page", "dddddd"),
    ("borderWidth/thin", "dddddd"),
    ("borderwidths/thin", "dddddd"),
    ("strokewidth/1", "dddddd"),
    ("gap/sm", "dddddd"),
    ("gaps/sm", "dddddd"),
    ("rowGap/sm", "dddddd"),
    ("rowgap/sm", "dddddd"),
    ("gridgap/md", "dddddd"),
    ("gapless/x", "dddddd"),
    ("space/4", "nnnndd"),
    ("opacity/50", "nnnndd"),
    ("zIndex/modal", "nnnndd"),
    ("lineHeight/tight", "nnnndd"),
    ("weight/bold", "nnnndd"),
    ("ratio/golden", "nnnndd"),
    ("resize/handle", "dddddd"),
    ("bandwidth/limit", "dddddd"),
];

const FIGMA_SCOPES: &[Option<&[&str]>] = &[
    None,
    Some(&[]),
    Some(&["OPACITY", "EFFECT_FLOAT"]),
    Some(&["PARAGRAPH_INDENT"]),
    Some(&["GAP"]),
    Some(&["FONT_SIZE", "LINE_HEIGHT"]),
];

/// The `$type` of the one token in an import result, as the letter the tables above use.
fn imported_type(files: &BTreeMap<PathBuf, String>) -> char {
    fn types(value: &Value, out: &mut Vec<String>) {
        let Some(object) = value.as_object() else {
            return;
        };
        if object.contains_key("$value") {
            out.push(
                object
                    .get("$type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
            );
        } else {
            object.values().for_each(|child| types(child, out));
        }
    }
    let mut found = Vec::new();
    for (path, body) in files {
        if path.to_string_lossy().ends_with(".tokens.json") {
            types(&serde_json::from_str(body).unwrap(), &mut found);
        }
    }
    assert!(found.len() <= 1, "{found:?}");
    match found.first().map(String::as_str) {
        None => '-',
        Some("color") => 'c',
        Some("dimension") => 'd',
        Some("number") => 'n',
        Some("fontWeight") => 'w',
        Some("fontFamily") => 'f',
        Some("duration") => 'u',
        Some(other) => panic!("unexpected type {other}"),
    }
}

/// Import classification is HEAD's, to the letter: the tables were produced by the HEAD CLI
/// and include its substring matches (`lightweight`, `resize/handle`, `gapless`).
#[test]
fn import_types_are_identical_to_head() {
    for (name, at_head) in CSS_AT_HEAD {
        let now: String = CSS_VALUES
            .iter()
            .map(|value| {
                import_css_variables(&format!(":root {{\n  {name}: {value};\n}}\n"))
                    .map_or('-', |imported| imported_type(&imported.files))
            })
            .collect();
        assert_eq!(&now, at_head, "{name}");
    }
    for (name, at_head) in FIGMA_AT_HEAD {
        let now: String = FIGMA_SCOPES
            .iter()
            .map(|scopes| {
                let mut var = json!({ "id": "v", "name": name, "variableCollectionId": "c",
                                      "resolvedType": "FLOAT", "valuesByMode": { "m": 8 } });
                if let Some(scopes) = scopes {
                    var["scopes"] = json!(scopes);
                }
                let figma = json!({ "meta": {
                    "variableCollections": { "c": {
                        "id": "c", "name": "T", "defaultModeId": "m",
                        "modes": [{ "modeId": "m", "name": "Default" }], "variableIds": ["v"]
                    } },
                    "variables": { "v": var }
                } });
                import_figma_variables(&figma.to_string())
                    .map_or('-', |imported| imported_type(&imported.files))
            })
            .collect();
        assert_eq!(&now, at_head, "{name}");
    }
}

fn css_types_with_roles(name: &str) -> String {
    CSS_VALUES
        .iter()
        .map(|value| {
            kento_compiler::import_css_variables_with(
                &format!(":root {{\n  {name}: {value};\n}}\n"),
                kento_compiler::ImportOptions::with_roles(true),
            )
            .map_or('-', |imported| imported_type(&imported.files))
        })
        .collect()
}

fn figma_types_with_roles(name: &str) -> String {
    FIGMA_SCOPES
        .iter()
        .map(|scopes| {
            let mut var = json!({ "id": "v", "name": name, "variableCollectionId": "c",
                                  "resolvedType": "FLOAT", "valuesByMode": { "m": 8 } });
            if let Some(scopes) = scopes {
                var["scopes"] = json!(scopes);
            }
            let figma = json!({ "meta": {
                "variableCollections": { "c": {
                    "id": "c", "name": "T", "defaultModeId": "m",
                    "modes": [{ "modeId": "m", "name": "Default" }], "variableIds": ["v"]
                } },
                "variables": { "v": var }
            } });
            kento_compiler::import_figma_variables_with(
                &figma.to_string(),
                kento_compiler::ImportOptions::with_roles(true),
            )
            .map_or('-', |imported| imported_type(&imported.files))
        })
        .collect()
}

/// With `roles`, the rows of the HEAD tables that change, and what they become. Every other
/// row, closed compounds such as `fontweights` and `gridgap` included, stays as at HEAD.
const CSS_WITH_ROLES: &[(&str, &str)] = &[
    // Words make camelCase and closed spellings the names they are.
    ("--zIndex-x", "nnnnnnndd---cu"),
    ("--zindex-x", "nnnnnnndd---cu"),
    ("--fontFamily-base", "dnnnnnnddfffcu"),
    ("--fontfamily-base", "dnnnnnnddfffcu"),
    // A plural is the same keyword.
    ("--opacities-low", "nnnnnnndd---cu"),
    // Not weights: an ordinary word that ends in the keyword, or merely contains it.
    ("--lightweight", "dnnnnnndd---cu"),
    ("--lightweight-panel", "dnnnnnndd---cu"),
    ("--heavyweights", "dnnnnnndd---cu"),
    ("--weighted-average", "dnnnnnndd---cu"),
];
const FIGMA_WITH_ROLES: &[(&str, &str)] = &[
    // Not lengths by name; a length scope still makes them one.
    ("gapless/x", "nnnddd"),
    ("resize/handle", "nnnddd"),
    ("bandwidth/limit", "nnnddd"),
    // Not lengths by name at HEAD either: only the PARAGRAPH_INDENT column changes.
    ("radii/md", "nnnddd"),
    ("s-ize", "nnnddd"),
    ("space/4", "nnnddd"),
    ("opacity/50", "nnnddd"),
    ("zIndex/modal", "nnnddd"),
    ("lineHeight/tight", "nnnddd"),
    ("weight/bold", "nnnddd"),
    ("ratio/golden", "nnnddd"),
];

/// The flag changes the listed rows of the HEAD tables and no other.
#[test]
fn import_types_with_roles_differ_from_head_only_as_listed() {
    let expected = |name: &str, at_head: &str, changes: &[(&str, &str)]| -> String {
        changes
            .iter()
            .find(|(changed, _)| *changed == name)
            .map_or(at_head, |(_, with_roles)| with_roles)
            .to_owned()
    };
    for (name, at_head) in CSS_AT_HEAD {
        assert_eq!(
            css_types_with_roles(name),
            expected(name, at_head, CSS_WITH_ROLES),
            "{name}"
        );
    }
    for (name, at_head) in FIGMA_AT_HEAD {
        assert_eq!(
            figma_types_with_roles(name),
            expected(name, at_head, FIGMA_WITH_ROLES),
            "{name}"
        );
    }
    // Every listed row is a row of the tables, and a real change.
    for (name, with_roles) in CSS_WITH_ROLES {
        let at_head = CSS_AT_HEAD.iter().find(|(n, _)| n == name).expect(name).1;
        assert_ne!(at_head, *with_roles, "{name}");
    }
    for (name, with_roles) in FIGMA_WITH_ROLES {
        let at_head = FIGMA_AT_HEAD.iter().find(|(n, _)| n == name).expect(name).1;
        assert_ne!(at_head, *with_roles, "{name}");
    }
}

/// Names the tables do not have. The value columns are those of `CSS_VALUES`.
#[test]
fn import_with_roles_reads_names_as_words() {
    for (name, types) in [
        // Ordinary words ending in a keyword.
        ("--paperweight", "dnnnnnndd---cu"),
        ("--counterweight", "dnnnnnndd---cu"),
        ("--card-LIGHTWEIGHT", "dnnnnnndd---cu"),
        // A scale step or a plural is not part of the word.
        ("--weight400", "nwnwwwndd---cu"),
        ("--stroke-weights-2", "nwnwwwndd---cu"),
        ("--panel-opacity2", "nnnnnnndd---cu"),
        // Words in any spelling.
        ("--layerZIndex", "nnnnnnndd---cu"),
        ("--z_index", "nnnnnnndd---cu"),
        ("--FontFamily_Mono", "dnnnnnnddfffcu"),
        ("--fontStack-mono", "dnnnnnnddfffcu"),
        // `z` and `index` that are not one name.
        ("--dozindex-a", "dnnnnnndd---cu"),
        ("--quiz-index", "dnnnnnndd---cu"),
        // Nothing stands between the words of one keyword, a scale step included.
        ("--z-2-index", "dnnnnnndd---cu"),
        ("--font-2-family", "dnnnnnndd---cu"),
        // A plural, and a recognised head, are still the keyword.
        ("--z-indexes-modal", "nnnnnnndd---cu"),
        ("--bodyfontfamily", "dnnnnnnddfffcu"),
        ("--font-families-body", "dnnnnnnddfffcu"),
        ("--bodyweight", "nwnwwwndd---cu"),
        // An unrecognised head is another word, however it ends.
        ("--ultralightweight", "dnnnnnndd---cu"),
    ] {
        assert_eq!(css_types_with_roles(name), types, "{name}");
    }
    // The scope columns are those of `FIGMA_SCOPES`.
    for (name, types) in [
        ("stopgap/x", "nnnddd"),
        ("emphasize/strong", "nnnddd"),
        ("Resize Handle", "nnnddd"),
        ("gapped/x", "nnnddd"),
        ("autoresize", "nnnddd"),
        ("networkbandwidth", "nnnddd"),
        ("emphasized/weight", "nnnddd"),
        // A scale step on the keyword, attached or as the next word.
        ("spacingxs", "dddddd"),
        ("spacingSm", "dddddd"),
        ("radius2xl", "dddddd"),
        ("iconSize2", "dddddd"),
        ("Max Width", "dddddd"),
        ("grid.gaps.sm", "dddddd"),
    ] {
        assert_eq!(figma_types_with_roles(name), types, "{name}");
    }
}

/// An effect radius and a paragraph indent are lengths. As dimensions their scopes name a
/// role the token can have, which the numbers of the default import cannot.
#[test]
fn figma_effect_and_indent_scopes_import_as_dimensions_with_roles() {
    let variable = |name: &str, scopes: Value, value: f64| {
        (
            name.to_owned(),
            json!({ "id": name, "name": name, "variableCollectionId": "c",
                    "resolvedType": "FLOAT", "valuesByMode": { "m": value },
                    "scopes": scopes }),
        )
    };
    let variables: serde_json::Map<String, Value> = [
        variable("soft", json!(["EFFECT_FLOAT"]), 8.0),
        variable("indent", json!(["PARAGRAPH_INDENT"]), 12.0),
        // Beside a scope for a plain number, the scopes do not say which it is.
        variable("fade", json!(["OPACITY", "EFFECT_FLOAT"]), 0.5),
        variable("heavy", json!(["FONT_WEIGHT", "PARAGRAPH_INDENT"]), 700.0),
    ]
    .into_iter()
    .collect();
    let ids: Vec<&String> = variables.keys().collect();
    let figma = json!({ "meta": {
        "variableCollections": { "c": {
            "id": "c", "name": "Tokens", "defaultModeId": "m",
            "modes": [{ "modeId": "m", "name": "Default" }], "variableIds": ids
        } },
        "variables": variables
    } })
    .to_string();
    let tokens_of = |imported: kento_compiler::ImportedProject| -> Value {
        imported
            .files
            .values()
            .filter_map(|body| serde_json::from_str::<Value>(body).ok())
            .find(|doc| doc.pointer("/soft/$value").is_some())
            .expect("imported token file")
    };

    let default = tokens_of(import_figma_variables(&figma).expect("import figma"));
    for name in ["soft", "indent", "fade", "heavy"] {
        assert_eq!(default[name]["$type"], json!("number"), "{name}");
    }

    let options = kento_compiler::ImportOptions::with_roles(true);
    let tokens = tokens_of(
        kento_compiler::import_figma_variables_with(&figma, options).expect("import figma"),
    );
    assert_eq!(tokens["soft"]["$type"], json!("dimension"));
    assert_eq!(
        tokens["soft"]["$value"],
        json!({ "value": 8.0, "unit": "px" })
    );
    assert_eq!(tokens["indent"]["$type"], json!("dimension"));
    assert_eq!(
        tokens["indent"]["$value"],
        json!({ "value": 12.0, "unit": "px" })
    );
    assert_eq!(tokens["fade"]["$type"], json!("number"));
    assert_eq!(tokens["heavy"]["$type"], json!("number"));
    assert_eq!(
        tokens["soft"]["$extensions"]["org.kento.figmaScopes"],
        json!(["EFFECT_FLOAT"])
    );

    // Through resolution: the scopes now give the roles, and export writes them back.
    let target =
        "\n[targets.figma]\nplugin = \"figma\"\noutput = \"out/figma.json\"\nroles = true\n";
    let project = Project::new(&tokens, &json!({}), target);
    let (_, _, check) = project.check();
    assert_eq!(check.error_count(), 0, "{:?}", check.diagnostics);
    let role = |path: &str| {
        let token = check
            .resolved
            .iter()
            .find(|(p, _)| p.as_str() == path)
            .map_or_else(|| panic!("no token {path}"), |(_, token)| token);
        (token.role, token.role_source)
    };
    assert_eq!(role("soft"), (TokenRole::Blur, RoleSource::Scope));
    assert_eq!(role("indent"), (TokenRole::Spacing, RoleSource::Scope));
    let build = project.build().expect("builds");
    let payload: Value = serde_json::from_str(file(&build, "figma.json")).unwrap();
    let scopes = |name: &str| -> Value {
        payload["meta"]["variables"]
            .as_object()
            .unwrap()
            .values()
            .find(|v| v["name"] == json!(name))
            .map_or_else(|| panic!("no variable {name}"), |v| v["scopes"].clone())
    };
    assert_eq!(scopes("soft"), json!(["EFFECT_FLOAT"]));
    assert_eq!(scopes("indent"), json!(["PARAGRAPH_INDENT"]));
}

/// Removes what the import has added to a token since HEAD: its Figma scopes, and the
/// `$extensions` object when nothing else is in it.
fn without_figma_scopes(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if object.contains_key("$value") {
        let emptied = object
            .get_mut("$extensions")
            .and_then(Value::as_object_mut)
            .is_some_and(|extensions| {
                // Only an object this key alone filled goes: one that was empty, or holds
                // anything else, is a difference from HEAD and stays to be seen.
                extensions.remove("org.kento.figmaScopes").is_some() && extensions.is_empty()
            });
        if emptied {
            object.remove("$extensions");
        }
        return;
    }
    object.values_mut().for_each(without_figma_scopes);
}

/// Every file under `dir`, by its path relative to `root`.
fn files_under(
    dir: &std::path::Path,
    root: &std::path::Path,
    into: &mut BTreeMap<PathBuf, String>,
) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, root, into);
        } else {
            into.insert(
                path.strip_prefix(root).unwrap().to_path_buf(),
                std::fs::read_to_string(&path).unwrap(),
            );
        }
    }
}

/// A default Figma import is HEAD's, file for file, but for one addition: each variable's
/// scopes are kept under `$extensions["org.kento.figmaScopes"]`, which role classification
/// reads at build time. Types, values, descriptions, the resolver and the manifest are the
/// frozen output of the HEAD binary (`fixtures/figma_import_head/head`, made by
/// `kento import figma input.json --out head` at e7f1925).
#[test]
fn a_default_figma_import_is_heads_plus_the_scopes() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/figma_import_head");
    let input = std::fs::read_to_string(fixture.join("input.json")).unwrap();
    let mut at_head = BTreeMap::new();
    files_under(&fixture.join("head"), &fixture.join("head"), &mut at_head);
    assert_eq!(at_head.len(), 5);

    let imported = import_figma_variables(&input).expect("import figma");
    assert_eq!((imported.token_count, imported.modes_imported), (26, 3));
    assert_eq!(
        imported.files.keys().collect::<Vec<_>>(),
        at_head.keys().collect::<Vec<_>>()
    );
    let mut kept = 0;
    for (path, head) in &at_head {
        let now = &imported.files[path];
        if !path.to_string_lossy().ends_with(".tokens.json") {
            assert_eq!(now, head, "{}", path.display());
            continue;
        }
        let mut now: Value = serde_json::from_str(now).unwrap();
        let head: Value = serde_json::from_str(head).unwrap();
        assert_ne!(now, head, "{} keeps scopes", path.display());
        without_figma_scopes(&mut now);
        assert_eq!(now, head, "{}", path.display());
        kept += 1;
    }
    assert_eq!(kept, 3);

    // What is added, for every token of every file: exactly the `scopes` of its variable in
    // the input, literal or alias, an explicit empty array included, and nothing for a
    // variable without the key.
    let file = |name: &str| -> Value {
        serde_json::from_str(&imported.files[&PathBuf::from(name)]).unwrap()
    };
    let primitives = file("tokens/primitives.tokens.json");
    let light = file("tokens/theme/light.tokens.json");
    let dark = file("tokens/theme/dark.tokens.json");
    let payload: Value = serde_json::from_str(&input).unwrap();
    let mut checked = 0;
    let (mut with_scopes, mut empty, mut absent, mut aliases) = (0, 0, 0, 0);
    for variable in payload["meta"]["variables"].as_object().unwrap().values() {
        let pointer = format!("/{}", variable["name"].as_str().unwrap());
        let docs: &[&Value] = if variable["variableCollectionId"] == "VariableCollectionId:1:0" {
            &[&primitives]
        } else {
            &[&light, &dark]
        };
        for (doc, value) in docs
            .iter()
            .zip(variable["valuesByMode"].as_object().unwrap().values())
        {
            let token = doc
                .pointer(&pointer)
                .unwrap_or_else(|| panic!("no token {pointer}"));
            if let Some(scopes) = variable.get("scopes") {
                assert_eq!(
                    token["$extensions"],
                    json!({ "org.kento.figmaScopes": scopes }),
                    "{pointer}"
                );
                if scopes.as_array().unwrap().is_empty() {
                    empty += 1;
                } else {
                    with_scopes += 1;
                }
            } else {
                assert!(token.get("$extensions").is_none(), "{pointer}: {token}");
                absent += 1;
            }
            aliases += usize::from(value.get("type").is_some());
            checked += 1;
        }
    }
    assert_eq!(checked, imported.token_count);
    assert_eq!((with_scopes, empty, absent, aliases), (11, 7, 8, 9));
    assert_eq!(light["card"]["radius"]["$value"], json!("{spacing.md}"));
    assert_eq!(dark["card"]["radius"]["$value"], json!("{gutter}"));
}

/// With `roles`, unambiguous scopes decide before the name does, and scopes of both kinds
/// decide nothing, whichever length scope is involved. Without the flag nothing changes.
#[test]
fn figma_scopes_beat_names_with_roles_and_mixed_scopes_leave_it_to_the_name() {
    let cases: &[(&str, &[&str], &str, &str)] = &[
        // (name, scopes, type at HEAD, type with roles)
        ("size/opacity", &["OPACITY"], "dimension", "number"),
        ("width/bold", &["FONT_WEIGHT"], "dimension", "number"),
        ("opacity/blur", &["EFFECT_FLOAT"], "number", "dimension"),
        ("weight/gap", &["GAP"], "dimension", "dimension"),
        // Both kinds: the name decides, for the old length scopes as for the new.
        (
            "size/fade",
            &["OPACITY", "EFFECT_FLOAT"],
            "dimension",
            "dimension",
        ),
        ("fade", &["OPACITY", "EFFECT_FLOAT"], "number", "number"),
        (
            "gap/mixed",
            &["GAP", "FONT_WEIGHT"],
            "dimension",
            "dimension",
        ),
        ("mixed", &["GAP", "FONT_WEIGHT"], "dimension", "number"),
        // Scopes that say neither leave it to the name, too.
        ("size/any", &["ALL_SCOPES"], "dimension", "dimension"),
        ("any", &["ALL_SCOPES"], "number", "number"),
    ];
    let variables: serde_json::Map<String, Value> = cases
        .iter()
        .map(|(name, scopes, _, _)| {
            (
                (*name).to_owned(),
                json!({ "id": name, "name": name, "variableCollectionId": "c",
                        "resolvedType": "FLOAT", "valuesByMode": { "m": 8 },
                        "scopes": scopes }),
            )
        })
        .collect();
    let ids: Vec<&String> = variables.keys().collect();
    let figma = json!({ "meta": {
        "variableCollections": { "c": {
            "id": "c", "name": "Tokens", "defaultModeId": "m",
            "modes": [{ "modeId": "m", "name": "Default" }], "variableIds": ids
        } },
        "variables": variables
    } })
    .to_string();
    let tokens_of = |imported: kento_compiler::ImportedProject| -> Value {
        serde_json::from_str(&imported.files[&PathBuf::from("tokens/tokens.tokens.json")]).unwrap()
    };
    let default = tokens_of(import_figma_variables(&figma).unwrap());
    let roles = tokens_of(
        kento_compiler::import_figma_variables_with(
            &figma,
            kento_compiler::ImportOptions::with_roles(true),
        )
        .unwrap(),
    );
    for (name, _, at_head, with_roles) in cases {
        let pointer = format!("/{name}");
        assert_eq!(
            default.pointer(&pointer).unwrap()["$type"],
            *at_head,
            "{name}"
        );
        assert_eq!(
            roles.pointer(&pointer).unwrap()["$type"],
            *with_roles,
            "{name}"
        );
    }
}
