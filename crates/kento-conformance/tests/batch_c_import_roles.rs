//! Batch C: `kento import --roles`, through the command line.
//!
//! The classification itself is tested in `token_roles.rs`, beside the tables of what HEAD
//! does; this checks that the flag reaches it, and that leaving it out changes nothing.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kento-batch-c-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn import(dir: &Path, source: &str, input: &str, out: &str, roles: bool) -> Output {
    let mut args = vec!["import", source, input, "--out", out];
    if roles {
        args.push("--roles");
    }
    Command::new(cli())
        .args(&args)
        .current_dir(dir)
        .output()
        .expect("run kento import")
}

/// Every `.tokens.json` under `dir`, merged into one document.
fn tokens(dir: &Path) -> Value {
    fn collect(dir: &Path, into: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, into);
            } else if path.to_string_lossy().ends_with(".tokens.json") {
                into.push(path);
            }
        }
    }
    let mut files = Vec::new();
    collect(dir, &mut files);
    let mut merged = serde_json::Map::new();
    for file in files {
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        merged.extend(doc.as_object().unwrap().clone());
    }
    Value::Object(merged)
}

const CSS: &str = ":root {\n  --lightweight-panel: 400;\n  --weighted-average: 0;\n  \
                   --font-weight-bold: 700;\n  --zIndex-modal: 0;\n  \
                   --fontFamily-base: \"Inter\", sans-serif;\n  --spacing-md: 16px;\n}\n";

#[test]
fn c1_css_import_reads_names_as_words_only_with_the_flag() {
    let dir = scratch("css");
    std::fs::write(dir.join("in.css"), CSS).unwrap();

    let default = import(&dir, "css", "in.css", "default", false);
    assert!(default.status.success(), "{default:?}");
    let at_head = tokens(&dir.join("default"));
    assert_eq!(at_head["lightweight"]["panel"]["$type"], "fontWeight");
    assert_eq!(at_head["weighted"]["average"]["$type"], "number");
    assert_eq!(at_head["zIndex"]["modal"]["$type"], "dimension");
    assert!(at_head.get("fontFamily").is_none(), "{at_head}");

    let flagged = import(&dir, "css", "in.css", "roles", true);
    assert!(flagged.status.success(), "{flagged:?}");
    let with_roles = tokens(&dir.join("roles"));
    assert_eq!(with_roles["lightweight"]["panel"]["$type"], "number");
    assert_eq!(with_roles["weighted"]["average"]["$type"], "dimension");
    assert_eq!(with_roles["zIndex"]["modal"]["$type"], "number");
    assert_eq!(with_roles["zIndex"]["modal"]["$value"], 0);
    assert_eq!(with_roles["fontFamily"]["base"]["$type"], "fontFamily");
    // What the name says either way is untouched.
    for pointer in ["/font/weight/bold", "/spacing/md"] {
        assert_eq!(with_roles.pointer(pointer), at_head.pointer(pointer));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c2_figma_import_takes_the_flag() {
    let dir = scratch("figma");
    let variable = |name: &str, scopes: &[&str]| {
        serde_json::json!({ "id": name, "name": name, "variableCollectionId": "c",
            "resolvedType": "FLOAT", "valuesByMode": { "m": 8 }, "scopes": scopes })
    };
    let figma = serde_json::json!({ "meta": {
        "variableCollections": { "c": {
            "id": "c", "name": "Tokens", "defaultModeId": "m",
            "modes": [{ "modeId": "m", "name": "Default" }],
            "variableIds": ["resize/handle", "bandwidth", "gapless", "soft", "indent", "gap/sm"]
        } },
        "variables": {
            "resize/handle": variable("resize/handle", &[]),
            "bandwidth": variable("bandwidth", &[]),
            "gapless": variable("gapless", &[]),
            "soft": variable("soft", &["EFFECT_FLOAT"]),
            "indent": variable("indent", &["PARAGRAPH_INDENT"]),
            "gap/sm": variable("gap/sm", &[])
        }
    } });
    std::fs::write(dir.join("in.json"), figma.to_string()).unwrap();

    let default = import(&dir, "figma", "in.json", "default", false);
    assert!(default.status.success(), "{default:?}");
    let at_head = tokens(&dir.join("default"));
    let flagged = import(&dir, "figma", "in.json", "roles", true);
    assert!(flagged.status.success(), "{flagged:?}");
    let with_roles = tokens(&dir.join("roles"));
    for (pointer, head, roles) in [
        ("/resize/handle", "dimension", "number"),
        ("/bandwidth", "dimension", "number"),
        ("/gapless", "dimension", "number"),
        ("/soft", "number", "dimension"),
        ("/indent", "number", "dimension"),
        ("/gap/sm", "dimension", "dimension"),
    ] {
        assert_eq!(
            at_head.pointer(pointer).unwrap()["$type"],
            head,
            "{pointer}"
        );
        assert_eq!(
            with_roles.pointer(pointer).unwrap()["$type"],
            roles,
            "{pointer}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The flag does nothing for these sources, so it is refused instead of ignored.
#[test]
fn c3_the_flag_is_refused_where_it_does_not_apply() {
    let dir = scratch("refused");
    std::fs::write(dir.join("in.json"), "{}").unwrap();
    for source in ["tokens-studio", "style-dictionary"] {
        let output = import(&dir, source, "in.json", "out", true);
        assert!(!output.status.success(), "{source}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("--roles applies to `css` and `figma` imports only"),
            "{source}: {stderr}"
        );
        assert!(!dir.join("out").exists(), "{source} wrote output");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn alias(id: &str) -> Value {
    serde_json::json!({ "type": "VARIABLE_ALIAS", "id": id })
}

/// A FLOAT variable: `(name, scopes, value per mode)`.
type Float<'a> = (&'a str, Option<&'a [&'a str]>, &'a [Value]);

/// A Figma payload of FLOAT variables in one collection.
fn floats(modes: &[&str], variables: &[Float<'_>]) -> String {
    let vars: serde_json::Map<String, Value> = variables
        .iter()
        .map(|(name, scopes, values)| {
            let by_mode: serde_json::Map<String, Value> = modes
                .iter()
                .zip(values.iter())
                .map(|(mode, value)| ((*mode).to_owned(), value.clone()))
                .collect();
            let mut var = serde_json::json!({ "id": name, "name": name,
                "variableCollectionId": "c", "resolvedType": "FLOAT", "valuesByMode": by_mode });
            if let Some(scopes) = scopes {
                var["scopes"] = serde_json::json!(scopes);
            }
            ((*name).to_owned(), var)
        })
        .collect();
    let ids: Vec<&String> = vars.keys().collect();
    let modes: Vec<Value> = modes
        .iter()
        .map(|mode| serde_json::json!({ "modeId": mode, "name": mode }))
        .collect();
    serde_json::json!({ "meta": {
        "variableCollections": { "c": {
            "id": "c", "name": "Tokens", "defaultModeId": modes[0]["modeId"],
            "modes": modes, "variableIds": ids
        } },
        "variables": vars
    } })
    .to_string()
}

fn build(dir: &Path) -> Output {
    Command::new(cli())
        .arg("build")
        .current_dir(dir)
        .output()
        .expect("run kento build")
}

/// An alias and its target have one type. Each variable used to be typed alone, so with the
/// flag a length scope on one end made a project that could not build (K202). Both
/// directions: the scope on the alias, and the scope on its target.
#[test]
fn c4_an_alias_and_its_target_import_as_one_type_and_build() {
    let effect: &[&str] = &["EFFECT_FLOAT"];
    let indent: &[&str] = &["PARAGRAPH_INDENT"];
    let none: &[&str] = &[];
    for (label, base_scopes, blur_scopes) in [("alias", none, effect), ("reverse", indent, none)] {
        let dir = scratch(label);
        let payload = floats(
            &["m"],
            &[
                ("base", Some(base_scopes), &[serde_json::json!(8)]),
                ("blur", Some(blur_scopes), &[alias("base")]),
            ],
        );
        std::fs::write(dir.join("in.json"), payload).unwrap();

        // Without the flag: numbers, as at HEAD, and it builds.
        assert!(
            import(&dir, "figma", "in.json", "default", false)
                .status
                .success()
        );
        let at_head = tokens(&dir.join("default"));
        assert_eq!(at_head["base"]["$type"], "number", "{label}");
        assert_eq!(at_head["blur"]["$type"], "number", "{label}");
        let built = build(&dir.join("default"));
        assert!(built.status.success(), "{label}: {built:?}");

        let imported = import(&dir, "figma", "in.json", "roles", true);
        assert!(imported.status.success(), "{label}: {imported:?}");
        let with_roles = tokens(&dir.join("roles"));
        assert_eq!(with_roles["base"]["$type"], "dimension", "{label}");
        assert_eq!(
            with_roles["base"]["$value"],
            serde_json::json!({ "value": 8.0, "unit": "px" }),
            "{label}"
        );
        assert_eq!(with_roles["blur"]["$type"], "dimension", "{label}");
        assert_eq!(with_roles["blur"]["$value"], "{base}", "{label}");
        // Each variable keeps its own scopes.
        assert_eq!(
            with_roles["base"]["$extensions"]["org.kento.figmaScopes"],
            serde_json::json!(base_scopes),
            "{label}"
        );
        assert_eq!(
            with_roles["blur"]["$extensions"]["org.kento.figmaScopes"],
            serde_json::json!(blur_scopes),
            "{label}"
        );
        let built = build(&dir.join("roles"));
        assert!(
            built.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A chain is decided as a whole, across modes: scopes anywhere beat names, and a length
/// named anywhere makes its unconstrained peers lengths.
#[test]
fn c5_alias_chains_are_typed_together_across_modes() {
    let dir = scratch("chains");
    let payload = floats(
        &["light", "dark"],
        &[
            // A length scope at the top of a chain that is linked in different modes.
            ("base", None, &[serde_json::json!(8), serde_json::json!(10)]),
            ("mid", None, &[alias("base"), serde_json::json!(12)]),
            (
                "top",
                Some(&["EFFECT_FLOAT"]),
                &[serde_json::json!(2), alias("mid")],
            ),
            // A named length and the plain variable it points at.
            ("plain", None, &[serde_json::json!(4), serde_json::json!(6)]),
            ("spacing/md", None, &[alias("plain"), alias("plain")]),
            // A number scope beats the name at the other end.
            (
                "fade",
                Some(&["OPACITY"]),
                &[serde_json::json!(0.5), serde_json::json!(0.8)],
            ),
            ("size/scrim", None, &[alias("fade"), alias("fade")]),
            // Not linked to anything: decided alone.
            (
                "ratio",
                None,
                &[serde_json::json!(1.5), serde_json::json!(1.5)],
            ),
        ],
    );
    std::fs::write(dir.join("in.json"), payload).unwrap();
    let imported = import(&dir, "figma", "in.json", "roles", true);
    assert!(imported.status.success(), "{imported:?}");
    for mode in ["light", "dark"] {
        let file = dir.join(format!("roles/tokens/tokens/{mode}.tokens.json"));
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
        for (pointer, expected) in [
            ("/base", "dimension"),
            ("/mid", "dimension"),
            ("/top", "dimension"),
            ("/plain", "dimension"),
            ("/spacing/md", "dimension"),
            ("/fade", "number"),
            ("/size/scrim", "number"),
            ("/ratio", "number"),
        ] {
            assert_eq!(
                doc.pointer(pointer).unwrap()["$type"],
                expected,
                "{mode} {pointer}"
            );
        }
    }
    for context in ["light", "dark"] {
        let built = Command::new(cli())
            .args(["build", "-c", &format!("tokens={context}")])
            .current_dir(dir.join("roles"))
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{context}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Scopes that cannot both hold for one type are reported by the import, which writes
/// nothing, instead of by the first build of what it wrote.
#[test]
fn c6_an_alias_between_a_length_scope_and_a_number_scope_is_an_import_error() {
    let dir = scratch("conflict");
    let payload = floats(
        &["m"],
        &[
            ("scrim", Some(&["OPACITY"]), &[serde_json::json!(0.5)]),
            ("gutter", Some(&["GAP"]), &[alias("scrim")]),
        ],
    );
    std::fs::write(dir.join("in.json"), payload).unwrap();
    let refused = import(&dir, "figma", "in.json", "roles", true);
    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    for part in [
        "'gutter'",
        "'scrim'",
        "GAP",
        "OPACITY",
        "linked by an alias",
    ] {
        assert!(stderr.contains(part), "{stderr}");
    }
    assert!(!dir.join("roles").exists(), "the import wrote output");
    // Without the flag the import is HEAD's: it succeeds, typing each variable alone.
    assert!(
        import(&dir, "figma", "in.json", "default", false)
            .status
            .success()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
