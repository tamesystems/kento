use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Error loading, parsing, or discovering a Kento project configuration.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file '{path}': {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to parse config file '{path}': {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error(
        "no kento.toml, *.resolver.json, or *.tokens.json found in '{dir}'; run 'kento init' or pass '--manifest <path>'"
    )]
    NotFound { dir: PathBuf },
}

/// Top-level `kento.toml` project manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub project: ProjectConfig,
    #[serde(default)]
    pub targets: BTreeMap<String, TargetConfig>,
    #[serde(default)]
    pub validation: ValidationConfig,
    #[serde(default)]
    pub tests: TestsConfig,
    #[serde(default)]
    pub audit: AuditConfig,
}

impl Config {
    /// Loads and parses a `kento.toml` file from disk.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let raw = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        toml::from_str(&raw).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Loads an explicit manifest (`kento.toml`, directory, `.resolver.json`, or `.tokens.json`),
    /// or when `manifest` is `None`, loads `./kento.toml` if present and otherwise auto-discovers
    /// a zero-config project from `.` (`*.resolver.json` or `*.tokens.json`).
    pub fn load_or_discover(manifest: Option<&Path>) -> Result<(Self, PathBuf), ConfigError> {
        if let Some(path) = manifest {
            Self::load_from_target(path)
        } else {
            let default_manifest = Path::new("kento.toml");
            if default_manifest.is_file() {
                Ok((Self::load(default_manifest)?, PathBuf::from(".")))
            } else {
                Self::discover(Path::new("."))
            }
        }
    }

    /// Loads a project from a `kento.toml`, a directory (with or without `kento.toml`),
    /// a `.resolver.json` file, or a standalone `.tokens.json` file.
    pub fn load_from_target(path: &Path) -> Result<(Self, PathBuf), ConfigError> {
        if path.is_dir() {
            let candidate = path.join("kento.toml");
            if candidate.is_file() {
                return Ok((Self::load(&candidate)?, path.to_path_buf()));
            }
            return Self::discover(path);
        }

        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let base_dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        if ext.eq_ignore_ascii_case("toml") {
            return Ok((Self::load(path)?, base_dir));
        }

        if path.is_file() && file_name.ends_with(".resolver.json") {
            let name = infer_project_name(&base_dir);
            return Ok((
                Self::zero_config(name, Some(PathBuf::from(file_name)), Vec::new()),
                base_dir,
            ));
        }

        if path.is_file() && ext.eq_ignore_ascii_case("json") {
            let name = infer_project_name(&base_dir);
            return Ok((
                Self::zero_config(name, None, vec![PathBuf::from(file_name)]),
                base_dir,
            ));
        }

        Ok((Self::load(path)?, base_dir))
    }

    /// Auto-discovers a zero-config Kento project in `dir` without requiring `kento.toml`.
    ///
    /// Discovery order:
    /// 1. `kento.toml` in `dir`
    /// 2. `system.resolver.json`, `tokens.resolver.json`, `design-system.resolver.json`, or any
    ///    `*.resolver.json` in `dir` or `dir/tokens`
    /// 3. All `*.tokens.json` and `tokens.json` files recursively under `dir` (sorted)
    pub fn discover(dir: &Path) -> Result<(Self, PathBuf), ConfigError> {
        let manifest = dir.join("kento.toml");
        if manifest.is_file() {
            return Ok((Self::load(&manifest)?, dir.to_path_buf()));
        }

        let name = infer_project_name(dir);

        if let Some(resolver_rel) = find_default_resolver(dir) {
            return Ok((
                Self::zero_config(name, Some(resolver_rel), Vec::new()),
                dir.to_path_buf(),
            ));
        }

        let sources = find_default_token_sources(dir);
        if !sources.is_empty() {
            return Ok((Self::zero_config(name, None, sources), dir.to_path_buf()));
        }

        Err(ConfigError::NotFound {
            dir: dir.to_path_buf(),
        })
    }

    /// Returns the default zero-config target set (`css`, `typescript`, `json`).
    #[must_use]
    pub fn default_targets() -> BTreeMap<String, TargetConfig> {
        BTreeMap::from([
            (
                "css".to_owned(),
                TargetConfig {
                    plugin: "css".to_owned(),
                    output: PathBuf::from("dist/css/tokens.css"),
                    preserve_references: true,
                    contexts: true,
                    ..TargetConfig::default()
                },
            ),
            (
                "typescript".to_owned(),
                TargetConfig {
                    plugin: "typescript".to_owned(),
                    output: PathBuf::from("dist/typescript/tokens.ts"),
                    ..TargetConfig::default()
                },
            ),
            (
                "json".to_owned(),
                TargetConfig {
                    plugin: "json".to_owned(),
                    output: PathBuf::from("dist/json/tokens.resolved.json"),
                    ..TargetConfig::default()
                },
            ),
        ])
    }

    fn zero_config(name: String, resolver: Option<PathBuf>, sources: Vec<PathBuf>) -> Self {
        Self {
            project: ProjectConfig {
                name,
                spec: default_spec(),
                resolver,
                sources,
            },
            targets: Self::default_targets(),
            validation: ValidationConfig {
                strict: true,
                ..ValidationConfig::default()
            },
            tests: TestsConfig::default(),
            audit: AuditConfig::default(),
        }
    }
}

fn infer_project_name(dir: &Path) -> String {
    let resolved = if dir == Path::new(".") {
        std::env::current_dir().unwrap_or_else(|_| dir.to_path_buf())
    } else {
        dir.to_path_buf()
    };
    resolved
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("design-system")
        .to_owned()
}

fn find_default_resolver(dir: &Path) -> Option<PathBuf> {
    const PREFERRED: &[&str] = &[
        "system.resolver.json",
        "tokens.resolver.json",
        "design-system.resolver.json",
        "tokens/system.resolver.json",
        "tokens/tokens.resolver.json",
    ];
    for rel in PREFERRED {
        if dir.join(rel).is_file() {
            return Some(PathBuf::from(rel));
        }
    }

    let mut found = Vec::new();
    for subdir in [PathBuf::new(), PathBuf::from("tokens")] {
        let search_dir = if subdir.as_os_str().is_empty() {
            dir.to_path_buf()
        } else {
            dir.join(&subdir)
        };
        let Ok(entries) = std::fs::read_dir(&search_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
                && name.ends_with(".resolver.json")
            {
                let rel = if subdir.as_os_str().is_empty() {
                    PathBuf::from(name)
                } else {
                    subdir.join(name)
                };
                found.push(rel);
            }
        }
    }
    found.sort();
    found.into_iter().next()
}

fn find_default_token_sources(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_token_sources_recursive(root, root, &mut out, 0);
    out.sort();
    out
}

fn collect_token_sources_recursive(root: &Path, dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    const SKIP_DIRS: &[&str] = &[
        "dist",
        "node_modules",
        ".git",
        "target",
        ".tear-failures",
        "build",
    ];
    if depth > 16 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if !SKIP_DIRS.contains(&name) && !name.starts_with('.') {
                collect_token_sources_recursive(root, &path, out, depth + 1);
            }
        } else if path.is_file()
            && (name.ends_with(".tokens.json") || name == "tokens.json")
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_path_buf());
        }
    }
}

/// `[project]` section of `kento.toml`.
///
/// Supports either a DTCG 2025.10 Resolver document (`resolver = "system.resolver.json"`)
/// or direct token document paths (`sources = ["tokens/primitives.tokens.json"]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectConfig {
    pub name: String,
    #[serde(default = "default_spec")]
    pub spec: String,
    #[serde(default)]
    pub resolver: Option<PathBuf>,
    #[serde(default)]
    pub sources: Vec<PathBuf>,
}

fn default_spec() -> String {
    "2025.10".to_owned()
}

/// `[targets.<name>]` section of `kento.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct TargetConfig {
    pub plugin: String,
    pub output: PathBuf,
    #[serde(default)]
    pub preserve_references: bool,
    /// When true and the project uses a DTCG 2025.10 resolver with modifiers,
    /// emits layered context overrides (e.g. `[data-theme="dark"]`) alongside defaults.
    #[serde(default)]
    pub contexts: bool,
    /// Optional expected lowercase hex SHA-256 checksum for external `.wasm` plugins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Optional CSS cascade layer for the CSS and Tailwind targets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// Root font size used to convert rem values for native and Figma targets.
    #[serde(default = "default_rem_base")]
    pub rem_base: f64,
    /// Optional glob patterns restricting which token paths are emitted by this target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    /// Optional glob patterns excluding matching token paths from this target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// Optional prefix prepended to emitted token names (e.g. `"ds"` -> `--ds-color-primary`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Optional leading path prefix stripped from emitted token names (e.g. `"semantic."`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip_prefix: Option<String>,
    /// When true, splits output into one file per top-level token group (`color.css`, `spacing.css`, ...).
    #[serde(default)]
    pub split_by_group: bool,
    /// Custom CSS selectors for modifier contexts (e.g. `"theme=dark" = "@media (prefers-color-scheme: dark)"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mode_selectors: BTreeMap<String, String>,
    /// When true on CSS/Tailwind targets, emits sRGB gamut-mapped fallbacks in `:root`
    /// plus `@supports (color: ...)` progressive enhancement overrides for wide-gamut colors.
    #[serde(default)]
    pub gamut_fallbacks: bool,
    /// When true on Tailwind targets with `contexts = true`, emits Uniwind-compatible
    /// `@layer theme { :root { @variant <context> { ... } } }` blocks for context-varying
    /// tokens (including the default context) while keeping invariant tokens in `@theme`.
    #[serde(default)]
    pub uniwind: bool,
    /// Optional base CSS selector for CSS / Lit targets (defaults to `":root"`, or `":host, :root"` for `lit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_selector: Option<String>,
    /// When true on CSS targets with `contexts = true` and both `light` and `dark` contexts,
    /// emits `color-scheme: light dark;` and CSS Color 5 `light-dark(<light>, <dark>)` declarations.
    #[serde(default)]
    pub light_dark: bool,
    /// When true on CSS targets, emits typed `@property --<token>` rules for color, dimension,
    /// number, and duration tokens so custom properties can transition smoothly.
    #[serde(default)]
    pub register_properties: bool,
    /// When true on SCSS targets, emits `@mixin <context>` CSS custom property blocks for each theme.
    #[serde(default)]
    pub mixins: bool,
    /// When true (default), emits `@media (forced-colors: active)` overrides for tokens carrying
    /// `$extensions["org.kento.forcedColors"]` CSS System Color keywords.
    #[serde(default = "default_true")]
    pub forced_colors: bool,
    /// When true (default) on TypeScript targets, emits reactive `cssVarNames`, `cssVars`
    /// (`var(--<prefix>-...)`), and `cssVar(token)` helpers matching the CSS target's prefix/naming.
    #[serde(default = "default_true")]
    pub css_vars: bool,
    /// When true, the target emits by token role (see `kento_core::role`) where it used to
    /// guess from path substrings: Panda and `UnoCSS` theme buckets, Tailwind namespaces,
    /// Android `sp`/`dp`, Compose `TextUnit`, Figma scopes. Off by default, so existing
    /// output does not change.
    #[serde(default, skip_serializing_if = "is_false")]
    pub roles: bool,
    /// On `tokens-studio` targets: the child key every `$root` token is written at
    /// (`color.blue.$root` as `color.blue.DEFAULT` for `"DEFAULT"`). Tokens Studio has no
    /// token that is also a group, so without it a `$root` beside child tokens fails the
    /// build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_key: Option<String>,
}

impl Default for TargetConfig {
    fn default() -> Self {
        Self {
            plugin: String::new(),
            output: PathBuf::new(),
            preserve_references: false,
            contexts: false,
            sha256: None,
            layer: None,
            rem_base: default_rem_base(),
            include: Vec::new(),
            exclude: Vec::new(),
            prefix: None,
            strip_prefix: None,
            split_by_group: false,
            mode_selectors: BTreeMap::new(),
            gamut_fallbacks: false,
            uniwind: false,
            base_selector: None,
            light_dark: false,
            register_properties: false,
            mixins: false,
            forced_colors: true,
            css_vars: true,
            roles: false,
            root_key: None,
        }
    }
}

const fn default_rem_base() -> f64 {
    16.0
}

/// Naming convention enforced by `[validation.rules] naming_case`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NamingCase {
    KebabCase,
    CamelCase,
    SnakeCase,
    Lowercase,
}

/// Configurable built-in lint rules under `[validation.rules]` in `kento.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LintRulesConfig {
    /// Glob patterns of token paths that must include a non-empty `$description`.
    #[serde(default)]
    pub require_description: Vec<String>,
    /// Optional naming convention enforced on every path segment (excluding `$root`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub naming_case: Option<NamingCase>,
    /// Glob patterns of semantic/component layers where raw literal values are forbidden (must be aliases).
    #[serde(default)]
    pub no_raw_values_in: Vec<String>,
    /// Optional allow-list of DTCG color spaces (e.g. `["oklch", "srgb"]`).
    #[serde(default)]
    pub allowed_color_spaces: Vec<String>,
    /// Optional maximum alias hop depth before emitting a warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_alias_depth: Option<usize>,
}

/// `[validation]` section of `kento.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ValidationConfig {
    #[serde(default)]
    pub strict: bool,
    /// Optional paths to external `.wasm` validator plugins executed by `kento lint`.
    #[serde(default)]
    pub plugins: Vec<PathBuf>,
    /// Optional map of validator plugin path -> expected SHA-256 hex digest.
    #[serde(default)]
    pub checksums: BTreeMap<String, String>,
    /// Configurable built-in design system lint rules.
    #[serde(default)]
    pub rules: LintRulesConfig,
}

/// `[tests]` section of `kento.toml` for declarative `kento test` assertions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestsConfig {
    /// When true, verifies every modifier context resolves with zero errors and full token parity.
    #[serde(default = "default_true")]
    pub all_contexts: bool,
    /// When true, fails `kento test` if any non-deprecated token references a deprecated token.
    #[serde(default)]
    pub no_deprecated_refs: bool,
    /// WCAG contrast ratio assertions between foreground and background color tokens.
    #[serde(default)]
    pub contrast: Vec<ContrastAssertion>,
    /// Required token contract assertions (existence, `$type`, non-deprecated).
    #[serde(default)]
    pub require: Vec<TokenAssertion>,
}

impl Default for TestsConfig {
    fn default() -> Self {
        Self {
            all_contexts: true,
            no_deprecated_refs: false,
            contrast: Vec::new(),
            require: Vec::new(),
        }
    }
}

const fn default_true() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// A WCAG contrast assertion between two color tokens.
///
/// Translucent foreground colors (`alpha < 1.0`) are automatically alpha-composited
/// over the effective background. When `background` itself is a translucent fill
/// (such as a tonal button wash `#1111111a`), set `over` to the opaque surface token
/// beneath it so `background` is alpha-composited onto `over` first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContrastAssertion {
    #[serde(default)]
    pub name: Option<String>,
    pub foreground: String,
    pub background: String,
    /// Optional backdrop token path painted beneath a translucent `background`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
    pub min_ratio: f64,
    /// Optional `key=value` context filters (empty = check across every evaluated context).
    #[serde(default)]
    pub contexts: Vec<String>,
}

/// A required token contract assertion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenAssertion {
    #[serde(default)]
    pub name: Option<String>,
    pub path: String,
    #[serde(default, rename = "type")]
    pub token_type: Option<String>,
    #[serde(default)]
    pub not_deprecated: bool,
    /// Optional `key=value` (or comma-separated `k1=v1,k2=v2`) context filters.
    #[serde(default)]
    pub contexts: Vec<String>,
}

/// `[audit]` section of `kento.toml` for codebase-to-token enforcement (`kento audit`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct AuditConfig {
    /// Glob patterns of source files to scan.
    #[serde(default = "default_audit_include")]
    pub include: Vec<String>,
    /// Glob patterns of files/directories to exclude from scanning.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Optional CSS custom property prefix (e.g. `"rw"` for `--rw-*`).
    /// When omitted, inferred from any configured CSS/Tailwind target's `prefix`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css_var_prefix: Option<String>,
    /// Allowed raw color literals (case-insensitive, e.g. `["#000000", "#ffffff"]`).
    #[serde(default)]
    pub allow_colors: Vec<String>,
    /// Allowed raw fontSize literals (e.g. `["0px", "100%"]`).
    #[serde(default)]
    pub allow_font_sizes: Vec<String>,
    /// Allowed raw zIndex integer literals (defaults to `[-1, 0, 1]`).
    #[serde(default = "default_allow_z_index")]
    pub allow_z_index: Vec<i64>,
    /// Root font size in pixels used to compare `rem` and `px` font sizes (default `16.0`).
    #[serde(default = "default_rem_base")]
    pub rem_base: f64,
    /// Maximum perceptual `OKLab` distance (`ΔE_OK`) for suggesting a closest color token.
    #[serde(default = "default_max_color_distance")]
    pub max_color_distance: f64,
    /// Optional baseline JSON file path for incremental ratchet mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<PathBuf>,
    /// Flag raw color literals (`#hex`, `rgb()`, `rgba()`, `hsl()`, `oklch()`, etc.).
    #[serde(default = "default_true")]
    pub check_colors: bool,
    /// Flag raw / off-scale `fontSize` / `font-size` literals.
    #[serde(default = "default_true")]
    pub check_font_sizes: bool,
    /// Flag raw `zIndex` / `z-index` integer literals.
    #[serde(default = "default_true")]
    pub check_z_index: bool,
    /// Flag broken or deprecated `var(--...)` CSS custom property references.
    #[serde(default = "default_true")]
    pub check_css_vars: bool,
}

impl Default for AuditConfig {
    fn default() -> Self {
        Self {
            include: default_audit_include(),
            exclude: Vec::new(),
            css_var_prefix: None,
            allow_colors: Vec::new(),
            allow_font_sizes: Vec::new(),
            allow_z_index: default_allow_z_index(),
            rem_base: default_rem_base(),
            max_color_distance: default_max_color_distance(),
            baseline: None,
            check_colors: true,
            check_font_sizes: true,
            check_z_index: true,
            check_css_vars: true,
        }
    }
}

fn default_audit_include() -> Vec<String> {
    vec!["src/**/*.{ts,tsx,js,jsx,css,scss}".to_owned()]
}

fn default_allow_z_index() -> Vec<i64> {
    vec![-1, 0, 1]
}

const fn default_max_color_distance() -> f64 {
    0.2
}
