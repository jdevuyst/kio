//! `kio repl` session state — the loaded-module set, the current
//! pointer, and the cached typed analysis.
//!
//! ## Model
//!
//! A REPL session inspects the modules in a directory (a `*.pkg.kio`
//! package file is optional). The directory's module tree is
//! type-checked **as a whole** on every refresh (the REPL
//! reuses the LSP's [`crate::cmd::check::analyze_workspace_at_with_overlay_lsp`]
//! analysis), so "loading" a module is not a compilation event — it
//! is a *focus* decision. [`Session`] tracks:
//!
//! - **Loaded modules** — the subset of the directory's modules the
//!   user has brought into view. Each entry is [`Explicit`] (named
//!   in a `:enter`) or [`Implicit`] (pulled in because some explicit
//!   module's `import` clause depends on it). An implicit entry records
//!   the explicit module that pulled it in.
//! - **Current module** — the most recently `:enter`ed explicit
//!   module. Meta-commands resolve bare names through its view;
//!   `:mods` marks it. `None` right after `kio repl` opens or after
//!   `:reset`.
//! - **Analysis** — the most recent successful whole-tree
//!   typecheck. Holds the position index the type / reference
//!   queries read.
//!
//! ## Why whole-tree analysis
//!
//! `:enter X/a/b` could in principle type just `X/a/b` and its
//! `import`-closure. But the directory's module tree is already a coherent unit the
//! LSP analyzer types in one pass, and Kio's open-world property
//! means a module's meaning never depends on which *other* modules
//! are loaded. Typing the whole package and filtering the loaded
//! set in the session is simpler and cannot disagree with `kio
//! check`. The `[Explicit]` / `[Implicit]` bookkeeping is then
//! purely a presentation concern (`:mods`, `:leave` cascades).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ast::{Module, Surface};
use crate::cmd::check::{AnalysisFailure, LspAnalysis, analyze_saved_session};
use crate::cmd::linger::{Linger, Request};
use crate::error::Error;
use crate::package_collection::SourceOverlay;
use crate::pass::resolve::LocatedError;
use crate::span::Span;

/// How a module came to be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadKind {
    /// The user named this module in a `:enter`.
    Explicit,
    /// Pulled in because an explicit module's `import` closure depends
    /// on it. Carries the slash path of the explicit module that
    /// (transitively) pulled it in — `:mods` shows this as
    /// `X/dep (via X/a/b)`, and `:leave` of the referent
    /// cascade-removes this entry when nothing else needs it.
    Implicit { via: String },
}

/// One loaded module: its slash path, the file it was read from,
/// the parsed Surface AST, and how it was loaded.
#[derive(Debug, Clone)]
pub struct LoadedModule {
    /// Slash module path (`X/a/b`).
    pub path: String,
    /// Absolute path to the `.kio` file.
    pub file_path: PathBuf,
    /// The parsed Surface module. Re-parsed on every refresh so
    /// `:source` / `:doc` / `:ls` see the file's current contents.
    pub module: Module<Surface>,
    /// Whether the user loaded this explicitly or it was an
    /// implicit `import`-closure dependency.
    pub kind: LoadKind,
    /// Monotonic load sequence number. The most-recently-loaded
    /// **explicit** module is the current module; on `:leave` of
    /// the current module the highest-`seq` remaining explicit
    /// module takes over.
    pub seq: u64,
}

impl LoadedModule {
    /// Whether this entry is an explicit load.
    pub fn is_explicit(&self) -> bool {
        self.kind == LoadKind::Explicit
    }
}

/// The walked root and all file contents belong to the same successful check.
/// Keep the original session path separate for subsequent disk refreshes.
struct CheckedTree {
    root: PathBuf,
    analysis: LspAnalysis,
    prepared: super::expr_query::Prepared,
}

/// The REPL session: loaded modules, the current pointer, the
/// package root, and the cached analysis.
pub struct Session {
    /// Absolute path to the package root (the directory holding
    /// `<X>.pkg.kio`).
    package_root: PathBuf,
    /// Source overlay used for analysis. Empty for disk-backed terminal
    /// sessions; complete for browser/in-memory sessions.
    source_overlay: SourceOverlay,
    pub(crate) linger: Option<Linger>,
    /// Loaded modules keyed by slash path.
    loaded: BTreeMap<String, LoadedModule>,
    /// Slash path of the current module, or `None` when no explicit
    /// module is loaded.
    current: Option<String>,
    /// Private module key for the active scratch snapshot, if any.
    scratch: Option<String>,
    pub(super) bindings: BTreeMap<String, super::scratch::Value>,
    pub(super) original_scratch: Option<Module<Surface>>,
    pub(super) inputs: Option<std::sync::Arc<super::scratch::Inputs>>,
    /// Next load sequence number.
    next_seq: u64,
    /// A temporary import affects queries, never a saved or scratch source.
    inspection: Option<Box<Session>>,
    file_imports: Option<usize>,
    /// Immutable results. Loaded modules and prompt imports stay local.
    checked: Option<Arc<CheckedTree>>,
    /// Monotonic counter for naming the synthetic functions the
    /// expression-query path appends to a module overlay. Per-session
    /// (not per-turn) so a synthetic name is unique across the whole
    /// session — handy when debugging an overlay's typecheck.
    next_expr_counter: u64,
}

impl Session {
    /// Open a fresh session rooted at `package_root`. No modules are
    /// loaded; no current module.
    pub fn new(package_root: PathBuf) -> Self {
        Self {
            package_root,
            source_overlay: SourceOverlay::empty(),
            linger: None,
            loaded: BTreeMap::new(),
            current: None,
            scratch: None,
            bindings: BTreeMap::new(),
            original_scratch: None,
            inputs: None,
            next_seq: 0,
            inspection: None,
            file_imports: None,
            checked: None,
            next_expr_counter: 0,
        }
    }

    /// Open a session over a complete in-memory source tree.
    pub fn new_in_memory(package_root: PathBuf, files: BTreeMap<PathBuf, String>) -> Self {
        Self {
            package_root: package_root.clone(),
            source_overlay: SourceOverlay::complete(package_root, files),
            linger: None,
            loaded: BTreeMap::new(),
            current: None,
            scratch: None,
            bindings: BTreeMap::new(),
            original_scratch: None,
            inputs: None,
            next_seq: 0,
            inspection: None,
            file_imports: None,
            checked: None,
            next_expr_counter: 0,
        }
    }

    /// Hand out the next starting value for the expression query's
    /// collision-free synthetic-function name search.
    pub fn next_expr_counter(&mut self) -> u64 {
        let n = self.next_expr_counter;
        self.next_expr_counter += 1;
        n
    }

    /// The package root directory.
    pub fn package_root(&self) -> &Path {
        &self.package_root
    }

    pub fn source_overlay(&self) -> &SourceOverlay {
        &self.source_overlay
    }

    /// The current module's slash path, if any.
    pub fn current(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub(super) fn set_scratch(&mut self, name: String) {
        self.scratch = Some(name);
    }

    pub(super) fn scratch_key(&self) -> Option<&str> {
        self.scratch.as_deref()
    }

    pub(super) fn is_scratch(&self, key: &str) -> bool {
        self.scratch.as_deref() == Some(key)
    }

    #[cfg(feature = "repl")]
    pub(crate) fn binding_signature(&self, module: &str, name: &str) -> Option<&str> {
        self.binding(module, name)
            .map(|value| value.signature.as_str())
    }

    pub(super) fn binding(&self, module: &str, name: &str) -> Option<&super::scratch::Value> {
        self.is_scratch(module)
            .then(|| self.bindings.get(name))
            .flatten()
    }

    pub(super) fn is_initializer(&self, module: &str, name: &str) -> bool {
        self.is_scratch(module)
            && self
                .inputs
                .as_ref()
                .is_some_and(|inputs| inputs.groups.contains_key(name))
    }

    pub(super) fn attach_inspection(
        &mut self,
        key: &str,
        imports: impl Iterator<Item = crate::ast::Import>,
        mut query: Session,
    ) {
        // The child checks expressions in a separate scope but diagnostics
        // must still identify the same private module as scratch.
        if query.scratch_key().is_none() {
            query.scratch.clone_from(&self.scratch);
        }
        let module = &mut self
            .loaded
            .get_mut(key)
            .expect("inspected module must be loaded")
            .module;
        self.file_imports = Some(module.imports.len());
        module.imports.extend(imports);
        if let Some(original) = &self.original_scratch
            && let Some(key) = &self.scratch
            && let Some(scratch) = self.loaded.get_mut(key)
        {
            scratch.module.imports.truncate(original.imports.len());
            if let Some(inputs) = &self.inputs {
                scratch.module.items.retain(|item| !matches!(item, crate::ast::Item::FnDef(f) if inputs.groups.contains_key(&f.name)));
            }
        }
        self.inspection = Some(Box::new(query));
    }

    pub(super) fn inspection_scope(&self) -> Option<&Self> {
        self.inspection.as_deref()
    }

    pub(super) fn expression_scope(&self) -> &Self {
        self.inspection_scope()
            .map_or(self, Session::expression_scope)
    }

    pub(crate) fn helpers(&self) -> Option<&Session> {
        self.inspection_scope().filter(|s| s.inputs.is_some())
    }

    pub(super) fn declarations_for<'a>(&'a self, name: &'a str) -> (&'a Session, &'a str) {
        if let Some(local) = self.helpers()
            && let Some(current) = self.current()
            && let Some(entry) = local.current().and_then(|key| local.module(key))
            && let Ok((provider, selector)) = super::commands::declaration_query(name)
            && provider
                .as_ref()
                .is_none_or(|path| super::commands::module_path_key(path) == current)
            && entry
                .module
                .items
                .iter()
                .any(|item| super::commands::selector_matches(item, &selector))
        {
            let short = name
                .strip_prefix(current)
                .and_then(|suffix| suffix.strip_prefix('.'))
                .map(|short| {
                    short
                        .strip_prefix('(')
                        .and_then(|s| s.strip_suffix(')'))
                        .unwrap_or(short)
                })
                .unwrap_or(name);
            return (local, short);
        }
        (self, name)
    }

    /// The projection also contains rewritten providers. Only the child
    /// contains additional source typed by the user.
    pub(super) fn reference_scopes(&self) -> impl Iterator<Item = (&Self, Vec<&LoadedModule>)> {
        std::iter::once((self, self.modules_in_load_order())).chain(self.helpers().map(|local| {
            let active = local
                .current()
                .and_then(|path| local.module(path))
                .expect("local declarations");
            (local, vec![active])
        }))
    }

    pub(super) fn temporary(&self, i: usize) -> bool {
        self.file_imports.is_some_and(|count| i >= count)
    }

    pub(super) fn import_origin(&self, module: &str, index: usize) -> &'static str {
        if self.is_scratch(module) || self.temporary(index) {
            "(REPL)"
        } else {
            "(file)"
        }
    }

    pub(super) fn module_label<'a>(&self, key: &'a str) -> &'a str {
        if self.scratch.as_deref() == Some(key) {
            super::scratch::prompt_label(key)
        } else {
            key
        }
    }

    /// The cached analysis, if a successful typecheck has run.
    pub fn analysis(&self) -> Option<&LspAnalysis> {
        self.checked.as_ref().map(|tree| &tree.analysis)
    }

    #[cfg(feature = "repl")]
    pub(crate) fn checked_scratch_offset(&self, offset: usize) -> Option<u32> {
        self.inputs.as_ref()?.generated(offset)
    }

    /// Show the prompt binding at its declaration and uses. A local of the
    /// same name has a different binder and keeps its ordinary hover.
    #[cfg(feature = "repl")]
    pub(crate) fn scratch_binder_at(
        &self,
        offset: u32,
    ) -> Option<&crate::pass::typecheck_full::ResolvedBinder> {
        let module = self.scratch_key()?;
        let index = &self.analysis()?.position_index;
        let (_, binder) = crate::lsp::util::smallest_containing_span(
            offset,
            index
                .binders_iter()
                .filter(|((owner, _), _)| owner == module)
                .map(|((_, span), binder)| (*span, binder)),
        )?;
        Some(binder)
    }

    pub(super) fn saved_sources(&self) -> Result<(PathBuf, BTreeMap<PathBuf, String>), String> {
        let tree = self
            .checked
            .as_ref()
            .ok_or("the saved program has not passed its first check")?;
        let files = tree
            .analysis
            .sources
            .iter()
            .map(|(path, source)| (path.clone(), source.clone()))
            .collect();
        Ok((tree.root.clone(), files))
    }

    /// Compare exactly the saved inventory. A new file can even have
    /// the same name and contents as the private scratch module.
    pub(super) fn matches_saved_program(&self, saved: &Self) -> bool {
        let (Some(view), Some(program)) = (&self.checked, &saved.checked) else {
            return false;
        };
        if Arc::ptr_eq(view, program) {
            return true;
        }
        let files = &program.analysis.sources;
        if let Some(key) = self.scratch_key()
            && self
                .module_file(key)
                .is_none_or(|path| files.contains_key(&path))
        {
            return false;
        }
        let sources = &view.analysis.sources;
        view.root == program.root
            && sources.len() == files.len() + usize::from(self.scratch_key().is_some())
            && files
                .iter()
                .all(|(path, text)| sources.get(path) == Some(text))
    }

    /// Stage a visit with fresh loads and the original declaration sites.
    /// A scratch check covers only its imports. For the combined sources
    /// we need a complete index, including uses in unrelated saved files.
    pub(super) fn declaration_view(
        &self,
        scratch: Option<&Self>,
        previous: Option<&Self>,
    ) -> Result<Self, String> {
        let original = scratch.unwrap_or(self);
        let (root, files) = original.saved_sources()?;
        let mut view = Self::new_in_memory(root, files);
        if let Some(scratch) = scratch {
            let inputs = scratch.checked.as_ref().expect("checked scratch");
            if let Some(tree) = previous.and_then(|view| view.checked.as_ref())
                && tree.root == inputs.root
                && tree.analysis.sources == inputs.analysis.sources
            {
                view.checked = Some(Arc::clone(tree));
            } else {
                view.refresh()
                    .map_err(|e| super::commands::prompt_diagnostic(&e.primary_error().error))?;
            }
            view.set_scratch(scratch.current().expect("checked scratch").to_owned());
            view.bindings.clone_from(&scratch.bindings);
            view.original_scratch.clone_from(&scratch.original_scratch);
            view.inputs.clone_from(&scratch.inputs);
        } else {
            view.checked.clone_from(&self.checked);
        }
        Ok(view)
    }

    pub(super) fn restart_queries(&mut self) {
        self.next_expr_counter = 0;
        if let Some(child) = self.inspection.as_mut() {
            child.restart_queries();
        }
    }

    pub(super) fn prepared(&self) -> &super::expr_query::Prepared {
        &self
            .checked
            .as_ref()
            .expect("queries require a checked module")
            .prepared
    }

    pub(super) fn upcoming_expression(&self) -> u64 {
        self.next_expr_counter
    }

    /// Replace one checked file without asking the disk for either the
    /// contents or the membership of the rest of this package.
    pub(super) fn query_sources(&self, module: &Path, wrapped: &str) -> (&Path, SourceOverlay) {
        let tree = self
            .checked
            .as_ref()
            .expect("queries require a checked module");
        let files = tree
            .analysis
            .sources
            .iter()
            .map(|(path, text)| {
                let contents = if path == module { wrapped } else { text };
                (path.clone(), contents.to_owned())
            })
            .collect();
        (
            &tree.root,
            SourceOverlay::complete(tree.root.clone(), files),
        )
    }

    /// Look up a loaded module by slash path.
    pub fn module(&self, path: &str) -> Option<&LoadedModule> {
        self.loaded.get(path)
    }

    /// Iterate loaded modules in load order (lowest `seq` first).
    pub fn modules_in_load_order(&self) -> Vec<&LoadedModule> {
        let mut v: Vec<&LoadedModule> = self.loaded.values().collect();
        v.sort_by_key(|m| m.seq);
        v
    }

    /// Iterate loaded modules by slash path (the `BTreeMap` order).
    pub fn loaded_paths(&self) -> impl Iterator<Item = &str> {
        self.loaded.keys().map(String::as_str)
    }

    /// Whether any module is loaded.
    pub fn is_empty(&self) -> bool {
        self.loaded.is_empty()
    }

    /// Drop every loaded module and clear the current pointer
    /// (`:reset`). The cached analysis is dropped too — a later
    /// `:enter` rebuilds it. The on-disk history file is untouched
    /// (that is the line reader's concern).
    pub fn reset(&mut self) {
        self.loaded.clear();
        self.current = None;
        self.checked = None;
    }

    /// Leaving an inspection ends the entire visit. The source snapshot
    /// remains available to check prompt definitions and new queries.
    pub(crate) fn leave(&mut self) {
        self.loaded.clear();
        self.current = None;
        self.next_seq = 0;
    }

    /// Publish the new analysis and its complete view together.
    pub fn refresh(&mut self) -> Result<(), AnalysisFailure> {
        *self = self.refreshed()?;
        Ok(())
    }

    #[cfg(feature = "repl")]
    pub(crate) fn refresh_with(
        &mut self,
        request: Option<&Request>,
    ) -> Result<(), AnalysisFailure> {
        *self = self.refreshed_with(request)?;
        Ok(())
    }

    /// Check a private prompt module added to the complete saved snapshot.
    /// The ordinary disk and editor refresh paths always check every module.
    pub(super) fn check_prompt(&mut self, file: &Path) -> Result<(), AnalysisFailure> {
        let root = self
            .source_overlay
            .complete_root_for(&self.package_root)
            .expect("complete in-memory prompt inputs");
        let parsed = crate::package_collection::walk_inputs(&root, &self.source_overlay, None)
            .map_err(|(error, sources)| AnalysisFailure::from_walk_error(error, sources))?;
        let analysis = crate::cmd::check::analyze_prompt(parsed, file)?;
        self.checked = Some(Arc::new(CheckedTree {
            root,
            analysis,
            prepared: Default::default(),
        }));
        Ok(())
    }

    /// Recompute the implicit modules from the new imports. Replaying
    /// explicit loads in order preserves the current module and gives a
    /// shared dependency its most recent remaining owner.
    pub(super) fn refreshed(&self) -> Result<Self, AnalysisFailure> {
        let request = self
            .linger
            .and_then(|option| option.start(&self.package_root).ok());
        self.refreshed_with(request.as_ref())
    }

    fn refreshed_with(&self, request: Option<&Request>) -> Result<Self, AnalysisFailure> {
        let root = self
            .source_overlay
            .complete_root_for(&self.package_root)
            .or_else(|| std::fs::canonicalize(&self.package_root).ok())
            .unwrap_or_else(|| self.package_root.clone());
        let parsed =
            crate::package_collection::walk_inputs(&root, &self.source_overlay, request)
                .map_err(|(error, sources)| AnalysisFailure::from_walk_error(error, sources))?;
        let analysis = analyze_saved_session(parsed, &Default::default())?;
        let mut candidate = Self::new(self.package_root.clone());
        candidate.source_overlay = self.source_overlay.clone();
        candidate.linger = self.linger;
        candidate.scratch = self.scratch.clone();
        candidate.bindings = self.bindings.clone();
        candidate.original_scratch = self.original_scratch.clone();
        candidate.inputs = self.inputs.clone();
        candidate.next_expr_counter = self.next_expr_counter;
        candidate.checked = Some(Arc::new(CheckedTree {
            root,
            analysis,
            prepared: Default::default(),
        }));
        for entry in self
            .modules_in_load_order()
            .into_iter()
            .filter(|m| m.is_explicit())
        {
            if candidate.module_file(&entry.path).is_none() {
                continue;
            }
            let closure = candidate.plan_load(&entry.path).map_err(|message| {
                AnalysisFailure::from_error(
                    LocatedError {
                        file_path: entry.file_path.clone(),
                        error: Error::import(Span::new(0, 0), message),
                    },
                    candidate
                        .analysis()
                        .expect("checked candidate")
                        .sources
                        .clone(),
                )
            })?;
            candidate.commit_load(&entry.path, &closure);
        }
        Ok(candidate)
    }

    /// Read just one module from the checked snapshot. Browsing a file
    /// does not require entering its scope or walking its dependencies.
    pub(super) fn parse_saved_module(&self, path: &str) -> Result<StagedModule, String> {
        let file_path = self
            .module_file(path)
            .ok_or_else(|| format!("no regular module `{path}`"))?;
        let source = self
            .source_of(&file_path)
            .ok_or_else(|| format!("cannot read source for module `{path}`"))?;
        let module = crate::pass::parser::parse(source)
            .map_err(|e| format!("module `{path}` failed to parse: {}", e.diag().1))?;
        Ok(StagedModule {
            path: path.to_owned(),
            file_path,
            module,
        })
    }

    /// Walk the local `import`-closure of `module_path`, parsing each module from
    /// the cached analysis's source map. Returns the staged set (the
    /// explicit module first). An unresolvable *local* dependency or a
    /// parse failure aborts the whole plan — the load is atomic.
    pub(super) fn plan_load(&self, module_path: &str) -> Result<Vec<StagedModule>, String> {
        let mut staged: Vec<StagedModule> = Vec::new();
        let mut seen = BTreeSet::new();
        let mut frontier = vec![module_path.to_owned()];
        let package_modules: BTreeSet<String> = self.package_module_paths().into_iter().collect();
        if !package_modules.contains(module_path) {
            return Err(format!("load aborted — no regular module `{module_path}`"));
        }

        while let Some(path) = frontier.pop() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let entry = self.parse_saved_module(&path)?;
            // Queue this module's `import`-closure deps that are local
            // package modules.
            for dep in import_clause_targets(&entry.module) {
                if package_modules.contains(&dep) && !seen.contains(&dep) {
                    frontier.push(dep);
                }
            }
            staged.push(entry);
        }

        // Order the explicit module first for a tidy "pulled in" report;
        // `commit_load` does not depend on order.
        staged.sort_by_key(|s| (s.path != module_path, s.path.clone()));
        Ok(staged)
    }

    /// Compare the next command's inputs with the last successful check.
    /// A directory notification can arrive after the command, and a save
    /// can preserve the old timestamp. Use the compiler's inventory and
    /// the exact text it checked, including manifests and other inputs.
    pub(crate) fn detect_source_changes(&self) -> BTreeSet<String> {
        let Some(CheckedTree { root, analysis, .. }) = self.checked.as_deref() else {
            // An initially broken tree can become valid while the prompt is open.
            return BTreeSet::from(["package".into()]);
        };
        if self.source_overlay.is_complete_for(root) {
            return BTreeSet::new();
        }
        if std::fs::canonicalize(&self.package_root).as_ref().ok() != Some(root) {
            return BTreeSet::from(["package".into()]);
        }
        let Ok(paths) = crate::package_collection::package_source_paths(root) else {
            // A failed read belongs to normal analysis and its diagnostics.
            return BTreeSet::from(["package".into()]);
        };
        let layout = crate::file_kind::ModuleLayout::from_manifest(
            analysis.root_package_lowered.package_file().is_some(),
        );
        let label = |path: &Path| source_label(root, layout, path);
        let mut missing: BTreeSet<_> = analysis.sources.keys().collect();
        let mut changed = BTreeSet::new();
        for path in paths {
            if !missing.remove(&path)
                || self.source_overlay.read(&path).ok().as_ref() != analysis.sources.get(&path)
            {
                changed.insert(label(&path));
            }
        }
        changed.extend(missing.into_iter().map(|path| label(path)));
        // A symlink can make two declared outputs overlap without a source edit.
        // The checked manifest suffices while the inventory and text still agree.
        if changed.is_empty()
            && let Some(entry) = analysis.root_package_lowered.package_file()
            && let Some(build) = &entry.package_file.build
            && crate::output_layout::Layout::check(root, build).is_err()
        {
            changed.insert(label(&entry.file_path));
        }
        changed
    }

    /// Resolve a slash module path to its `.kio` file within the
    /// package, using the analysis's `file_to_module` map.
    ///
    /// Returns `None` when no analysis is cached or the path names no
    /// module in the package.
    pub fn module_file(&self, module_path: &str) -> Option<PathBuf> {
        let analysis = self.analysis()?;
        analysis
            .file_to_module
            .iter()
            .find(|(_, mp)| mp.as_str() == module_path)
            .map(|(fp, _)| fp.clone())
    }

    /// Every module path the package defines (whether loaded or not).
    /// Empty when no analysis is cached.
    pub fn package_module_paths(&self) -> Vec<String> {
        match self.analysis() {
            Some(a) => {
                let mut v: Vec<String> = a.file_to_module.values().cloned().collect();
                v.sort();
                v.dedup();
                v
            }
            None => Vec::new(),
        }
    }

    /// Source text of a file from the cached analysis's source map.
    pub fn source_of(&self, file_path: &Path) -> Option<&str> {
        let analysis = self.analysis()?;
        analysis_source(analysis, file_path)
    }

    /// Stage a set of modules as loaded and commit them.
    ///
    /// `explicit` is the slash path the user named; `closure` is the
    /// full set of slash paths to load (the explicit module plus its
    /// `import`-closure deps). Each staged module comes from the checked tree. Already-loaded modules are updated in place:
    ///
    /// - An already-loaded module re-read by an explicit `:enter` of
    ///   itself becomes (or stays) explicit and gets a fresh `seq`.
    /// - A module that was explicit and is now only an implicit dep
    ///   keeps its explicit status (a user-loaded module is never
    ///   silently demoted).
    ///
    /// After staging, `current` is set to `explicit`. The caller has
    /// already validated (via [`Self::plan_load`]) that every path
    /// resolves, so this method does not fail.
    pub fn commit_load(&mut self, explicit: &str, closure: &[StagedModule]) {
        for staged in closure {
            let is_the_explicit = staged.path == explicit;
            match self.loaded.get_mut(&staged.path) {
                Some(existing) => {
                    existing.module = staged.module.clone();
                    existing.file_path = staged.file_path.clone();
                    if is_the_explicit {
                        existing.kind = LoadKind::Explicit;
                        existing.seq = self.next_seq;
                        self.next_seq += 1;
                    } else if existing.kind != LoadKind::Explicit {
                        // Refresh the `via` referent for an implicit
                        // entry — the latest explicit load owns it.
                        existing.kind = LoadKind::Implicit {
                            via: explicit.to_owned(),
                        };
                    }
                }
                None => {
                    let kind = if is_the_explicit {
                        LoadKind::Explicit
                    } else {
                        LoadKind::Implicit {
                            via: explicit.to_owned(),
                        }
                    };
                    let seq = self.next_seq;
                    self.next_seq += 1;
                    self.loaded.insert(
                        staged.path.clone(),
                        LoadedModule {
                            path: staged.path.clone(),
                            file_path: staged.file_path.clone(),
                            module: staged.module.clone(),
                            kind,
                            seq,
                        },
                    );
                }
            }
        }
        self.current = Some(explicit.to_owned());
    }

    /// Remove `target` and every implicit dep that becomes orphaned.
    ///
    /// `target` must be a loaded explicit module — the caller checks
    /// this and the "no other explicit module references it" rule
    /// before calling. After removing `target`, every implicit entry
    /// whose `via` referent is no longer loaded **and** that no
    /// remaining explicit module's `import`-closure still reaches is
    /// dropped too.
    ///
    /// If `target` was the current module, the current pointer falls
    /// back to the highest-`seq` remaining explicit module, or to
    /// `None` when none remain.
    pub fn unload(&mut self, target: &str) {
        self.loaded.remove(target);

        let mut owners = BTreeMap::new();
        let mut current = None;
        for entry in self
            .modules_in_load_order()
            .into_iter()
            .filter(|m| m.is_explicit())
        {
            current = Some(entry.path.clone());
            for path in self.import_closure(&entry.path) {
                owners.insert(path, entry.path.clone());
            }
        }
        self.loaded.retain(|path, entry| match &mut entry.kind {
            LoadKind::Explicit => true,
            LoadKind::Implicit { via } => match owners.remove(path) {
                Some(owner) => {
                    *via = owner;
                    true
                }
                None => false,
            },
        });
        self.current = current;
    }

    /// Whether any **explicit** module other than `target` has
    /// `target` in its `import`-closure (transitively). Used to reject
    /// `:leave <target>` when removing it would orphan a module
    /// another explicit load still depends on.
    pub fn explicit_referrers(&self, target: &str) -> Vec<String> {
        let mut referrers = Vec::new();
        for m in self.loaded.values() {
            if !m.is_explicit() || m.path == target {
                continue;
            }
            if self.import_closure(&m.path).contains(target) {
                referrers.push(m.path.clone());
            }
        }
        referrers.sort();
        referrers
    }

    /// The transitive `import`-closure of `start` over the *loaded*
    /// module set. `start` itself is not included.
    fn import_closure(&self, start: &str) -> std::collections::BTreeSet<String> {
        let mut reached = std::collections::BTreeSet::new();
        let mut frontier = vec![start.to_owned()];
        while let Some(path) = frontier.pop() {
            let Some(entry) = self.loaded.get(&path) else {
                continue;
            };
            for dep in import_clause_targets(&entry.module) {
                if dep != start && reached.insert(dep.clone()) {
                    frontier.push(dep);
                }
            }
        }
        reached
    }
}

/// A module staged for loading: its slash path, file path, and
/// freshly-parsed AST. Produced by the `:enter` planner; consumed by
/// [`Session::commit_load`].
#[derive(Debug, Clone)]
pub struct StagedModule {
    pub path: String,
    pub file_path: PathBuf,
    pub module: Module<Surface>,
}

/// The slash module-path targets of a module's `import` clauses.
///
/// Selective (`import x/y {fn a}`) and qualified (`import x/y as m;`)
/// clauses both name a `from` / target mod path; intrinsics
/// (`import __intrinsics__;`) name no module. The `:enter` planner
/// resolves each path against the package's actual module set and
/// only auto-loads modules in the current package.
pub fn import_clause_targets(module: &Module<Surface>) -> Vec<String> {
    module
        .imports
        .iter()
        .filter_map(crate::ast::Import::target_module)
        .collect()
}

/// Look up a file's source text in an [`LspAnalysis`] source map,
/// tolerating the canonical / non-canonical path-key split the LSP
/// analysis carries.
fn analysis_source<'a>(analysis: &'a LspAnalysis, file_path: &Path) -> Option<&'a str> {
    if let Some(s) = analysis.sources.get(file_path) {
        return Some(s.as_str());
    }
    if let Ok(canonical) = std::fs::canonicalize(file_path)
        && let Some(s) = analysis.sources.get(&canonical)
    {
        return Some(s.as_str());
    }
    None
}

/// A new or removed input need not have a declaration in the checked tree.
fn source_label(root: &Path, layout: crate::file_kind::ModuleLayout, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    let name = layout
        .module_path(relative)
        .unwrap_or(relative)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    if crate::file_kind::is_module_file(&name) {
        name.trim_end_matches(".kio").to_owned()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Module<Surface> {
        crate::pass::parser::parse(src).expect("test module parses")
    }

    fn staged(path: &str, src: &str) -> StagedModule {
        StagedModule {
            path: path.to_owned(),
            file_path: PathBuf::from(format!("/tmp/{path}.kio")),
            module: parse(src),
        }
    }

    #[test]
    fn fresh_session_has_no_current_and_is_empty() {
        let s = Session::new(PathBuf::from("/tmp/pkg"));
        assert!(s.is_empty());
        assert_eq!(s.current(), None);
    }

    #[test]
    fn refresh_reparses_loaded_imported_operator_module() {
        let root = tempfile::tempdir().expect("temporary package root");
        std::fs::write(
            root.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  app/**;\n}\n",
        )
        .expect("pkg file");
        let module_dir = root.path().join("src/app");
        std::fs::create_dir_all(&module_dir).expect("mod directory");
        std::fs::write(
            module_dir.join("syntax.kio"),
            "mod app/syntax;\npub fn choose(left: ., right: .) -> . { left }\npub op ? _ : _ { impl choose; };\n",
        )
        .expect("provider module");
        let main_path = module_dir.join("main.kio");
        std::fs::write(
            &main_path,
            "mod app/main;\nimport app/syntax {op ? _ : _}\npub fn before() -> . { ? () : () }\n",
        )
        .expect("consumer module");

        let mut session = Session::new(root.path().to_path_buf());
        session.refresh().expect("initial analysis");
        let file_path = session.module_file("app/main").expect("consumer file");
        let source = session.source_of(&file_path).expect("consumer source");
        let module = crate::pass::parser::parse(source).expect("provider-aware initial parse");
        session.commit_load(
            "app/main",
            &[StagedModule {
                path: "app/main".to_owned(),
                file_path,
                module,
            }],
        );

        std::fs::write(
            &main_path,
            "mod app/main;\nimport app/syntax {op ? _ : _}\npub fn after() -> . { ? () : () }\n",
        )
        .expect("updated consumer module");
        session.refresh().expect("refreshed analysis");
        let loaded = &session.module("app/main").expect("loaded consumer").module;
        assert!(
            loaded
                .items
                .iter()
                .any(|item| matches!(item, crate::ast::Item::FnDef(def) if def.name == "after"))
        );
        assert!(
            !loaded
                .items
                .iter()
                .any(|item| matches!(item, crate::ast::Item::FnDef(def) if def.name == "before"))
        );
    }

    #[test]
    fn commit_load_sets_current_to_explicit() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        let m = staged("pkg/a", "mod pkg/a;\npub fn f() -> . { () }\n");
        s.commit_load("pkg/a", &[m]);
        assert_eq!(s.current(), Some("pkg/a"));
        assert!(s.module("pkg/a").unwrap().is_explicit());
    }

    #[test]
    fn implicit_dep_records_its_referent() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        let main = staged(
            "pkg/main",
            "mod pkg/main;\nimport pkg/dep {fn f}\npub fn g() -> . { () }\n",
        );
        let dep = staged("pkg/dep", "mod pkg/dep;\npub fn f() -> . { () }\n");
        s.commit_load("pkg/main", &[main, dep]);
        let dep_entry = s.module("pkg/dep").unwrap();
        assert_eq!(
            dep_entry.kind,
            LoadKind::Implicit {
                via: "pkg/main".to_owned()
            }
        );
        // The explicit module is current.
        assert_eq!(s.current(), Some("pkg/main"));
    }

    #[test]
    fn reload_of_explicit_refreshes_seq_and_keeps_current() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        s.commit_load("pkg/a", &[staged("pkg/a", "mod pkg/a;\n")]);
        s.commit_load("pkg/b", &[staged("pkg/b", "mod pkg/b;\n")]);
        assert_eq!(s.current(), Some("pkg/b"));
        // Re-load `pkg/a`: it becomes current again.
        s.commit_load("pkg/a", &[staged("pkg/a", "mod pkg/a;\n")]);
        assert_eq!(s.current(), Some("pkg/a"));
    }

    #[test]
    fn unload_current_falls_back_to_recent_explicit() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        s.commit_load("pkg/a", &[staged("pkg/a", "mod pkg/a;\n")]);
        s.commit_load("pkg/b", &[staged("pkg/b", "mod pkg/b;\n")]);
        // Current is pkg/b; unload it -> falls back to pkg/a.
        s.unload("pkg/b");
        assert_eq!(s.current(), Some("pkg/a"));
        assert!(s.module("pkg/b").is_none());
    }

    #[test]
    fn unload_last_explicit_clears_current() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        s.commit_load("pkg/a", &[staged("pkg/a", "mod pkg/a;\n")]);
        s.unload("pkg/a");
        assert_eq!(s.current(), None);
        assert!(s.is_empty());
    }

    #[test]
    fn unload_cascades_orphaned_implicit_dep() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        let main = staged(
            "pkg/main",
            "mod pkg/main;\nimport pkg/dep {fn f}\npub fn g() -> . { () }\n",
        );
        let dep = staged("pkg/dep", "mod pkg/dep;\npub fn f() -> . { () }\n");
        s.commit_load("pkg/main", &[main, dep]);
        // pkg/dep is an orphan once pkg/main goes.
        s.unload("pkg/main");
        assert!(s.is_empty(), "orphaned implicit dep should cascade-remove");
    }

    #[test]
    fn unload_keeps_implicit_dep_still_used_by_another_explicit() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        let a = staged(
            "pkg/a",
            "mod pkg/a;\nimport pkg/dep {fn f}\npub fn g() -> . { () }\n",
        );
        let dep = staged("pkg/dep", "mod pkg/dep;\npub fn f() -> . { () }\n");
        s.commit_load("pkg/a", &[a, dep.clone()]);
        let b = staged(
            "pkg/b",
            "mod pkg/b;\nimport pkg/dep {fn f}\npub fn h() -> . { () }\n",
        );
        s.commit_load("pkg/b", &[b, dep]);
        // Unload pkg/a — pkg/dep is still needed by pkg/b, so it stays.
        s.unload("pkg/a");
        assert!(s.module("pkg/dep").is_some());
        assert!(s.module("pkg/b").is_some());
    }

    #[test]
    fn unload_shared_dependency_reports_a_remaining_owner() {
        let mut session = Session::new(PathBuf::from("/tmp/pkg"));
        let dep = staged("pkg/dep", "mod pkg/dep; pub fn f() -> . { () }");
        for path in ["pkg/a", "pkg/b"] {
            let parent = staged(path, &format!("mod {path}; import pkg/dep {{fn f}}"));
            session.commit_load(path, &[parent, dep.clone()]);
        }
        session.unload("pkg/b");
        assert_eq!(
            session.module("pkg/dep").unwrap().kind,
            LoadKind::Implicit {
                via: "pkg/a".into()
            }
        );
    }

    #[test]
    fn explicit_referrers_flags_dependents() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        let a = staged(
            "pkg/a",
            "mod pkg/a;\nimport pkg/dep {fn f}\npub fn g() -> . { () }\n",
        );
        let dep = staged("pkg/dep", "mod pkg/dep;\npub fn f() -> . { () }\n");
        s.commit_load("pkg/a", &[a, dep.clone()]);
        // Now load pkg/dep explicitly too.
        s.commit_load("pkg/dep", &[dep]);
        // pkg/a still refers to pkg/dep.
        assert_eq!(s.explicit_referrers("pkg/dep"), vec!["pkg/a".to_owned()]);
    }

    #[test]
    fn reset_clears_everything() {
        let mut s = Session::new(PathBuf::from("/tmp/pkg"));
        s.commit_load("pkg/a", &[staged("pkg/a", "mod pkg/a;\n")]);
        s.reset();
        assert!(s.is_empty());
        assert_eq!(s.current(), None);
    }

    #[test]
    fn import_clause_targets_collects_selective_and_qualified() {
        let m = parse(
            "mod pkg/main;\nimport pkg/a {fn f}\nimport pkg/b as b;\nimport __intrinsics__;\npub fn g() -> . { () }\n",
        );
        let targets = import_clause_targets(&m);
        assert!(targets.contains(&"pkg/a".to_owned()));
        assert!(targets.contains(&"pkg/b".to_owned()));
        // Intrinsics import names no module.
        assert_eq!(targets.len(), 2);
    }
}
