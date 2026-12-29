use std::collections::HashMap;
#[cfg(feature = "surface")]
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
#[cfg(feature = "surface")]
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use crate::ast::Phase;

use super::InternedType;
#[cfg(feature = "surface")]
use super::PresentedTypeMemoKey;

#[cfg(feature = "surface")]
use crate::ast::Type;
#[cfg(feature = "surface")]
use crate::ast::UncheckedPrime;

#[cfg(test)]
#[cfg(feature = "surface")]
mod template_result_tests;

pub struct MemoCtx<P>
where
    P: Phase,
{
    polymorphic_instantiations: Mutex<HashMap<PolymorphicInstantiationKey<P>, InternedType<P>>>,
    polymorphic_stats: MemoStats,
    user_macro_timings: UserMacroTimings,
    #[cfg(feature = "surface")]
    user_macro: SingleflightMemo<UserMacroMemoKey, UserMacroTemplateResult>,
    #[cfg(feature = "surface")]
    user_macro_stats: MemoStats,
    #[cfg(feature = "surface")]
    user_macro_prepared: SingleflightMemo<UserMacroPreparedKey, PreparedUserMacro>,
    #[cfg(feature = "surface")]
    user_macro_prepared_stats: MemoStats,
    #[cfg(feature = "surface")]
    user_macro_prepared_caches: Mutex<HashMap<String, PreparedUserMacroCaches>>,
    #[cfg(feature = "surface")]
    user_macro_eval_function_cache: crate::normalization::SharedEvalFunctionCache,
    #[cfg(test)]
    #[cfg(feature = "surface")]
    user_macro_template_executions: AtomicUsize,
    #[cfg(test)]
    #[cfg(feature = "surface")]
    user_macro_template_execution_sources: Mutex<HashMap<(String, String), usize>>,
}

impl<P> Default for MemoCtx<P>
where
    P: Phase,
{
    fn default() -> Self {
        Self {
            polymorphic_instantiations: Mutex::new(HashMap::new()),
            polymorphic_stats: MemoStats::default(),
            user_macro_timings: UserMacroTimings::default(),
            #[cfg(feature = "surface")]
            user_macro: SingleflightMemo::default(),
            #[cfg(feature = "surface")]
            user_macro_stats: MemoStats::default(),
            #[cfg(feature = "surface")]
            user_macro_prepared: SingleflightMemo::default(),
            #[cfg(feature = "surface")]
            user_macro_prepared_stats: MemoStats::default(),
            #[cfg(feature = "surface")]
            user_macro_prepared_caches: Mutex::new(HashMap::new()),
            #[cfg(feature = "surface")]
            user_macro_eval_function_cache: crate::normalization::SharedEvalFunctionCache::default(
            ),
            #[cfg(test)]
            #[cfg(feature = "surface")]
            user_macro_template_executions: AtomicUsize::new(0),
            #[cfg(test)]
            #[cfg(feature = "surface")]
            user_macro_template_execution_sources: Mutex::new(HashMap::new()),
        }
    }
}

impl<P> Drop for MemoCtx<P>
where
    P: Phase,
{
    fn drop(&mut self) {
        if !memo_log_enabled() {
            return;
        }
        #[cfg(feature = "surface")]
        self.user_macro_stats.log("user-macro");
        #[cfg(feature = "surface")]
        self.user_macro_prepared_stats.log("user-macro-prepared");
        self.polymorphic_stats.log("polymorphic-instantiation");
    }
}

impl<P> MemoCtx<P>
where
    P: Phase,
{
    pub fn snapshot(&self) -> MemoSnapshot {
        let user_macro_timings = self.user_macro_timings.snapshot();
        #[cfg(feature = "surface")]
        let user_macro_timings = {
            let mut user_macro_timings = user_macro_timings;
            let prepared = self.user_macro_prepared_stats.snapshot();
            user_macro_timings.prepared_hits = prepared.hits;
            user_macro_timings.prepared_misses = prepared.misses;
            user_macro_timings.prepared_first_writes = prepared.first_writes;
            user_macro_timings
        };
        MemoSnapshot {
            polymorphic_instantiations: self.polymorphic_stats.snapshot(),
            user_macro_timings,
            #[cfg(feature = "surface")]
            user_macro: self.user_macro_stats.snapshot(),
            #[cfg(feature = "surface")]
            user_macro_prepared: self.user_macro_prepared_stats.snapshot(),
        }
    }

    pub fn record_user_macro_template_eval(&self, duration: Duration) {
        self.user_macro_timings.template_eval.add(duration);
    }

    #[cfg(test)]
    #[cfg(feature = "surface")]
    pub(crate) fn record_user_macro_template_execution(&self, module: &str, name: &str) {
        self.user_macro_template_executions
            .fetch_add(1, Ordering::Relaxed);
        *self
            .user_macro_template_execution_sources
            .lock()
            .expect("template execution observation lock poisoned")
            .entry((module.to_owned(), name.to_owned()))
            .or_default() += 1;
    }

    #[cfg(test)]
    #[cfg(feature = "surface")]
    pub(crate) fn user_macro_template_executions_for(&self, module: &str, name: &str) -> usize {
        self.user_macro_template_execution_sources
            .lock()
            .expect("template execution observation lock poisoned")
            .get(&(module.to_owned(), name.to_owned()))
            .copied()
            .unwrap_or(0)
    }

    #[cfg(test)]
    #[cfg(feature = "surface")]
    pub(crate) fn user_macro_template_executions(&self) -> usize {
        self.user_macro_template_executions.load(Ordering::Relaxed)
    }

    pub fn record_user_macro_prepared_eval(&self, duration: Duration) {
        self.user_macro_timings.prepared_eval.add(duration);
    }

    #[cfg(feature = "surface")]
    pub fn record_user_macro_eval_metrics(
        &self,
        snapshot: crate::normalization::EvalMetricsSnapshot,
    ) {
        self.user_macro_timings.eval.add_snapshot(snapshot);
    }

    pub fn record_user_macro_template_replay(&self, duration: Duration) {
        self.user_macro_timings.template_replay.add(duration);
    }

    pub fn record_user_macro_template_memo_total(&self, duration: Duration) {
        self.user_macro_timings.template_memo_total.add(duration);
    }

    pub fn record_user_macro_template_batch(&self, obligations: usize, unique: usize) {
        self.user_macro_timings
            .template_batch_obligations
            .fetch_add(obligations, Ordering::Relaxed);
        self.user_macro_timings
            .template_batch_unique
            .fetch_add(unique, Ordering::Relaxed);
    }

    pub fn record_user_macro_template_batch_key(&self, duration: Duration) {
        self.user_macro_timings.template_batch_key.add(duration);
    }

    pub fn record_user_macro_template_batch_compute(&self, duration: Duration) {
        self.user_macro_timings.template_batch_compute.add(duration);
    }

    pub fn record_user_macro_template_batch_replay_loop(&self, duration: Duration) {
        self.user_macro_timings
            .template_batch_replay_loop
            .add(duration);
    }

    pub fn polymorphic_instantiation<F>(
        &self,
        key: PolymorphicInstantiationKey<P>,
        mut compute: F,
    ) -> InternedType<P>
    where
        P: Clone,
        F: FnMut() -> InternedType<P>,
    {
        if let Some((same_representation, cached)) = {
            let map = self
                .polymorphic_instantiations
                .lock()
                .expect("polymorphic memo lock poisoned");
            map.get_key_value(&key).map(|(stored_key, cached)| {
                (stored_key.representation_is_exact(&key), cached.clone())
            })
        } {
            if !same_representation {
                self.polymorphic_stats.miss();
                let fresh = compute();
                assert!(
                    cached == fresh,
                    "polymorphic instantiation memo returned a different semantic type"
                );
                return fresh;
            }
            self.polymorphic_stats.hit();
            if memo_verify_enabled() {
                let fresh = compute();
                assert!(
                    cached == fresh,
                    "polymorphic instantiation memo returned a different semantic type"
                );
            }
            return cached;
        }

        self.polymorphic_stats.miss();
        let fresh = compute();
        let mut map = self
            .polymorphic_instantiations
            .lock()
            .expect("polymorphic memo lock poisoned");
        if let Some((stored_key, existing)) = map.get_key_value(&key) {
            return if stored_key.representation_is_exact(&key) {
                existing.clone()
            } else {
                fresh
            };
        }
        map.insert(key, fresh.clone());
        self.polymorphic_stats.first_write();
        fresh
    }

    #[cfg(all(feature = "cli", feature = "surface"))]
    pub(crate) fn observe_macros(
        &self,
        artifacts: &UserMacroArtifactMemo,
        observer: crate::timing::check::Macros,
    ) {
        let profile = std::sync::Arc::new(observer);
        for cell in [
            &self.user_macro.observer,
            &self.user_macro_prepared.observer,
            &artifacts.entries.observer,
        ] {
            assert!(cell.set(profile.clone()).is_ok(), "fresh check scope");
        }
    }

    #[cfg(all(feature = "cli", feature = "surface"))]
    pub(crate) fn macro_observer(&self) -> Option<&crate::timing::check::Macros> {
        self.user_macro.observer.get().map(AsRef::as_ref)
    }

    #[cfg(feature = "surface")]
    pub fn user_macro_template_or_compute<E, F, V>(
        &self,
        key: UserMacroMemoKey,
        compute: F,
        verify: V,
    ) -> Result<UserMacroTemplateResult, E>
    where
        F: FnOnce() -> Result<UserMacroTemplateResult, E>,
        V: Fn(&UserMacroTemplateResult),
    {
        self.user_macro.get_or_try_compute_matching(
            key,
            &self.user_macro_stats,
            compute,
            "user macro memo lock poisoned",
            verify,
            UserMacroMemoKey::reuse_matches,
        )
    }

    #[cfg(feature = "surface")]
    pub fn user_macro_prepared_or_try_compute<E, F>(
        &self,
        key: UserMacroPreparedKey,
        compute: F,
    ) -> Result<PreparedUserMacro, E>
    where
        F: FnOnce() -> Result<PreparedUserMacro, E>,
    {
        self.user_macro_prepared.get_or_try_compute(
            key,
            &self.user_macro_prepared_stats,
            compute,
            "user macro prepared memo lock poisoned",
            |_| {},
        )
    }

    #[cfg(feature = "surface")]
    pub fn user_macro_prepared_caches_for_module(
        &self,
        module_path: &str,
    ) -> PreparedUserMacroCaches {
        let mut caches = self
            .user_macro_prepared_caches
            .lock()
            .expect("user macro prepared cache-bundle lock poisoned");
        let entry = caches.entry(module_path.to_owned()).or_default();
        entry.eval_function_cache = self.user_macro_eval_function_cache.clone();
        entry.clone()
    }
}

#[derive(Clone)]
pub struct PolymorphicInstantiationKey<P>
where
    P: Phase,
{
    scheme: InternedType<P>,
    type_args: Vec<InternedType<P>>,
}

impl<P> PartialEq for PolymorphicInstantiationKey<P>
where
    P: Phase,
{
    fn eq(&self, other: &Self) -> bool {
        self.scheme == other.scheme && self.type_args == other.type_args
    }
}

impl<P> Eq for PolymorphicInstantiationKey<P> where P: Phase {}

impl<P> Hash for PolymorphicInstantiationKey<P>
where
    P: Phase,
{
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.scheme.hash(state);
        self.type_args.hash(state);
    }
}

impl<P> PolymorphicInstantiationKey<P>
where
    P: Phase + Clone,
{
    pub fn new(scheme: InternedType<P>, type_args: Vec<InternedType<P>>) -> Self {
        Self::try_new(scheme, type_args).expect(
            "an open type-inference goal cannot enter the package-wide polymorphic-instantiation memo; close and zonk its owning domain first",
        )
    }

    pub fn try_new(scheme: InternedType<P>, type_args: Vec<InternedType<P>>) -> Option<Self> {
        if super::type_contains_goal(scheme.as_type())
            || type_args
                .iter()
                .any(|arg| super::type_contains_goal(arg.as_type()))
        {
            return None;
        }
        Some(Self { scheme, type_args })
    }

    fn representation_is_exact(&self, other: &Self) -> bool {
        self.scheme.representation_is_exact(&other.scheme)
            && self.type_args.len() == other.type_args.len()
            && self
                .type_args
                .iter()
                .zip(&other.type_args)
                .all(|(left, right)| left.representation_is_exact(right))
    }
}

#[cfg(feature = "surface")]
#[derive(Clone)]
pub struct UserMacroMemoKey {
    module_path: String,
    macro_name: String,
    inputs: Vec<UserMacroMemoInputKey>,
    result_type: Option<PresentedTypeMemoKey>,
    // Exact reference guards share the existing semantic-key collision slot.
    reuse_guards: Vec<UserMacroReuseGuard>,
}

#[cfg(feature = "surface")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum UserMacroMemoInputKey {
    ComptimeProof,
    Type(PresentedTypeMemoKey),
    NaturalResult,
    Term(usize, PresentedTypeMemoKey),
    BoundTerm(String, PresentedTypeMemoKey),
    ResidualShape(PresentedTypeMemoKey),
    CapturedTerm(PresentedTypeMemoKey),
}

#[cfg(feature = "surface")]
#[derive(Clone)]
enum UserMacroReuseGuard {
    Type(crate::normalization::ReflectedSnapshotKey),
    CapturedTerm(crate::normalization::CheckedSnapshotKey),
    Import(UserMacroTemplateGeneratedImport),
    Export(String, crate::normalization::ReflectedVariable),
}

#[cfg(feature = "surface")]
impl UserMacroReuseGuard {
    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Type(a), Self::Type(b)) => a == b && a.presentation_matches(b),
            (Self::CapturedTerm(a), Self::CapturedTerm(b)) => a == b && a.presentation_matches(b),
            (Self::Import(a), Self::Import(b)) => a == b,
            (Self::Export(x, a), Self::Export(y, b)) => x == y && a.same_reference(b),
            _ => false,
        }
    }
}

#[cfg(feature = "surface")]
impl UserMacroMemoInputKey {
    fn presentation_matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::ComptimeProof, Self::ComptimeProof)
            | (Self::NaturalResult, Self::NaturalResult) => true,
            (Self::Type(a), Self::Type(b))
            | (Self::ResidualShape(a), Self::ResidualShape(b))
            | (Self::CapturedTerm(a), Self::CapturedTerm(b)) => a.presentation_matches(b),
            (Self::Term(i, a), Self::Term(j, b)) => i == j && a.presentation_matches(b),
            (Self::BoundTerm(i, a), Self::BoundTerm(j, b)) => i == j && a.presentation_matches(b),
            _ => false,
        }
    }
}

#[cfg(feature = "surface")]
impl PartialEq for UserMacroMemoKey {
    fn eq(&self, other: &Self) -> bool {
        self.module_path == other.module_path
            && self.macro_name == other.macro_name
            && self.inputs == other.inputs
    }
}
#[cfg(feature = "surface")]
impl Eq for UserMacroMemoKey {}
#[cfg(feature = "surface")]
impl Hash for UserMacroMemoKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.module_path.hash(state);
        self.macro_name.hash(state);
        self.inputs.hash(state);
    }
}

#[cfg(feature = "surface")]
impl UserMacroMemoKey {
    pub(crate) fn new(
        module_path: String,
        macro_name: String,
        inputs: Vec<UserMacroMemoInputKey>,
    ) -> Self {
        Self {
            module_path,
            macro_name,
            inputs,
            result_type: None,
            reuse_guards: Vec::new(),
        }
    }

    pub(crate) fn push_type_reflection_guard(
        &mut self,
        guard: crate::normalization::ReflectedSnapshotKey,
    ) {
        self.reuse_guards.push(UserMacroReuseGuard::Type(guard));
    }

    pub(crate) fn push_captured_reflection_guard(
        &mut self,
        guard: crate::normalization::CheckedSnapshotKey,
    ) {
        self.reuse_guards
            .push(UserMacroReuseGuard::CapturedTerm(guard));
    }

    // The artifact consumes the captured imports. Export alignment consumes
    // the preferred spelling and binding before the template is memoized.
    pub(crate) fn push_context_guards(
        &mut self,
        imports: &[UserMacroTemplateGeneratedImport],
        exports: &[(String, crate::normalization::ReflectedVariable)],
    ) {
        self.reuse_guards
            .extend(imports.iter().cloned().map(UserMacroReuseGuard::Import));
        self.reuse_guards.extend(
            exports
                .iter()
                .cloned()
                .map(|(name, var)| UserMacroReuseGuard::Export(name, var)),
        );
    }

    pub(crate) fn with_result_type(mut self, result_type: Option<PresentedTypeMemoKey>) -> Self {
        self.result_type = result_type;
        self
    }

    pub(crate) fn reuse_matches(&self, other: &Self) -> bool {
        self.reuse_guards.len() == other.reuse_guards.len()
            && self
                .reuse_guards
                .iter()
                .zip(&other.reuse_guards)
                .all(|(a, b)| a.matches(b))
            && self.inputs.len() == other.inputs.len()
            && self
                .inputs
                .iter()
                .zip(&other.inputs)
                .all(|(a, b)| a.presentation_matches(b))
            && match (&self.result_type, &other.result_type) {
                (Some(a), Some(b)) => a.presentation_matches(b),
                (None, None) => true,
                _ => false,
            }
    }
}

#[cfg(feature = "surface")]
#[derive(Clone, Debug)]
pub struct UserMacroTemplate {
    pub checked: crate::normalization::CheckedTerm,
}

#[cfg(feature = "surface")]
impl UserMacroTemplate {
    pub fn result_ty(&self) -> &Type<UncheckedPrime> {
        self.checked.ty()
    }
}

#[cfg(feature = "surface")]
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct UserMacroTemplateGeneratedImport {
    pub module_path: String,
    pub alias: String,
}

#[cfg(feature = "surface")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct UserMacroArtifactKey {
    macro_module_path: String,
    macro_name: String,
    capture_imports: Vec<UserMacroTemplateGeneratedImport>,
}

#[cfg(feature = "surface")]
impl UserMacroArtifactKey {
    pub(crate) fn new(
        macro_module_path: String,
        macro_name: String,
        capture_imports: Vec<UserMacroTemplateGeneratedImport>,
    ) -> Self {
        Self {
            macro_module_path,
            macro_name,
            capture_imports,
        }
    }
}

#[cfg(feature = "surface")]
pub(crate) use crate::normalization::UserMacroEvalArtifactPair;

#[cfg(feature = "surface")]
#[derive(Default)]
pub(crate) struct UserMacroArtifactMemo {
    entries: SingleflightMemo<UserMacroArtifactKey, std::sync::Arc<UserMacroEvalArtifactPair>>,
    stats: MemoStats,
}

#[cfg(feature = "surface")]
impl UserMacroArtifactMemo {
    pub(crate) fn get_or_try_compute<E, F, V>(
        &self,
        key: UserMacroArtifactKey,
        compute: F,
        verify: V,
    ) -> Result<std::sync::Arc<UserMacroEvalArtifactPair>, E>
    where
        F: FnOnce() -> Result<UserMacroEvalArtifactPair, E>,
        V: Fn(&std::sync::Arc<UserMacroEvalArtifactPair>),
    {
        self.entries.get_or_try_compute(
            key,
            &self.stats,
            || compute().map(std::sync::Arc::new),
            "user macro artifact memo lock poisoned",
            verify,
        )
    }

    #[cfg(test)]
    pub(crate) fn wait_for_waiters(&self, count: usize) {
        self.entries.wait_for_waiters(count);
    }

    #[cfg(any(feature = "cli", test))]
    pub(crate) fn snapshot(&self) -> CacheSnapshot {
        self.stats.snapshot()
    }
}

#[cfg(feature = "surface")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroRejection {
    pub(crate) message: String,
    // Resolved only at replay. Identical input types can occur at different
    // locations, under different aliases, or with a computed product.
    pub(crate) target: Option<Box<crate::normalization::DiagnosticTarget>>,
}

#[cfg(all(test, feature = "surface"))]
impl From<&str> for MacroRejection {
    fn from(message: &str) -> Self {
        Self {
            message: message.to_owned(),
            target: None,
        }
    }
}

#[cfg(feature = "surface")]
pub type UserMacroTemplateResult = Result<UserMacroTemplate, MacroRejection>;

#[cfg(feature = "surface")]
#[derive(Clone, Default)]
pub struct PreparedUserMacroCaches {
    pub(crate) fn_closure_cache: crate::normalization::SharedFnClosureCache,
    pub(crate) eval_function_cache: crate::normalization::SharedEvalFunctionCache,
    pub(crate) type_view_cache: crate::normalization::SharedTypeViewCache,
    pub(crate) exact_call_memo_cache: crate::normalization::SharedExactCallMemoCache,
}

#[cfg(feature = "surface")]
#[derive(Clone)]
pub struct PreparedUserMacro {
    pub(crate) value: crate::normalization::Value,
    pub(crate) fn_closure_cache: crate::normalization::SharedFnClosureCache,
    pub(crate) eval_function_cache: crate::normalization::SharedEvalFunctionCache,
    pub(crate) type_view_cache: crate::normalization::SharedTypeViewCache,
    pub(crate) exact_call_memo_cache: crate::normalization::SharedExactCallMemoCache,
}

#[cfg(feature = "surface")]
impl PreparedUserMacro {
    pub(crate) fn new(
        value: crate::normalization::Value,
        fn_closure_cache: crate::normalization::SharedFnClosureCache,
        eval_function_cache: crate::normalization::SharedEvalFunctionCache,
        type_view_cache: crate::normalization::SharedTypeViewCache,
        exact_call_memo_cache: crate::normalization::SharedExactCallMemoCache,
    ) -> Self {
        Self {
            value,
            fn_closure_cache,
            eval_function_cache,
            type_view_cache,
            exact_call_memo_cache,
        }
    }
}

#[cfg(feature = "surface")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum UserMacroPreparedPurpose {
    Template,
}

#[cfg(feature = "surface")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct UserMacroPreparedKey {
    module_path: String,
    macro_name: String,
    purpose: UserMacroPreparedPurpose,
}

#[cfg(feature = "surface")]
impl UserMacroPreparedKey {
    pub(crate) fn new(
        module_path: String,
        macro_name: String,
        purpose: UserMacroPreparedPurpose,
    ) -> Self {
        Self {
            module_path,
            macro_name,
            purpose,
        }
    }
}

pub struct MemoSnapshot {
    pub polymorphic_instantiations: CacheSnapshot,
    pub user_macro_timings: UserMacroTimingSnapshot,
    #[cfg(feature = "surface")]
    pub user_macro: CacheSnapshot,
    #[cfg(feature = "surface")]
    pub user_macro_prepared: CacheSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheSnapshot {
    pub hits: usize,
    pub misses: usize,
    pub first_writes: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserMacroTimingSnapshot {
    pub prepared_eval: Duration,
    pub prepared_hits: usize,
    pub prepared_misses: usize,
    pub prepared_first_writes: usize,
    pub artifact_hits: usize,
    pub artifact_misses: usize,
    pub artifact_first_writes: usize,
    pub template_eval: Duration,
    pub template_replay: Duration,
    pub template_memo_total: Duration,
    pub template_batch_obligations: usize,
    pub template_batch_unique: usize,
    pub template_batch_key: Duration,
    pub template_batch_compute: Duration,
    pub template_batch_replay_loop: Duration,
    #[cfg(feature = "surface")]
    pub eval: crate::normalization::EvalMetricsSnapshot,
}

#[cfg(feature = "surface")]
struct SingleflightMemo<K, V> {
    state: Mutex<SingleflightMemoState<K, V>>,
    ready: Condvar,
    #[cfg(feature = "cli")]
    observer: std::sync::OnceLock<std::sync::Arc<crate::timing::check::Macros>>,
    #[cfg(test)]
    waiting: AtomicUsize,
}

#[cfg(feature = "surface")]
struct SingleflightMemoState<K, V> {
    values: HashMap<K, V>,
    inflight: HashSet<K>,
}

#[cfg(feature = "surface")]
impl<K, V> Default for SingleflightMemoState<K, V> {
    fn default() -> Self {
        Self {
            values: HashMap::new(),
            inflight: HashSet::new(),
        }
    }
}

#[cfg(feature = "surface")]
impl<K, V> Default for SingleflightMemo<K, V> {
    fn default() -> Self {
        Self {
            state: Mutex::new(SingleflightMemoState::default()),
            ready: Condvar::new(),
            #[cfg(feature = "cli")]
            observer: Default::default(),
            #[cfg(test)]
            waiting: AtomicUsize::new(0),
        }
    }
}

#[cfg(feature = "surface")]
struct SingleflightGuard<'a, K: Eq + Hash, V> {
    memo: &'a SingleflightMemo<K, V>,
    key: Option<K>,
}

#[derive(Default)]
struct MemoStats {
    hits: AtomicUsize,
    misses: AtomicUsize,
    first_writes: AtomicUsize,
}

#[derive(Default)]
struct UserMacroTimings {
    prepared_eval: AtomicDuration,
    template_eval: AtomicDuration,
    template_replay: AtomicDuration,
    template_memo_total: AtomicDuration,
    template_batch_obligations: AtomicUsize,
    template_batch_unique: AtomicUsize,
    template_batch_key: AtomicDuration,
    template_batch_compute: AtomicDuration,
    template_batch_replay_loop: AtomicDuration,
    #[cfg(feature = "surface")]
    eval: crate::normalization::EvalMetrics,
}

#[derive(Default)]
struct AtomicDuration {
    nanos: AtomicU64,
}

impl MemoStats {
    fn hit(&self) {
        self.hits.fetch_add(1, Ordering::Relaxed);
    }

    fn miss(&self) {
        self.misses.fetch_add(1, Ordering::Relaxed);
    }

    fn first_write(&self) {
        self.first_writes.fetch_add(1, Ordering::Relaxed);
    }

    fn snapshot(&self) -> CacheSnapshot {
        CacheSnapshot {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            first_writes: self.first_writes.load(Ordering::Relaxed),
        }
    }

    fn log(&self, name: &str) {
        let snapshot = self.snapshot();
        eprintln!(
            "memo {name}: hits={} misses={} first-writes={}",
            snapshot.hits, snapshot.misses, snapshot.first_writes
        );
    }
}

#[cfg(feature = "surface")]
impl<K, V> SingleflightMemo<K, V>
where
    K: Clone + Eq + Hash,
    V: Clone,
{
    // A test with one cold key holds its first result until every other
    // caller has entered the wait path for that key.
    #[cfg(test)]
    fn wait_for_waiters(&self, count: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while self.waiting.load(Ordering::SeqCst) < count {
            assert!(
                std::time::Instant::now() < deadline,
                "expected {count} callers in the singleflight wait"
            );
            std::thread::yield_now();
        }
    }

    fn get_or_try_compute<E, F, Verify>(
        &self,
        key: K,
        stats: &MemoStats,
        compute: F,
        lock_message: &str,
        verify: Verify,
    ) -> Result<V, E>
    where
        F: FnOnce() -> Result<V, E>,
        Verify: Fn(&V),
    {
        self.get_or_try_compute_matching(key, stats, compute, lock_message, verify, |_, _| true)
    }

    fn get_or_try_compute_matching<E, F, Verify, Reuse>(
        &self,
        key: K,
        stats: &MemoStats,
        compute: F,
        lock_message: &str,
        verify: Verify,
        reuse: Reuse,
    ) -> Result<V, E>
    where
        F: FnOnce() -> Result<V, E>,
        Verify: Fn(&V),
        Reuse: Fn(&K, &K) -> bool,
    {
        let mut compute = Some(compute);
        loop {
            let mut state = self.state.lock().expect(lock_message);
            if let Some((stored_key, cached)) = state.values.get_key_value(&key) {
                if !reuse(stored_key, &key) {
                    stats.miss();
                    drop(state);
                    return compute.take().expect("singleflight compute used once")();
                }
                let cached = cached.clone();
                stats.hit();
                drop(state);
                if memo_verify_enabled() {
                    verify(&cached);
                }
                return Ok(cached);
            }
            if state.inflight.insert(key.clone()) {
                stats.miss();
                break;
            }
            #[cfg(test)]
            self.waiting.fetch_add(1, Ordering::SeqCst);
            #[cfg(feature = "cli")]
            let start = self.observer.get().map(|o| (o, std::time::Instant::now()));
            drop(self.ready.wait(state).expect(lock_message));
            #[cfg(feature = "cli")]
            if let Some((observer, start)) = start {
                let elapsed = start.elapsed();
                observer.recorder.access(|data| data.waits += elapsed);
            }
            #[cfg(test)]
            self.waiting.fetch_sub(1, Ordering::SeqCst);
        }

        let mut guard = SingleflightGuard {
            memo: self,
            key: Some(key.clone()),
        };
        let computed = compute.take().expect("singleflight compute used once")();
        let mut state = self.state.lock().expect(lock_message);
        let result = match computed {
            Ok(value) => {
                let value = match state.values.entry(key.clone()) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(value.clone());
                        stats.first_write();
                        value
                    }
                };
                Ok(value)
            }
            Err(error) => Err(error),
        };
        let removed = state.inflight.remove(&key);
        debug_assert!(removed);
        drop(state);
        self.ready.notify_all();
        guard.key = None;
        result
    }
}

#[cfg(feature = "surface")]
impl<K, V> Drop for SingleflightGuard<'_, K, V>
where
    K: Eq + Hash,
{
    fn drop(&mut self) {
        let Some(key) = self.key.take() else {
            return;
        };
        if let Ok(mut state) = self.memo.state.lock() {
            state.inflight.remove(&key);
        }
        self.memo.ready.notify_all();
    }
}

impl UserMacroTimings {
    fn snapshot(&self) -> UserMacroTimingSnapshot {
        UserMacroTimingSnapshot {
            prepared_eval: self.prepared_eval.snapshot(),
            prepared_hits: 0,
            prepared_misses: 0,
            prepared_first_writes: 0,
            artifact_hits: 0,
            artifact_misses: 0,
            artifact_first_writes: 0,
            template_eval: self.template_eval.snapshot(),
            template_replay: self.template_replay.snapshot(),
            template_memo_total: self.template_memo_total.snapshot(),
            template_batch_obligations: self.template_batch_obligations.load(Ordering::Relaxed),
            template_batch_unique: self.template_batch_unique.load(Ordering::Relaxed),
            template_batch_key: self.template_batch_key.snapshot(),
            template_batch_compute: self.template_batch_compute.snapshot(),
            template_batch_replay_loop: self.template_batch_replay_loop.snapshot(),
            #[cfg(feature = "surface")]
            eval: self.eval.snapshot(),
        }
    }
}

impl AtomicDuration {
    fn add(&self, duration: Duration) {
        self.nanos
            .fetch_add(duration_nanos_u64(duration), Ordering::Relaxed);
    }

    fn snapshot(&self) -> Duration {
        Duration::from_nanos(self.nanos.load(Ordering::Relaxed))
    }
}

fn duration_nanos_u64(duration: Duration) -> u64 {
    duration.as_nanos().try_into().unwrap_or(u64::MAX)
}

#[cfg(test)]
thread_local! {
    // Test-only stand-in for the `KIO_DEBUG_MEMO_VERIFY` variable
    // (installed via `tests::MemoVerifyVar`): the crate forbids
    // `unsafe_code` and edition-2024 `std::env::set_var` is unsafe, so
    // a test cannot set the real variable. It carries the variable's
    // *value* rather than a parsed bool so `memo_verify_enabled`'s
    // parse stays on the tested path.
    static MEMO_VERIFY_VAR_OVERRIDE: std::cell::Cell<Option<&'static str>> =
        const { std::cell::Cell::new(None) };
}

pub fn memo_verify_enabled() -> bool {
    #[cfg(test)]
    let value = MEMO_VERIFY_VAR_OVERRIDE
        .with(std::cell::Cell::get)
        .map(str::to_owned);
    #[cfg(not(test))]
    let value = std::env::var("KIO_DEBUG_MEMO_VERIFY").ok();
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

fn memo_log_enabled() -> bool {
    std::env::var("KIO_DEBUG_MEMO")
        .map(|v| !v.is_empty() && v != "0")
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{Lowered, Meta, Type};
    #[cfg(feature = "surface")]
    use crate::ast::{TypeGoalDomain, TypeGoalOwner, TypeGoalRef, TypeGoalSlot};
    use crate::pass::typecheck_core::TypeInterner;
    use crate::span::Span;
    #[cfg(feature = "surface")]
    use std::sync::Arc;
    #[cfg(feature = "surface")]
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn unit() -> Type<Lowered> {
        Type::Unit {
            meta: Meta::new(Span::new(0, 0)),
        }
    }

    fn bottom() -> Type<Lowered> {
        Type::Bottom {
            meta: Meta::new(Span::new(0, 0)),
        }
    }

    #[cfg(feature = "surface")]
    fn open_goal() -> Type<Lowered> {
        Type::Goal {
            goal: TypeGoalRef::new(
                TypeGoalOwner::new(
                    TypeGoalDomain::new(crate::ast::TypeGoalStoreIdentity::process(7), 0),
                    0,
                ),
                TypeGoalSlot::from_index(0),
            ),
            args: Vec::new(),
            meta: Meta::new(Span::new(0, 0)),
            ext: (),
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn polymorphic_instantiation_key_rejects_open_goals_in_scheme_and_arguments() {
        let interner = TypeInterner::<Lowered>::default();
        let unit = interner.intern(&unit());
        let goal = interner.intern(&open_goal());

        assert!(PolymorphicInstantiationKey::try_new(goal.clone(), vec![unit.clone()]).is_none());
        assert!(PolymorphicInstantiationKey::try_new(unit.clone(), vec![goal.clone()]).is_none());
        assert!(
            std::panic::catch_unwind(|| { PolymorphicInstantiationKey::new(goal, vec![unit]) })
                .is_err()
        );
    }

    /// Installs a thread-local stand-in value for
    /// `KIO_DEBUG_MEMO_VERIFY` for the duration of a test, restoring
    /// the prior override on drop so nested guards and panicking tests
    /// cannot leak the flag into later assertions on this thread.
    struct MemoVerifyVar {
        prior: Option<&'static str>,
    }

    impl MemoVerifyVar {
        fn set(value: &'static str) -> Self {
            let prior = MEMO_VERIFY_VAR_OVERRIDE.with(|cell| cell.replace(Some(value)));
            Self { prior }
        }
    }

    impl Drop for MemoVerifyVar {
        fn drop(&mut self) {
            MEMO_VERIFY_VAR_OVERRIDE.with(|cell| cell.set(self.prior));
        }
    }

    #[cfg(feature = "surface")]
    fn user_macro_key() -> UserMacroMemoKey {
        let ty = unit();
        let ty_key = PresentedTypeMemoKey::from_type(&ty);
        UserMacroMemoKey::new(
            "macros".to_owned(),
            "id".to_owned(),
            vec![
                UserMacroMemoInputKey::Type(ty_key.clone()),
                UserMacroMemoInputKey::NaturalResult,
            ],
        )
    }

    #[cfg(feature = "surface")]
    #[test]
    fn reflection_guards_keep_one_collision_slot_and_reuse_exact_handles() {
        use crate::normalization::{ReflectedSnapshotKey, ReflectedType, ReflectedVariable};
        let ty = Type::<UncheckedPrime>::synth_path(vec!["A".into()], Vec::new(), Span::new(0, 1));
        let reference = ReflectedVariable::live("A".into(), 0);
        let first = ReflectedType::new(ty.clone(), "closed input")
            .unwrap()
            .with_lexical_bindings([("A".into(), reference)]);
        let other = ReflectedType::new(ty, "closed input")
            .unwrap()
            .with_lexical_bindings([("A".into(), ReflectedVariable::live("A".into(), 0))]);
        let memo = MemoCtx::<crate::ast::Lowered>::default();
        for (value, expected) in [(&first, "first"), (&other, "other"), (&first, "first")] {
            let mut key = UserMacroMemoKey::new(
                "provider".into(),
                "entry".into(),
                vec![UserMacroMemoInputKey::Type(
                    PresentedTypeMemoKey::from_type(value.as_type()),
                )],
            );
            let mut budget = crate::normalization::EXACT_CALL_MEMO_KEY_BUDGET;
            key.push_type_reflection_guard(
                ReflectedSnapshotKey::new(value, &mut budget).expect("small key"),
            );
            let result = memo
                .user_macro_template_or_compute(key, || Ok::<_, ()>(Err(expected.into())), |_| {})
                .unwrap();
            assert_eq!(result.unwrap_err(), expected.into());
        }
        assert_eq!(
            memo.snapshot().user_macro,
            CacheSnapshot {
                misses: 2,
                hits: 1,
                first_writes: 1
            }
        );
        assert_eq!(memo.user_macro.state.lock().unwrap().values.len(), 1);
    }

    #[cfg(feature = "surface")]
    fn user_macro_prepared_key() -> UserMacroPreparedKey {
        UserMacroPreparedKey::new(
            "macros".to_owned(),
            "id".to_owned(),
            UserMacroPreparedPurpose::Template,
        )
    }

    #[cfg(feature = "surface")]
    fn empty_user_macro_artifact() -> UserMacroEvalArtifactPair {
        UserMacroEvalArtifactPair::unit_for_test("implementation")
    }

    #[test]
    fn polymorphic_instantiation_records_miss_write_then_hit() {
        let interner = TypeInterner::<Lowered>::default();
        let memo = MemoCtx::<Lowered>::default();
        let ty = interner.intern(&unit());
        let key = PolymorphicInstantiationKey::new(ty.clone(), Vec::new());

        let first = memo.polymorphic_instantiation(key.clone(), || ty.clone());
        let second = memo.polymorphic_instantiation(key, || ty.clone());

        assert_eq!(first, second);
        let stats = memo.snapshot().polymorphic_instantiations;
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.first_writes, 1);
        assert_eq!(stats.hits, 1);
    }

    #[test]
    fn polymorphic_instantiation_presentation_miss_retains_the_callers_exact_view() {
        let interner = TypeInterner::<Lowered>::default();
        let memo = MemoCtx::<Lowered>::default();
        let first_scheme = Type::Unit {
            meta: Meta::new(Span::new(1, 2)),
        };
        let second_scheme = Type::Unit {
            meta: Meta::new(Span::new(10, 11)),
        };
        let first_key =
            PolymorphicInstantiationKey::new(interner.intern(&first_scheme), Vec::new());
        let second_key =
            PolymorphicInstantiationKey::new(interner.intern(&second_scheme), Vec::new());
        let first_view = Type::Unit {
            meta: Meta::new(Span::new(3, 4)),
        };
        let second_view = Type::Unit {
            meta: Meta::new(Span::new(30, 31)),
        };
        let computes = std::cell::Cell::new(0usize);

        let first = memo.polymorphic_instantiation(first_key, || {
            computes.set(computes.get() + 1);
            interner.intern(&first_view)
        });
        let second = memo.polymorphic_instantiation(second_key, || {
            computes.set(computes.get() + 1);
            interner.intern(&second_view)
        });

        assert!(
            first.ptr_eq(&second),
            "the semantic memo node remains shared"
        );
        assert_eq!(first.as_type().span(), Span::new(3, 4));
        assert_eq!(second.as_type().span(), Span::new(30, 31));
        assert_eq!(computes.get(), 2);
        let stats = memo.snapshot().polymorphic_instantiations;
        assert_eq!(stats.misses, 2);
        assert_eq!(stats.first_writes, 1);
        assert_eq!(stats.hits, 0);
    }

    #[test]
    fn memo_verify_gate_parses_injected_variable_shapes() {
        {
            let _var = MemoVerifyVar::set("1");
            assert!(memo_verify_enabled());
        }
        {
            let _var = MemoVerifyVar::set("yes");
            assert!(memo_verify_enabled());
        }
        {
            let _var = MemoVerifyVar::set("0");
            assert!(!memo_verify_enabled());
        }
        {
            let _var = MemoVerifyVar::set("");
            assert!(!memo_verify_enabled());
        }
        assert!(
            !memo_verify_enabled(),
            "dropping a guard should restore the prior (absent) override"
        );
    }

    #[test]
    fn memo_verify_on_recomputes_memo_hits() {
        let _var = MemoVerifyVar::set("1");
        let interner = TypeInterner::<Lowered>::default();
        let memo = MemoCtx::<Lowered>::default();
        let ty = interner.intern(&unit());
        let key = PolymorphicInstantiationKey::new(ty.clone(), Vec::new());
        let computes = std::cell::Cell::new(0usize);

        let first = memo.polymorphic_instantiation(key.clone(), || {
            computes.set(computes.get() + 1);
            ty.clone()
        });
        assert_eq!(computes.get(), 1);
        let second = memo.polymorphic_instantiation(key, || {
            computes.set(computes.get() + 1);
            ty.clone()
        });

        assert_eq!(first, second);
        assert_eq!(
            computes.get(),
            2,
            "the verify path should recompute on the memo hit"
        );
        let stats = memo.snapshot().polymorphic_instantiations;
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.hits, 1);
    }

    #[test]
    fn memo_verify_off_skips_hit_recompute() {
        let _var = MemoVerifyVar::set("0");
        let interner = TypeInterner::<Lowered>::default();
        let memo = MemoCtx::<Lowered>::default();
        let ty = interner.intern(&unit());
        let key = PolymorphicInstantiationKey::new(ty.clone(), Vec::new());
        let computes = std::cell::Cell::new(0usize);

        let first = memo.polymorphic_instantiation(key.clone(), || {
            computes.set(computes.get() + 1);
            ty.clone()
        });
        let second = memo.polymorphic_instantiation(key, || {
            computes.set(computes.get() + 1);
            ty.clone()
        });

        assert_eq!(first, second);
        assert_eq!(
            computes.get(),
            1,
            "with verify off, the memo hit should not recompute"
        );
    }

    #[test]
    #[should_panic(expected = "polymorphic instantiation memo returned a different semantic type")]
    fn memo_verify_panics_on_recompute_mismatch() {
        let _var = MemoVerifyVar::set("1");
        let interner = TypeInterner::<Lowered>::default();
        let memo = MemoCtx::<Lowered>::default();
        let unit_ty = interner.intern(&unit());
        let bottom_ty = interner.intern(&bottom());
        let key = PolymorphicInstantiationKey::new(unit_ty.clone(), Vec::new());

        let _ = memo.polymorphic_instantiation(key.clone(), || unit_ty.clone());
        let _ = memo.polymorphic_instantiation(key, || bottom_ty.clone());
    }

    #[cfg(feature = "surface")]
    #[test]
    fn artifact_memo_verify_on_checks_hits() {
        let _var = MemoVerifyVar::set("1");
        let memo = UserMacroArtifactMemo::default();
        let key = UserMacroArtifactKey::new("macros".to_owned(), "id".to_owned(), Vec::new());
        let verifies = std::cell::Cell::new(0usize);

        memo.get_or_try_compute(
            key.clone(),
            || Ok::<_, ()>(empty_user_macro_artifact()),
            |_| verifies.set(verifies.get() + 1),
        )
        .expect("cold artifact memo entry");
        memo.get_or_try_compute(
            key,
            || Ok::<_, ()>(empty_user_macro_artifact()),
            |_| verifies.set(verifies.get() + 1),
        )
        .expect("warm artifact memo entry");

        assert_eq!(verifies.get(), 1, "the artifact hit must be verified");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn user_macro_template_singleflight_shares_parallel_cold_miss() {
        let memo = Arc::new(MemoCtx::<Lowered>::default());
        let key = user_macro_key();
        let compute_calls = Arc::new(AtomicUsize::new(0));
        const CALLERS: usize = 8;
        let handles: Vec<_> = (0..CALLERS)
            .map(|_| {
                let memo = Arc::clone(&memo);
                let key = key.clone();
                let compute_calls = Arc::clone(&compute_calls);
                std::thread::spawn(move || {
                    memo.user_macro_template_or_compute(
                        key,
                        || {
                            assert_eq!(compute_calls.fetch_add(1, Ordering::SeqCst), 0);
                            memo.user_macro.wait_for_waiters(CALLERS - 1);
                            Ok::<UserMacroTemplateResult, ()>(Err("cached".into()))
                        },
                        |_| {},
                    )
                    .expect("singleflight compute should succeed")
                })
            })
            .collect();

        for handle in handles {
            match handle.join().expect("worker should not panic") {
                Err(report) => assert_eq!(report.message, "cached"),
                Ok(_) => panic!("test value should be a cached user-macro diagnostic"),
            }
        }
        assert_eq!(compute_calls.load(Ordering::SeqCst), 1);
        let stats = memo.snapshot().user_macro;
        assert_eq!(stats.misses, 1);
        assert_eq!(stats.first_writes, 1);
        assert_eq!(stats.hits, 7);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn user_macro_prepared_singleflight_shares_parallel_cold_miss() {
        let memo = Arc::new(MemoCtx::<Lowered>::default());
        let key = user_macro_prepared_key();
        let compute_calls = Arc::new(AtomicUsize::new(0));
        const CALLERS: usize = 8;
        let handles: Vec<_> = (0..CALLERS)
            .map(|_| {
                let memo = Arc::clone(&memo);
                let key = key.clone();
                let compute_calls = Arc::clone(&compute_calls);
                std::thread::spawn(move || {
                    memo.user_macro_prepared_or_try_compute(key, || {
                        assert_eq!(compute_calls.fetch_add(1, Ordering::SeqCst), 0);
                        memo.user_macro_prepared.wait_for_waiters(CALLERS - 1);
                        Ok::<_, ()>(PreparedUserMacro::new(
                            crate::normalization::Value::Unit,
                            crate::normalization::SharedFnClosureCache::default(),
                            crate::normalization::SharedEvalFunctionCache::default(),
                            crate::normalization::SharedTypeViewCache::default(),
                            crate::normalization::SharedExactCallMemoCache::default(),
                        ))
                    })
                    .expect("prepared singleflight compute should succeed")
                })
            })
            .collect();

        for handle in handles {
            assert!(matches!(
                handle.join().expect("worker should not panic").value,
                crate::normalization::Value::Unit
            ));
        }
        assert_eq!(compute_calls.load(Ordering::SeqCst), 1);
        let snapshot = memo.snapshot();
        assert_eq!(snapshot.user_macro_prepared.misses, 1);
        assert_eq!(snapshot.user_macro_prepared.first_writes, 1);
        assert_eq!(snapshot.user_macro_prepared.hits, 7);
        assert_eq!(snapshot.user_macro_timings.prepared_misses, 1);
        assert_eq!(snapshot.user_macro_timings.prepared_first_writes, 1);
        assert_eq!(snapshot.user_macro_timings.prepared_hits, 7);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn user_macro_prepared_caches_share_compiled_functions_package_wide() {
        let memo = MemoCtx::<Lowered>::default();

        let first = memo.user_macro_prepared_caches_for_module("macros");
        let second = memo.user_macro_prepared_caches_for_module("macros");
        let other = memo.user_macro_prepared_caches_for_module("other_macros");

        assert!(
            first
                .eval_function_cache
                .ptr_eq(&second.eval_function_cache)
        );
        assert!(first.eval_function_cache.ptr_eq(&other.eval_function_cache));
        assert!(
            first
                .exact_call_memo_cache
                .ptr_eq(&second.exact_call_memo_cache)
        );
        assert!(
            !first
                .exact_call_memo_cache
                .ptr_eq(&other.exact_call_memo_cache)
        );
        let cache_count = memo
            .user_macro_prepared_caches
            .lock()
            .expect("user macro prepared cache-bundle lock poisoned")
            .len();
        assert_eq!(cache_count, 2);
    }
}
