//! Emission ledger: what each built-in generator actually wrote, and the checks over it.
//!
//! Generators keep naming exactly as they always have. At the point where a generator decides
//! the name it writes for a token, it calls [`record`]. Nothing here predicts a name. After all
//! targets have generated (in memory) and before any file is written, [`EmitLedger::check`]
//! looks for output that silently loses data:
//!
//! - two distinct token paths declaring the same name in the same scope,
//! - a leaf and a group at the same nested key (promotion / sentinel overwrites),
//! - a token name that collides with a generated helper the generator reserved,
//! - two generated identifiers (helpers, per-context declarations, condition keys) that come
//!   from different owners but are one name in one scope,
//! - two writers of the same output file.
//!
//! The same path repeated across contexts, modes or fallback blocks is one record and legal.
//!
//! Recording is ambient: it only happens inside [`capture`], so generators called directly
//! (tests, the WASM single-target helpers, external plugins) simply don't record.

use kento_core::{TokenPath, TokenRole, TokenType};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Scope label shared by every generator that declares CSS custom properties.
pub const CSS_CUSTOM_PROPERTIES: &str = "CSS custom properties";

/// How two names in one scope are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NameRule {
    /// Byte-for-byte.
    Exact,
    /// Sass identifiers: `-` and `_` are the same character.
    Sass,
    /// Case-insensitive (asset catalog folders on case-insensitive filesystems).
    CaseInsensitive,
    /// Dotted key path in a nested object: a leaf may not sit at a key that is also a group.
    Nested,
}

/// The thing within which emitted names must be unique.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Scope {
    pub label: Arc<str>,
    pub rule: NameRule,
    /// `true` when the scope is one output file; `false` when it spans the whole target
    /// (e.g. CSS custom properties are global even when a target is split into files).
    pub per_file: bool,
    /// A key the consuming framework reads as "this object is a leaf" (Panda's `value`); a
    /// token may not put it next to other keys of a group.
    pub leaf_marker: Option<&'static str>,
    /// Keys the consuming format reads itself at every level of the nested object (Tokens
    /// Studio's `value`, `type` and `description`), and what it reads them as. No segment of
    /// a token's key may be one of them: the token would be misread or dropped.
    pub reserved_keys: (&'static [&'static str], &'static str),
}

impl Scope {
    /// A scope that spans every file of the target.
    #[must_use]
    pub fn target(label: impl Into<Arc<str>>) -> Self {
        Self {
            label: label.into(),
            rule: NameRule::Exact,
            per_file: false,
            leaf_marker: None,
            reserved_keys: (&[], ""),
        }
    }

    /// A scope local to the file being written.
    #[must_use]
    pub fn file(label: impl Into<Arc<str>>) -> Self {
        Self {
            label: label.into(),
            rule: NameRule::Exact,
            per_file: true,
            leaf_marker: None,
            reserved_keys: (&[], ""),
        }
    }

    #[must_use]
    pub fn rule(mut self, rule: NameRule) -> Self {
        self.rule = rule;
        self
    }

    #[must_use]
    pub fn leaf_marker(mut self, key: &'static str) -> Self {
        self.leaf_marker = Some(key);
        self
    }

    /// See [`Scope::reserved_keys`]; `meaning` completes "which is reserved for ...".
    #[must_use]
    pub fn reserved_keys(mut self, keys: &'static [&'static str], meaning: &'static str) -> Self {
        self.reserved_keys = (keys, meaning);
        self
    }

    fn normalize(&self, name: &str) -> String {
        match self.rule {
            NameRule::Exact | NameRule::Nested => name.to_owned(),
            NameRule::Sass => name.replace('_', "-"),
            NameRule::CaseInsensitive => name.to_lowercase(),
        }
    }
}

/// Builds the consumer access expression for a nested record from its scope label and its
/// final dotted key (which may move when a leaf is promoted).
pub type NestedAccess = fn(scope: &str, key: &str) -> String;

/// One declaration a generator is writing, as passed to [`record`].
pub struct Emit {
    scope: Scope,
    name: String,
    access: Option<String>,
    nested_access: Option<NestedAccess>,
    context: Option<Arc<str>>,
    role: Option<RoleFacts>,
}

/// `(type, role, whether roles = true would emit the token differently)`.
type RoleFacts = (Option<TokenType>, TokenRole, bool);

/// A token a role-aware generator wrote, in one mode: what the cross-mode role check and the
/// `roles = true` migration note are computed from, so both see exactly what was emitted.
#[derive(Debug, Clone)]
pub struct RoleSeen {
    pub target: Arc<str>,
    pub path: TokenPath,
    pub token_type: Option<TokenType>,
    pub role: TokenRole,
    /// The context it was written for; `""` is the base / default output.
    pub context: Arc<str>,
    /// With `roles` off: turning it on would emit this token differently.
    pub changes: bool,
}

impl Emit {
    #[must_use]
    pub fn new(scope: Scope, name: impl Into<String>) -> Self {
        Self {
            scope,
            name: name.into(),
            access: None,
            nested_access: None,
            context: None,
            role: None,
        }
    }

    /// The token's type and role as the generator used them, and whether `roles = true`
    /// would emit it differently (see [`RoleSeen`]).
    #[must_use]
    pub fn role(mut self, token_type: Option<TokenType>, role: TokenRole, changes: bool) -> Self {
        self.role = Some((token_type, role, changes));
        self
    }

    /// The expression a consumer would write to use this declaration.
    #[must_use]
    pub fn access(mut self, access: impl Into<String>) -> Self {
        self.access = Some(access.into());
        self
    }

    /// Access derived from the record's final nested key.
    #[must_use]
    pub fn nested_access(mut self, f: NestedAccess) -> Self {
        self.access = Some(f(&self.scope.label, &self.name));
        self.nested_access = Some(f);
        self
    }

    /// Overrides the ambient context (see [`in_context`]) for this one record.
    #[must_use]
    pub fn context(mut self, context: impl Into<Arc<str>>) -> Self {
        self.context = Some(context.into());
        self
    }
}

/// A declaration that was written to an output file.
#[derive(Debug, Clone)]
pub struct EmitRecord {
    /// Target id (the `[targets.<id>]` key).
    pub target: Arc<str>,
    pub plugin: Arc<str>,
    /// Ids of the files the declaration was written to; see [`EmitLedger::files_of`].
    files: Vec<FileId>,
    pub scope: Scope,
    /// The emitted name, exactly as written (a dotted key for nested scopes).
    pub name: String,
    /// The expression a consumer would use, when the declaration is addressable.
    pub access: Option<String>,
    pub path: TokenPath,
    /// Contexts the declaration was written for, sorted; `""` is the base / default output.
    pub contexts: Vec<Arc<str>>,
    nested_access: Option<NestedAccess>,
    role: Option<RoleFacts>,
}

impl EmitRecord {
    /// `true` when the declaration exists in the base (context-free) output.
    #[must_use]
    pub fn is_base(&self) -> bool {
        self.contexts.iter().any(|c| c.is_empty())
    }
}

/// Per-token CSS custom property names of one stylesheet target; see [`EmitLedger::css_names`].
pub struct CssNames<'a> {
    target: Option<&'a str>,
    by_path: BTreeMap<&'a TokenPath, Vec<&'a EmitRecord>>,
}

impl<'a> CssNames<'a> {
    /// Every token the target declares a custom property for.
    pub fn paths(&self) -> impl Iterator<Item = &'a TokenPath> + '_ {
        self.by_path.keys().copied()
    }

    /// Every declaration of `path`, in emission order.
    #[must_use]
    pub fn records(&self, path: &TokenPath) -> &[&'a EmitRecord] {
        self.by_path.get(path).map_or(&[], Vec::as_slice)
    }

    /// The id of the target the names come from, when any target declared custom properties.
    #[must_use]
    pub fn target(&self) -> Option<&'a str> {
        self.target
    }

    /// The property `path` is declared as for the context described by `wanted` (see
    /// [`pick_for_context`]); `None` when the target does not emit the token there.
    #[must_use]
    pub fn get(&self, path: &TokenPath, wanted: &[&str], prefer_base: bool) -> Option<&'a str> {
        let records = self.by_path.get(path)?;
        pick_for_context(records.iter().copied(), wanted, prefer_base).map(|r| r.name.as_str())
    }

    /// The property `path` is declared as *for* the non-default context described by
    /// `wanted`; `None` when the target writes no declaration of the token for that context,
    /// so the context shows whatever the base declaration holds.
    #[must_use]
    pub fn get_for_context(&self, path: &TokenPath, wanted: &[&str]) -> Option<&'a str> {
        let declared_for = |r: &&&EmitRecord| {
            r.contexts
                .iter()
                .any(|c| !c.is_empty() && c.split(',').all(|part| wanted.contains(&part)))
        };
        let records = self.by_path.get(path)?;
        let contextual = records.iter().filter(declared_for).copied();
        pick_for_context(contextual, wanted, false).map(|r| r.name.as_str())
    }
}

/// Picks the declaration that applies to one displayed / requested context.
///
/// `wanted` lists the context's parts exactly as generators label them: `axis=value`, plus
/// the bare value for generators that record bare mode names. A bare value never matches an
/// `axis=value` label, so two axes that share a context name stay apart. A record written
/// for a context applies when every part of that context is wanted; the base declaration
/// applies everywhere it exists. `prefer_base` (the default context) takes the base
/// declaration first.
pub fn pick_for_context<'a>(
    records: impl Iterator<Item = &'a EmitRecord>,
    wanted: &[&str],
    prefer_base: bool,
) -> Option<&'a EmitRecord> {
    let part_wanted = |part: &str| wanted.contains(&part);
    let mut base = None;
    let mut contextual: Option<(usize, &EmitRecord)> = None;
    for record in records {
        if base.is_none() && record.is_base() {
            base = Some(record);
        }
        let parts = record
            .contexts
            .iter()
            .filter(|c| !c.is_empty() && c.split(',').all(part_wanted))
            .map(|c| c.split(',').count())
            .max();
        if let Some(parts) = parts
            && contextual.is_none_or(|(best, _)| parts > best)
        {
            contextual = Some((parts, record));
        }
    }
    let contextual = contextual.map(|(_, r)| r);
    if prefer_base {
        base.or(contextual)
    } else {
        contextual.or(base)
    }
}

/// A target that ran while the ledger was capturing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerTarget {
    pub id: String,
    pub plugin: String,
}

#[derive(Debug, Clone)]
struct Reserved {
    target: String,
    plugin: String,
    file: FileId,
    scope: Scope,
    name: String,
    what: String,
    /// The resolver context the name was generated from; `None` for a fixed helper.
    owner: Option<String>,
}

impl Reserved {
    fn describe(&self) -> String {
        match &self.owner {
            Some(context) => format!("context '{context}' ({})", self.what),
            None => self.what.clone(),
        }
    }
}

#[derive(Debug, Clone)]
struct Writer {
    target: String,
    plugin: String,
    group: Option<String>,
    file: PathBuf,
    sample: Option<TokenPath>,
}

/// What kind of data loss a [`Collision`] describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CollisionKind {
    /// Two token paths declare the same name in one scope.
    Name,
    /// A leaf and a group occupy the same nested key.
    LeafGroup,
    /// A token name equals a helper name the generator emits itself.
    Reserved,
    /// Two identifiers the generator derives itself (from context names, or a context name
    /// and a fixed helper) are one name in one scope.
    Generated,
    /// Two writers produce the same output file.
    File,
}

/// One genuine collision found by [`EmitLedger::check`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Collision {
    pub kind: CollisionKind,
    pub target: String,
    pub plugin: String,
    pub file: PathBuf,
    pub scope: String,
    pub name: String,
    /// The token paths involved (two for name / leaf-group collisions).
    pub paths: Vec<String>,
    /// Extra context: the reserved helper, or the other writer of a file.
    pub detail: String,
    /// The target was not written by the user (zero-config defaults), so there is no
    /// `[targets.<id>]` table to point at.
    pub implicit_target: bool,
    /// The output came from a one-off export (`kento export`), which has no target table and
    /// no `exclude`.
    pub standalone: bool,
}

impl fmt::Display for Collision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            target,
            plugin,
            scope,
            name,
            detail,
            ..
        } = self;
        let file = self.file.display();
        let first = self.paths.first().map_or("", String::as_str);
        let second = self.paths.get(1).map_or("", String::as_str);
        let (exclude, exclude_one, exclude_side) = if self.standalone {
            (
                "Rename one of them.".to_owned(),
                "Rename the token.".to_owned(),
                "Rename one of them.".to_owned(),
            )
        } else if self.implicit_target {
            let why = format!(
                "Rename one of them. (Target '{target}' is a default target, used because no \
                 kento.toml configures targets; to exclude a token instead, create a kento.toml \
                 that declares [targets.{target}] and list the token under its `exclude`.)"
            );
            (
                why.clone(),
                why.replacen("Rename one of them", "Rename the token", 1),
                why,
            )
        } else {
            (
                format!(
                    "Rename one of them, or add one to `exclude` under [targets.{target}] in \
                     kento.toml."
                ),
                format!(
                    "Rename the token, or add it to `exclude` under [targets.{target}] in \
                     kento.toml."
                ),
                format!(
                    "Give each a distinct `output`, or use `exclude` under [targets.{target}] in \
                     kento.toml to drop one side."
                ),
            )
        };
        match self.kind {
            CollisionKind::Name => write!(
                f,
                "tokens '{first}' and '{second}' both emit '{name}' in {scope} \
                 (target '{target}' [{plugin}], file '{file}'); one would overwrite the other. {exclude}"
            ),
            CollisionKind::LeafGroup => {
                write!(
                    f,
                    "tokens '{first}' and '{second}' collide at nested key '{name}' in {scope} \
                     (target '{target}' [{plugin}], file '{file}'): {detail}. {exclude}"
                )?;
                // A `$root` token written at its group's key, in a format where a token
                // cannot also be a group: the export can write it as a child instead.
                let root_at_group = [first, second]
                    .iter()
                    .any(|path| path.strip_suffix(".$root") == Some(name.as_str()));
                if plugin == "tokens-studio" && root_at_group {
                    if self.standalone {
                        write!(
                            f,
                            " Or export with a root key (`--root-key DEFAULT`) to write each \
                             `$root` token as a child of its group ('{name}.DEFAULT'); import \
                             the document with the same key to get `$root` back."
                        )?;
                    } else {
                        write!(
                            f,
                            " Or set `root_key = \"DEFAULT\"` under [targets.{target}] to write \
                             each `$root` token as a child of its group ('{name}.DEFAULT')."
                        )?;
                    }
                }
                Ok(())
            }
            CollisionKind::Reserved => write!(
                f,
                "token '{first}' emits '{name}' in {scope} (target '{target}' [{plugin}], file '{file}'), \
                 which is reserved for {detail}. {exclude_one}"
            ),
            CollisionKind::Generated => write!(
                f,
                "generated name '{name}' is declared twice in {scope} (target '{target}' \
                 [{plugin}], file '{file}'): by {detail}; one would replace or clash with the \
                 other. Rename one of the contexts (`exclude` cannot help: the name comes from \
                 the resolver's context names, not from a token)."
            ),
            CollisionKind::File => {
                write!(f, "output file '{file}' is written twice: by {detail}")?;
                if !first.is_empty() && !second.is_empty() {
                    write!(f, " (tokens '{first}' and '{second}')")?;
                }
                write!(
                    f,
                    "; the second write would replace the first ({scope}). {exclude_side}"
                )
            }
        }
    }
}

/// Every collision of a failed build, in a stable order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollisionReport(pub Vec<Collision>);

impl CollisionReport {
    /// Marks every collision as coming from default targets the user never configured, so
    /// the messages explain that instead of pointing at a `[targets.<id>]` table.
    #[must_use]
    pub fn for_implicit_targets(mut self) -> Self {
        for collision in &mut self.0 {
            collision.implicit_target = true;
        }
        self
    }

    /// Marks every collision as coming from a one-off export, which has no `[targets.<id>]`
    /// table to add an `exclude` to.
    #[must_use]
    pub fn for_standalone_export(mut self) -> Self {
        for collision in &mut self.0 {
            collision.standalone = true;
        }
        self
    }
}

impl fmt::Display for CollisionReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} output collision(s); no files were written:",
            self.0.len()
        )?;
        for (idx, collision) in self.0.iter().enumerate() {
            if idx > 0 {
                writeln!(f)?;
            }
            write!(f, "  - {collision}")?;
        }
        Ok(())
    }
}

/// Scopes are keyed without the file: a per-file scope is "the same label in each file", and a
/// record lists the files it was written to. Split targets repeat thousands of declarations
/// across thousands of files, so one record per (file, name) would not fit in memory.
type ScopeKey = (String, Scope);
type ScopeId = u32;
type FileId = u32;

/// The record of everything the built-in generators emitted during one build.
#[derive(Debug, Default)]
pub struct EmitLedger {
    records: Vec<EmitRecord>,
    /// Every distinct scope seen, indexed by `ScopeId`.
    scopes: Vec<ScopeKey>,
    /// The two scopes recorded into most recently.
    recent: [ScopeId; 2],
    scope_ids: BTreeMap<ScopeKey, ScopeId>,
    files: Vec<Arc<Path>>,
    file_ids: BTreeMap<Arc<Path>, FileId>,
    /// `(scope, exact name)` -> indices into `records`.
    by_name: BTreeMap<(ScopeId, String), Vec<usize>>,
    reserved: Vec<Reserved>,
    writers: Vec<Writer>,
    targets: Vec<LedgerTarget>,
    /// Collisions observed while a generator restructured its own output.
    observed: Vec<Collision>,
    /// A group that a generator moved as if it were a leaf, waiting for the token that caused it.
    displaced: Option<(ScopeId, FileId, String, TokenPath)>,
    roles_seen: Vec<RoleSeen>,
    unplaced: Vec<Unplaced>,
    /// `(target, path)` of every entry in `unplaced`.
    unplaced_seen: BTreeSet<(Arc<str>, TokenPath)>,
}

/// A token a generator was handed for a context but has no declaration to write it in: its
/// format declares every token from the default context (`defineVars`, a theme contract,
/// `tokens`), and this one exists only in another context. See [`unplaced`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unplaced {
    pub target: Arc<str>,
    pub plugin: Arc<str>,
    pub path: TokenPath,
    /// The context that defines the token, as the generator labels it.
    pub context: Arc<str>,
    /// What the format would have needed, completing "... has no <needs> to hold it" (for
    /// [`UnplacedWhy::Contested`]: the one place two contexts are both written to).
    pub needs: &'static str,
    pub why: UnplacedWhy,
}

/// Why a generator has nowhere to write a token for a context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnplacedWhy {
    /// The default context does not have the token.
    Undeclared,
    /// The default context has the token as something else; the payload names what it is in
    /// the context (`"color"`).
    DefaultType(&'static str),
    /// Another context, named here, already wrote a different value to the same place.
    Contested(Arc<str>),
}

fn scope_key(target: &str, scope: &Scope) -> ScopeKey {
    (target.to_owned(), scope.clone())
}

impl EmitLedger {
    /// Every token a role-aware generator wrote, per mode, in emission order.
    #[must_use]
    pub fn roles_seen(&self) -> &[RoleSeen] {
        &self.roles_seen
    }

    /// Every token a generator could not place, in emission order.
    #[must_use]
    pub fn unplaced(&self) -> &[Unplaced] {
        &self.unplaced
    }

    /// Every record, in emission order.
    #[must_use]
    pub fn records(&self) -> &[EmitRecord] {
        &self.records
    }

    /// Every target that generated while this ledger was capturing, in build order.
    #[must_use]
    pub fn targets(&self) -> &[LedgerTarget] {
        &self.targets
    }

    /// The output files a record's declaration was written to, in emission order.
    pub fn files_of<'a>(&'a self, record: &'a EmitRecord) -> impl Iterator<Item = &'a Path> + 'a {
        record.files.iter().map(|&id| &*self.files[id as usize])
    }

    /// Records for one token path.
    pub fn records_for<'a>(
        &'a self,
        path: &'a TokenPath,
    ) -> impl Iterator<Item = &'a EmitRecord> + 'a {
        self.records.iter().filter(move |r| &r.path == path)
    }

    /// The CSS custom properties of the first target that declares any (preferring a `css`
    /// target, then build order), indexed for per-context lookup.
    #[must_use]
    pub fn css_names(&self) -> CssNames<'_> {
        let owner = self
            .records
            .iter()
            .filter(|r| &*r.scope.label == CSS_CUSTOM_PROPERTIES)
            .min_by_key(|r| &*r.plugin != "css")
            .map(|r| &r.target);
        let mut by_path: BTreeMap<&TokenPath, Vec<&EmitRecord>> = BTreeMap::new();
        for r in &self.records {
            if Some(&r.target) == owner && &*r.scope.label == CSS_CUSTOM_PROPERTIES {
                by_path.entry(&r.path).or_default().push(r);
            }
        }
        CssNames {
            target: owner.map(|t| &**t),
            by_path,
        }
    }

    pub(crate) fn add_target(&mut self, id: &str, plugin: &str) {
        if !self.targets.iter().any(|t| t.id == id) {
            self.targets.push(LedgerTarget {
                id: id.to_owned(),
                plugin: plugin.to_owned(),
            });
        }
    }

    /// Notes that `file` is produced by `target` (optionally one split group of it).
    pub(crate) fn add_writer(
        &mut self,
        target: &str,
        plugin: &str,
        group: Option<&str>,
        file: &Path,
        sample: Option<&TokenPath>,
    ) {
        self.writers.push(Writer {
            target: target.to_owned(),
            plugin: plugin.to_owned(),
            group: group.map(ToOwned::to_owned),
            file: file.to_path_buf(),
            sample: sample.cloned(),
        });
    }

    /// The id of a scope, if anything was recorded in it.
    fn scope_id(&self, target: &str, scope: &Scope) -> Option<ScopeId> {
        // Generators write long runs into one or two scopes; skip building a key for those.
        let hit = self.recent.iter().copied().find(|&id| {
            self.scopes
                .get(id as usize)
                .is_some_and(|known| known.0 == target && known.1 == *scope)
        });
        if hit.is_some() {
            return hit;
        }
        self.scope_ids.get(&scope_key(target, scope)).copied()
    }

    fn intern_scope(&mut self, target: &str, scope: &Scope) -> ScopeId {
        if let Some(id) = self.scope_id(target, scope) {
            return id;
        }
        let key = scope_key(target, scope);
        let id = ScopeId::try_from(self.scopes.len()).unwrap_or(ScopeId::MAX);
        self.scopes.push(key.clone());
        self.scope_ids.insert(key, id);
        id
    }

    fn intern_file(&mut self, file: &Arc<Path>) -> FileId {
        if let Some(last) = self.files.last()
            && (Arc::ptr_eq(last, file) || last.as_os_str() == file.as_os_str())
        {
            return FileId::try_from(self.files.len() - 1).unwrap_or(FileId::MAX);
        }
        if let Some(&id) = self.file_ids.get(file) {
            return id;
        }
        let id = FileId::try_from(self.files.len()).unwrap_or(FileId::MAX);
        self.files.push(Arc::clone(file));
        self.file_ids.insert(Arc::clone(file), id);
        id
    }

    fn file_path(&self, id: FileId) -> PathBuf {
        self.files
            .get(id as usize)
            .map_or_else(PathBuf::new, |f| f.to_path_buf())
    }

    /// Adds `other`'s files and contexts to record `idx` (the same declaration seen again).
    fn merge_into(&mut self, idx: usize, files: &[FileId], contexts: &[Arc<str>]) {
        let rec = &mut self.records[idx];
        for &file in files {
            if rec.files.last() != Some(&file) {
                rec.files.push(file);
            }
        }
        for context in contexts {
            if let Err(at) = rec.contexts.binary_search(context) {
                rec.contexts.insert(at, Arc::clone(context));
            }
        }
    }

    /// Moves the record's role facts, if any, into [`Self::roles_seen`] for `context`.
    fn see(&mut self, rec: &mut EmitRecord, context: &Arc<str>) {
        if let Some((token_type, role, changes)) = rec.role.take() {
            self.roles_seen.push(RoleSeen {
                target: rec.target.clone(),
                path: rec.path.clone(),
                token_type,
                role,
                context: context.clone(),
                changes,
            });
        }
    }

    fn push(&mut self, mut rec: EmitRecord, file: &Arc<Path>, context: Arc<str>) {
        self.see(&mut rec, &context);
        let key = self.intern_scope(&rec.target, &rec.scope);
        let file = self.intern_file(file);
        if self.recent[0] != key {
            self.recent = [key, self.recent[0]];
        }
        if let Some((d_key, d_file, d_name, d_path)) = self.displaced.take() {
            if d_key == key && d_file == file && d_path != rec.path {
                self.observed.push(Collision::for_record(
                    CollisionKind::LeafGroup,
                    &rec,
                    self.file_path(file),
                    d_name,
                    vec![d_path.as_str().to_owned(), rec.path.as_str().to_owned()],
                    "the group was mistaken for a leaf value and moved, so the first \
                     token no longer resolves"
                        .to_owned(),
                ));
            } else {
                self.displaced = Some((d_key, d_file, d_name, d_path));
            }
        }
        if let Some(slot) = self.by_name.get_mut(&(key, rec.name.clone())) {
            if let Some(&idx) = slot.iter().find(|&&i| self.records[i].path == rec.path) {
                self.merge_into(idx, &[file], &[context]);
                return;
            }
            slot.push(self.records.len());
        } else {
            self.by_name
                .insert((key, rec.name.clone()), vec![self.records.len()]);
        }
        // Share the interned scope label instead of keeping one allocation per record.
        rec.scope.label = Arc::clone(&self.scopes[key as usize].1.label);
        rec.files.push(file);
        rec.contexts.push(context);
        self.records.push(rec);
    }

    /// Renames record `idx` to `to` for `file` only, and files it under its new name.
    fn rename_in_file(&mut self, key: ScopeId, idx: usize, file: FileId, to: &str) -> bool {
        let stays = if self.records[idx].files.len() > 1 {
            // The same declaration keeps its old name in the other files it was written to.
            let rec = &mut self.records[idx];
            if rec.files.last() != Some(&file) {
                return true;
            }
            rec.files.pop();
            let mut moved = rec.clone();
            moved.files = vec![file];
            self.records.push(moved);
            true
        } else {
            false
        };
        let idx = if stays { self.records.len() - 1 } else { idx };
        let rec = &mut self.records[idx];
        to.clone_into(&mut rec.name);
        if let Some(f) = rec.nested_access {
            rec.access = Some(f(&rec.scope.label, to));
        }
        let path = rec.path.clone();
        let existing = self
            .by_name
            .get(&(key, to.to_owned()))
            .and_then(|slot| slot.iter().copied().find(|&j| self.records[j].path == path));
        match existing {
            // Already known under the new name (another context or file): fold into it.
            Some(j) if j != idx && idx + 1 == self.records.len() => {
                if let Some(rec) = self.records.pop() {
                    self.merge_into(j, &rec.files, &rec.contexts);
                }
            }
            _ => self
                .by_name
                .entry((key, to.to_owned()))
                .or_default()
                .push(idx),
        }
        stays
    }

    /// A generator moved whatever sat at nested key `from` to `to` (leaf promotion).
    fn relocate(&mut self, target: &str, file: &Arc<Path>, scope: &Scope, from: &str, to: &str) {
        let Some(key) = self.scope_id(target, scope) else {
            return;
        };
        let file = self.intern_file(file);
        let in_file = |ledger: &Self, i: usize| ledger.records[i].files.contains(&file);
        // A leaf of the same name in another file says nothing about this one.
        let direct_hit = self
            .by_name
            .get(&(key, from.to_owned()))
            .is_some_and(|idxs| idxs.iter().any(|&i| in_file(self, i)));
        if direct_hit && let Some(idxs) = self.by_name.remove(&(key, from.to_owned())) {
            let mut kept = Vec::new();
            for i in idxs {
                if !in_file(self, i) || self.rename_in_file(key, i, file, to) {
                    kept.push(i);
                }
            }
            if !kept.is_empty() {
                self.by_name.insert((key, from.to_owned()), kept);
            }
            return;
        }
        // Nothing is recorded at `from` itself: the generator treated a *group* as a leaf.
        let prefix = format!("{from}.");
        let moved: Vec<String> = self
            .by_name
            .range((key, prefix.clone())..)
            .take_while(|((k, name), _)| *k == key && name.starts_with(&prefix))
            .map(|((_, name), _)| name.clone())
            .collect();
        for old in moved {
            let Some(idxs) = self.by_name.remove(&(key, old.clone())) else {
                continue;
            };
            let new_name = format!("{to}{}", &old[from.len()..]);
            let mut kept = Vec::new();
            for i in idxs {
                if !in_file(self, i) {
                    kept.push(i);
                    continue;
                }
                if self.displaced.is_none() {
                    self.displaced =
                        Some((key, file, from.to_owned(), self.records[i].path.clone()));
                }
                if self.rename_in_file(key, i, file, &new_name) {
                    kept.push(i);
                }
            }
            if !kept.is_empty() {
                self.by_name.insert((key, old), kept);
            }
        }
    }

    /// A file both records were written to (any file when the scope spans the target).
    fn shared_file(a: &EmitRecord, b: &EmitRecord) -> Option<FileId> {
        if !a.scope.per_file {
            return b.files.first().or(a.files.first()).copied();
        }
        let seen: BTreeSet<FileId> = a.files.iter().copied().collect();
        b.files.iter().copied().find(|f| seen.contains(f))
    }

    /// Runs every check over what was emitted. An empty result means nothing was lost.
    #[must_use]
    pub fn check(&self) -> Vec<Collision> {
        let mut out: BTreeSet<Collision> = self.observed.iter().cloned().collect();
        self.check_name_collisions(&mut out);
        self.check_leaf_group_collisions(&mut out);
        self.check_leaf_markers(&mut out);
        self.check_reserved_keys(&mut out);
        self.check_reserved_helpers(&mut out);
        self.check_generated_collisions(&mut out);
        self.check_file_collisions(&mut out);
        out.into_iter().collect()
    }

    fn scope_of(&self, id: ScopeId) -> &Scope {
        &self.scopes[id as usize].1
    }

    /// 1. Same (normalised) name, same scope, different token paths, in one file.
    fn check_name_collisions(&self, out: &mut BTreeSet<Collision>) {
        let mut by_norm: BTreeMap<(ScopeId, String), Vec<usize>> = BTreeMap::new();
        for ((key, name), idxs) in &self.by_name {
            by_norm
                .entry((*key, self.scope_of(*key).normalize(name)))
                .or_default()
                .extend(idxs.iter().copied());
        }
        for idxs in by_norm.values() {
            let mut sorted = idxs.clone();
            sorted.sort_unstable();
            let hit = sorted.iter().enumerate().find_map(|(n, &i)| {
                let first = &self.records[i];
                sorted[n + 1..].iter().find_map(|&j| {
                    let other = &self.records[j];
                    (other.path != first.path)
                        .then(|| Self::shared_file(first, other).map(|f| (first, other, f)))
                        .flatten()
                })
            });
            if let Some((first, other, file)) = hit {
                let name = if first.name == other.name {
                    first.name.clone()
                } else {
                    format!("{}' / '{}", first.name, other.name)
                };
                out.insert(Collision::for_record(
                    CollisionKind::Name,
                    first,
                    self.file_path(file),
                    name,
                    vec![
                        first.path.as_str().to_owned(),
                        other.path.as_str().to_owned(),
                    ],
                    String::new(),
                ));
            }
        }
    }

    /// 2. A leaf whose key is also a group in the same nested scope (and file).
    fn check_leaf_group_collisions(&self, out: &mut BTreeSet<Collision>) {
        for ((key, name), idxs) in &self.by_name {
            if self.scope_of(*key).rule != NameRule::Nested {
                continue;
            }
            let prefix = format!("{name}.");
            let hit = self
                .by_name
                .range((*key, prefix.clone())..)
                .take_while(|((k, n), _)| k == key && n.starts_with(&prefix))
                .find_map(|((_, child), child_idxs)| {
                    idxs.iter().find_map(|&i| {
                        child_idxs.iter().find_map(|&j| {
                            let (leaf, below) = (&self.records[i], &self.records[j]);
                            Self::shared_file(leaf, below).map(|f| (leaf, below, child, f))
                        })
                    })
                });
            if let Some((leaf, below, child, file)) = hit {
                out.insert(Collision::for_record(
                    CollisionKind::LeafGroup,
                    leaf,
                    self.file_path(file),
                    name.clone(),
                    vec![
                        leaf.path.as_str().to_owned(),
                        below.path.as_str().to_owned(),
                    ],
                    format!(
                        "the first is written as a value at '{name}' and the second needs '{name}' \
                         to be a group (for '{child}'), so one replaces the other"
                    ),
                ));
            }
        }
    }

    /// 2b. A group that holds the framework's leaf marker next to other keys: the framework
    ///     reads the whole group as one leaf. Checked on the final shape, per file.
    fn check_leaf_markers(&self, out: &mut BTreeSet<Collision>) {
        for ((key, name), idxs) in &self.by_name {
            let Some(marker) = self.scope_of(*key).leaf_marker else {
                continue;
            };
            let segs: Vec<&str> = name.split('.').collect();
            for at in (1..segs.len()).filter(|&at| segs[at] == marker) {
                let group = segs[..at].join(".");
                let prefix = format!("{group}.");
                let hit = self
                    .by_name
                    .range((*key, prefix.clone())..)
                    .take_while(|((k, n), _)| k == key && n.starts_with(&prefix))
                    .filter(|((_, n), _)| n[prefix.len()..].split('.').next() != Some(marker))
                    .find_map(|(_, other_idxs)| {
                        idxs.iter().find_map(|&i| {
                            other_idxs.iter().find_map(|&j| {
                                let (holder, sibling) = (&self.records[i], &self.records[j]);
                                Self::shared_file(holder, sibling).map(|f| (holder, sibling, f))
                            })
                        })
                    });
                if let Some((holder, sibling, file)) = hit {
                    out.insert(Collision::for_record(
                        CollisionKind::LeafGroup,
                        holder,
                        self.file_path(file),
                        group.clone(),
                        vec![
                            holder.path.as_str().to_owned(),
                            sibling.path.as_str().to_owned(),
                        ],
                        format!(
                            "the first puts the key '{marker}' inside group '{group}', which makes \
                             the whole group read as a single value and hides the second"
                        ),
                    ));
                }
            }
        }
    }

    /// 2c. A key segment the consuming format reads itself, anywhere in a token's key.
    fn check_reserved_keys(&self, out: &mut BTreeSet<Collision>) {
        for ((key, name), idxs) in &self.by_name {
            let (reserved, meaning) = self.scope_of(*key).reserved_keys;
            let Some(segment) = name.split('.').find(|seg| reserved.contains(seg)) else {
                continue;
            };
            for rec in idxs.iter().map(|&i| &self.records[i]) {
                let Some(&file) = rec.files.first() else {
                    continue;
                };
                out.insert(Collision::for_record(
                    CollisionKind::Reserved,
                    rec,
                    self.file_path(file),
                    segment.to_owned(),
                    vec![rec.path.as_str().to_owned()],
                    meaning.to_owned(),
                ));
            }
        }
    }

    /// 3. Token names that equal a helper the generator emits itself.
    fn check_reserved_helpers(&self, out: &mut BTreeSet<Collision>) {
        let mut helper_hits: BTreeMap<(ScopeId, String), Vec<usize>> = BTreeMap::new();
        for res in &self.reserved {
            let Some(key) = self.scope_id(&res.target, &res.scope) else {
                continue;
            };
            let wanted = res.scope.normalize(&res.name);
            let hits = helper_hits.entry((key, wanted.clone())).or_insert_with(|| {
                self.by_name
                    .range((key, String::new())..)
                    .take_while(|((k, _), _)| *k == key)
                    .filter(|((_, name), _)| res.scope.normalize(name) == wanted)
                    .flat_map(|(_, idxs)| idxs.iter().copied())
                    .collect()
            });
            let hit = hits
                .iter()
                .map(|&i| &self.records[i])
                .find(|rec| !res.scope.per_file || rec.files.contains(&res.file));
            if let Some(rec) = hit {
                out.insert(Collision::for_record(
                    CollisionKind::Reserved,
                    rec,
                    self.file_path(res.file),
                    rec.name.clone(),
                    vec![rec.path.as_str().to_owned()],
                    res.what.clone(),
                ));
            }
        }
    }

    /// 3b. Names the generator derives itself (per-context declarations, condition keys,
    ///     fixed helpers): two different owners of one name in one scope.
    fn check_generated_collisions(&self, out: &mut BTreeSet<Collision>) {
        let mut generated: BTreeMap<(&str, &Scope, Option<FileId>, String), Vec<&Reserved>> =
            BTreeMap::new();
        for res in &self.reserved {
            let file = res.scope.per_file.then_some(res.file);
            generated
                .entry((
                    &res.target,
                    &res.scope,
                    file,
                    res.scope.normalize(&res.name),
                ))
                .or_default()
                .push(res);
        }
        for group in generated.values() {
            let Some(first) = group.iter().find(|r| r.owner.is_some()) else {
                // Fixed helpers are the generator's own, constant text.
                continue;
            };
            let Some(other) = group.iter().find(|r| r.owner != first.owner) else {
                continue;
            };
            let name = if first.name == other.name {
                first.name.clone()
            } else {
                format!("{}' / '{}", first.name, other.name)
            };
            out.insert(Collision {
                kind: CollisionKind::Generated,
                target: first.target.clone(),
                plugin: first.plugin.clone(),
                file: self.file_path(first.file),
                scope: first.scope.label.to_string(),
                name,
                paths: Vec::new(),
                detail: format!("{} and by {}", first.describe(), other.describe()),
                implicit_target: false,
                standalone: false,
            });
        }
    }

    /// 4. Two writers of one output file, by spelling. Whether two different spellings
    ///    name one file is the filesystem's call: `write_outputs` asks it before writing.
    fn check_file_collisions(&self, out: &mut BTreeSet<Collision>) {
        let mut by_file: BTreeMap<PathBuf, Vec<&Writer>> = BTreeMap::new();
        for w in &self.writers {
            by_file.entry(lexical_path(&w.file)).or_default().push(w);
        }
        for writers in by_file.values() {
            if let [first, second, ..] = writers.as_slice() {
                out.insert(file_collision(first, second));
            }
        }
    }

    /// The collision between the writers of `first` and `second`, which the filesystem
    /// reported to be one file.
    pub(crate) fn same_file_collision(&self, first: &Path, second: &Path) -> Collision {
        let writer = |file: &Path| {
            self.writers
                .iter()
                .find(|w| w.file == file)
                .cloned()
                .unwrap_or_else(|| Writer {
                    target: "?".to_owned(),
                    plugin: "?".to_owned(),
                    group: None,
                    file: file.to_path_buf(),
                    sample: None,
                })
        };
        file_collision(&writer(first), &writer(second))
    }
}

impl Collision {
    fn for_record(
        kind: CollisionKind,
        rec: &EmitRecord,
        file: PathBuf,
        name: String,
        paths: Vec<String>,
        detail: String,
    ) -> Self {
        Self {
            kind,
            target: rec.target.to_string(),
            plugin: rec.plugin.to_string(),
            file,
            scope: rec.scope.label.to_string(),
            name,
            paths,
            detail,
            implicit_target: false,
            standalone: false,
        }
    }
}

fn file_collision(first: &Writer, second: &Writer) -> Collision {
    let file = first.file.as_path();
    let describe = |w: &Writer| match &w.group {
        Some(g) => format!("target '{}' [{}] (split group '{g}')", w.target, w.plugin),
        None => format!("target '{}' [{}]", w.target, w.plugin),
    };
    let paths = match (&first.sample, &second.sample) {
        (Some(a), Some(b)) if a != b => vec![a.as_str().to_owned(), b.as_str().to_owned()],
        _ => Vec::new(),
    };
    Collision {
        kind: CollisionKind::File,
        target: first.target.clone(),
        plugin: first.plugin.clone(),
        file: file.to_path_buf(),
        scope: match (&first.group, &second.group) {
            (Some(a), Some(b)) if a != b => {
                format!("split groups '{a}' and '{b}' share a file name")
            }
            _ => "output files".to_owned(),
        },
        name: file.display().to_string(),
        paths,
        detail: if first.file == second.file {
            format!("{} and by {}", describe(first), describe(second))
        } else {
            format!(
                "{} and, as '{}', by {}",
                describe(first),
                second.file.display(),
                describe(second)
            )
        },
        implicit_target: false,
        standalone: false,
    }
}

/// The spelling two outputs are compared by before anything is written.
///
/// With a filesystem, a relative path is anchored to the working directory and `.` is
/// dropped; `..` stays, because what it leaves depends on symlinks, and `write_outputs` gets
/// that answer from the filesystem. Without one (WASM) there are no symlinks and no later
/// check, so `..` is collapsed here.
fn lexical_path(file: &Path) -> PathBuf {
    if cfg!(target_arch = "wasm32") {
        return collapse_dots(file, true);
    }
    match std::env::current_dir() {
        Ok(cwd) if file.is_relative() => collapse_dots(&cwd.join(file), false),
        _ => collapse_dots(file, false),
    }
}

/// Drops `.` and, with `parents`, resolves `..` against the name before it. A leading `..`
/// with nothing before it is kept; at a root it is dropped.
fn collapse_dots(path: &Path, parents: bool) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if parents => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(".."),
            },
            other => out.push(other),
        }
    }
    out
}

struct Active {
    ledger: EmitLedger,
    target: Arc<str>,
    plugin: Arc<str>,
    file: Arc<Path>,
    context: Arc<str>,
    held: Option<Vec<(EmitRecord, Arc<str>)>>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

struct Restore(Option<Active>);

impl Drop for Restore {
    fn drop(&mut self) {
        let prev = self.0.take();
        ACTIVE.with(|a| *a.borrow_mut() = prev);
    }
}

/// Runs `f` with a fresh ledger capturing every [`record`] made on this thread.
pub fn capture<R>(f: impl FnOnce() -> R) -> (R, EmitLedger) {
    let prev = ACTIVE.with(|a| {
        a.borrow_mut().replace(Active {
            ledger: EmitLedger::default(),
            target: Arc::from(""),
            plugin: Arc::from(""),
            file: Arc::from(Path::new("")),
            context: Arc::from(""),
            held: None,
        })
    });
    let restore = Restore(prev);
    let result = f();
    let mine = ACTIVE.with(|a| a.borrow_mut().take());
    drop(restore);
    (result, mine.map_or_else(EmitLedger::default, |a| a.ledger))
}

fn with_active<R>(f: impl FnOnce(&mut Active) -> R) -> Option<R> {
    ACTIVE.with(|a| a.borrow_mut().as_mut().map(f))
}

/// Declares which target (and default output file) subsequent records belong to.
pub(crate) fn begin_target(id: &str, plugin: &str, file: &Path) {
    with_active(|a| {
        a.target = Arc::from(id);
        a.plugin = Arc::from(plugin);
        a.file = Arc::from(file);
        a.context = Arc::from("");
        a.ledger.add_target(id, plugin);
    });
}

/// Notes that a configured target took part in the build even if it generated nothing.
pub(crate) fn declare_target(id: &str, plugin: &str) {
    with_active(|a| a.ledger.add_target(id, plugin));
}

/// Runs `f` with records attributed to resolver context `label` (e.g. `theme=dark`).
pub(crate) fn in_context<R>(label: &str, f: impl FnOnce() -> R) -> R {
    let prev = with_active(|a| std::mem::replace(&mut a.context, Arc::from(label)));
    let result = f();
    if let Some(prev) = prev {
        with_active(|a| a.context = prev);
    }
    result
}

/// Runs `f` with records attributed to `file` instead of the target's main output.
pub(crate) fn in_file<R>(file: &Path, f: impl FnOnce() -> R) -> R {
    let prev = with_active(|a| std::mem::replace(&mut a.file, Arc::from(file)));
    let result = f();
    if let Some(prev) = prev {
        with_active(|a| a.file = prev);
    }
    result
}

/// Preserve the same context labels as rendering an independent CSS combination.
pub(crate) fn record_css_union(labels: &[String]) {
    with_active(|a| {
        let context: Arc<str> = Arc::from(labels.join(","));
        for record in &mut a.ledger.records {
            if record.target == a.target
                && &*record.scope.label == CSS_CUSTOM_PROPERTIES
                && record
                    .contexts
                    .iter()
                    .any(|c| labels.iter().any(|label| label == &**c))
                && let Err(at) = record.contexts.binary_search(&context)
            {
                record.contexts.insert(at, context.clone());
            }
        }
    });
}

/// Records one declaration for `path`. `emit` only runs while a ledger is capturing.
pub(crate) fn record(path: &TokenPath, emit: impl FnOnce() -> Emit) {
    with_active(|a| {
        let emit = emit();
        let context = emit.context.unwrap_or_else(|| a.context.clone());
        let rec = EmitRecord {
            target: a.target.clone(),
            plugin: a.plugin.clone(),
            files: Vec::new(),
            scope: emit.scope,
            name: emit.name,
            access: emit.access,
            path: path.clone(),
            contexts: Vec::new(),
            nested_access: emit.nested_access,
            role: emit.role,
        };
        match &mut a.held {
            Some(held) => held.push((rec, context)),
            None => a.ledger.push(rec, &a.file, context),
        }
    });
}

/// Notes a token written for `context` without a declaration of its own (a mode value of a
/// declaration recorded elsewhere). See [`RoleSeen`].
pub(crate) fn role_seen(
    path: &TokenPath,
    context: &str,
    token_type: Option<TokenType>,
    role: TokenRole,
    changes: bool,
) {
    with_active(|a| {
        a.ledger.roles_seen.push(RoleSeen {
            target: a.target.clone(),
            path: path.clone(),
            token_type,
            role,
            context: Arc::from(context),
            changes,
        });
    });
}

/// Notes that the generator leaves `path` out for `context` because its format has no
/// declaration for a token the default context lacks. The build reports it instead of
/// dropping the token or writing a reference to nothing.
pub(crate) fn unplaced(path: &TokenPath, context: &str, needs: &'static str) {
    unplaced_because(path, context, needs, UnplacedWhy::Undeclared);
}

/// [`unplaced`], for a token the default context does have: see [`UnplacedWhy`].
pub(crate) fn unplaced_because(
    path: &TokenPath,
    context: &str,
    needs: &'static str,
    why: UnplacedWhy,
) {
    with_active(|a| {
        let first = a
            .ledger
            .unplaced_seen
            .insert((a.target.clone(), path.clone()));
        if first {
            a.ledger.unplaced.push(Unplaced {
                target: a.target.clone(),
                plugin: a.plugin.clone(),
                path: path.clone(),
                context: Arc::from(context),
                needs,
                why,
            });
        }
    });
}

/// Runs `f` and returns what it reported through [`unplaced`], for callers outside a build
/// (which has its own ledger to read). Inside a capture the entries also stay in that ledger.
pub(crate) fn unplaced_during<R>(f: impl FnOnce() -> R) -> (R, Vec<Unplaced>) {
    let outer = with_active(|a| {
        (
            std::mem::take(&mut a.ledger.unplaced),
            std::mem::take(&mut a.ledger.unplaced_seen),
        )
    });
    let Some((before, seen_before)) = outer else {
        let (result, ledger) = capture(f);
        return (result, ledger.unplaced);
    };
    let result = f();
    let during = with_active(|a| {
        let during = std::mem::replace(&mut a.ledger.unplaced, before);
        a.ledger.unplaced_seen = seen_before;
        for entry in &during {
            if a.ledger
                .unplaced_seen
                .insert((entry.target.clone(), entry.path.clone()))
            {
                a.ledger.unplaced.push(entry.clone());
            }
        }
        during
    });
    (result, during.unwrap_or_default())
}

/// Records made inside `f` are returned instead of entering the ledger, for generators that
/// compute a full set of entries and only write some of them. Pass the survivors to [`commit`].
pub(crate) fn hold<R>(f: impl FnOnce() -> R) -> (R, Held) {
    let prev = with_active(|a| a.held.replace(Vec::new()));
    let result = f();
    let held = with_active(|a| std::mem::replace(&mut a.held, prev.flatten())).flatten();
    (result, Held(held.unwrap_or_default()))
}

/// Records computed under [`hold`] that are not in the ledger yet.
pub(crate) struct Held(Vec<(EmitRecord, Arc<str>)>);

impl Held {
    /// Emitted names that more than one token path asked for in one scope: whichever entry
    /// the generator kept, another was dropped, so these must reach the ledger even when the
    /// surviving entry is not written.
    pub(crate) fn contested(&self) -> BTreeSet<String> {
        let mut owners: BTreeMap<(&Scope, String), (&EmitRecord, bool)> = BTreeMap::new();
        for (rec, _) in &self.0 {
            owners
                .entry((&rec.scope, rec.scope.normalize(&rec.name)))
                .and_modify(|(first, contested)| *contested |= first.path != rec.path)
                .or_insert((rec, false));
        }
        let contested: BTreeSet<(&Scope, String)> = owners
            .into_iter()
            .filter_map(|(key, (_, contested))| contested.then_some(key))
            .collect();
        self.0
            .iter()
            .filter(|(rec, _)| contested.contains(&(&rec.scope, rec.scope.normalize(&rec.name))))
            .map(|(rec, _)| rec.name.clone())
            .collect()
    }
}

/// Enters the held records whose emitted name passes `written`, attributed to the current file.
pub(crate) fn commit(held: Held, written: impl Fn(&str) -> bool) {
    with_active(|a| {
        for (mut rec, context) in held.0 {
            if written(&rec.name) {
                // Held records were made before their context was entered.
                let seen_in = if context.is_empty() {
                    &a.context
                } else {
                    &context
                };
                a.ledger.see(&mut rec, seen_in);
                a.ledger.push(rec, &a.file, context);
            }
        }
    });
}

/// Declares a helper name the generator itself emits into `scope` of the current file.
pub(crate) fn reserve(reserved: impl FnOnce() -> (Scope, String, &'static str)) {
    declare(None, reserved);
}

/// Declares a name the generator emits into `scope` of the current file because resolver
/// context `context` exists (a theme instance, a mixin, a condition key). Two contexts, or a
/// context and a fixed helper, that produce one name are a collision; so is a token that
/// takes the name. Call it where the name is written.
pub(crate) fn reserve_for(context: &str, reserved: impl FnOnce() -> (Scope, String, &'static str)) {
    declare(Some(context), reserved);
}

fn declare(owner: Option<&str>, reserved: impl FnOnce() -> (Scope, String, &'static str)) {
    with_active(|a| {
        let (scope, name, what) = reserved();
        let file = a.ledger.intern_file(&a.file);
        a.ledger.reserved.push(Reserved {
            target: a.target.to_string(),
            plugin: a.plugin.to_string(),
            file,
            scope,
            name,
            what: what.to_owned(),
            owner: owner.map(ToOwned::to_owned),
        });
    });
}

/// Runs one export (`f`) that is not part of a configured build under its own ledger and
/// checks it, so a one-off export loses data no more silently than a build does.
///
/// # Errors
/// The collisions among what `f` emitted.
pub fn checked_export<R>(
    id: &str,
    plugin: &str,
    file: &Path,
    f: impl FnOnce() -> R,
) -> Result<R, CollisionReport> {
    let (result, ledger) = capture(|| {
        begin_target(id, plugin, file);
        f()
    });
    let collisions = ledger.check();
    if collisions.is_empty() {
        Ok(result)
    } else {
        Err(CollisionReport(collisions).for_standalone_export())
    }
}

/// The generator moved whatever sat at nested key `from` to `to` in `scope`.
pub(crate) fn relocate(scope: impl FnOnce() -> Scope, from: &str, to: &str) {
    with_active(|a| {
        let scope = scope();
        let (target, file) = (a.target.clone(), a.file.clone());
        a.ledger.relocate(&target, &file, &scope, from, to);
    });
}

#[cfg(test)]
mod tests {
    use super::collapse_dots;
    use std::path::{Path, PathBuf};

    #[test]
    fn collapsing_keeps_unmatched_parents_and_clamps_at_the_root() {
        let clean = |p: &str| collapse_dots(Path::new(p), true);
        let keep = |p: &str| collapse_dots(Path::new(p), false);
        assert_eq!(
            keep("./out/link/../t.css"),
            PathBuf::from("out/link/../t.css")
        );
        assert_eq!(clean("out/dir/../t.css"), PathBuf::from("out/t.css"));
        assert_eq!(clean("./out/./t.css"), PathBuf::from("out/t.css"));
        assert_eq!(clean("../out/t.css"), PathBuf::from("../out/t.css"));
        assert_eq!(clean("a/../../out/t.css"), PathBuf::from("../out/t.css"));
        assert_eq!(clean("../../t.css"), PathBuf::from("../../t.css"));
        assert_ne!(clean("../out/t.css"), clean("out/t.css"));
        assert_eq!(clean("/../out/t.css"), PathBuf::from("/out/t.css"));
    }
}
