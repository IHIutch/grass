use std::rc::Rc;
use std::{cell::RefCell, mem};

use rustc_hash::{FxHashMap, FxHashSet};

fn new_scope_map<V>() -> ScopeMap<V> {
    ScopeMap::default()
}

use codemap::{Span, Spanned};

use super::function_cache::Tracker;
use crate::{
    ast::Mixin,
    builtin::GLOBAL_FUNCTIONS,
    common::{Identifier, ScopeMap},
    error::SassResult,
    value::{SassFunction, Value},
};

type SharedMap<V> = Rc<RefCell<ScopeMap<V>>>;

/// One level of a [`Scopes`] stack.
///
/// Each map is an `Rc<RefCell<..>>` because [`Scopes::new_closure`] shares
/// map instances with closures, so that mutations in enclosing scopes are
/// visible to them.
///
/// The mixin and function maps are created on first use. Most levels never
/// declare a mixin or function: the parser rejects those declarations inside
/// callables, control-flow blocks and content blocks, which are where nearly
/// every scope is entered. A level without its maps behaves exactly like one
/// with empty maps.
///
/// Invariant: a level whose mixin or function map is missing belongs to one
/// stack only. Creating the map later is therefore invisible to everyone
/// else, and correct. Every way of sharing levels with a closure
/// ([`Scopes::capture`], [`Scopes::new_closure`]) completes the levels first,
/// or (for a frame copied from an already captured environment) finds them
/// complete.
#[derive(Debug, Clone)]
struct Level {
    variables: SharedMap<Value>,
    mixins: Option<SharedMap<Mixin>>,
    functions: Option<SharedMap<SassFunction>>,
}

impl Level {
    #[inline]
    fn is_complete(&self) -> bool {
        self.mixins.is_some() && self.functions.is_some()
    }
}

/// Scope stack for variable, mixin, and function lookups.
///
/// The outer Vec is owned directly (no Rc<RefCell<>>), eliminating 2 layers of
/// indirection per variable lookup compared to the previous design.
#[allow(clippy::type_complexity)]
#[derive(Debug, Default)]
pub(crate) struct Scopes {
    levels: Vec<Level>,
    /// Where the most recently read or written variable lives. A `Cell` so
    /// that borrowed reads ([`Self::var_ref`]) can update it through `&self`.
    pub last_variable_index: std::cell::Cell<Option<(Identifier, usize)>>,
    /// The scope pool and the dependency tracker of this compile.
    shared: Rc<Shared>,
    /// Per-scope spans of each variable's declaration-value expression —
    /// grass's equivalent of dart-sass's `Environment.variableNodes`, used
    /// for the source-map second segment on `b: $var` declarations.
    ///
    /// `None` unless source maps are enabled (`enable_span_tracking`), so the
    /// maps-off cost is a single never-taken branch at the few maintenance
    /// sites; `get_var` and `insert_var` themselves are untouched. When
    /// `Some`, the outer Vec stays in lockstep with `levels` (same length,
    /// same sharing via `new_closure`). These maps never enter the
    /// `ScopePool`; they hold only `Copy` spans, so dropping them cannot
    /// re-enter the pool.
    variable_spans: Option<Box<Vec<Rc<RefCell<FxHashMap<Identifier, Span>>>>>>,
}

/// Shared by every scope stack of one compilation (closures and module
/// environments alike).
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// Its recycled maps are empty; its `retired` maps do hold callables and
    /// so form cycles, which `Visitor` teardown breaks through
    /// [`DrainedScopes::drain_retired`].
    pool: RefCell<ScopePool>,
    /// What running functions depend on.
    pub tracker: Tracker,
}

#[derive(Debug, Default)]
struct ScopePool {
    variables: Vec<SharedMap<Value>>,
    mixins: Vec<SharedMap<Mixin>>,
    functions: Vec<SharedMap<SassFunction>>,
    level_vecs: Vec<Vec<Level>>,
    /// Exited scope maps that a closure still shares, such as the scope of a
    /// style rule that declared a mixin. They stay in use for as long as the
    /// closure does, so they are kept here until teardown empties them (#9).
    retired_variables: Vec<SharedMap<Value>>,
    retired_mixins: Vec<SharedMap<Mixin>>,
    retired_functions: Vec<SharedMap<SassFunction>>,
    // A custom builtin may keep a Value (including a nested callable) after
    // teardown. Every user callable captures this pool through its environment.
    // Keep the arena until the last capture drops, even on errors or unwinding.
    arena: Option<Rc<bumpalo::Bump>>,
}

impl ScopePool {
    fn take_mixins(&mut self) -> SharedMap<Mixin> {
        self.mixins
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())))
    }

    fn take_functions(&mut self) -> SharedMap<SassFunction> {
        self.functions
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())))
    }
}

/// Returns an exited scope's map to the pool, or retires it if a closure
/// still shares it: if it holds that closure's own callable, the two form a
/// cycle (#9).
///
/// The pool borrow must never span content drops: cascading `Environment`
/// drops can re-enter the pool, so the map is cleared first.
#[inline]
fn release_map<V>(
    pool: &RefCell<ScopePool>,
    map: SharedMap<V>,
    free: fn(&mut ScopePool) -> &mut Vec<SharedMap<V>>,
    retired: fn(&mut ScopePool) -> &mut Vec<SharedMap<V>>,
) {
    if Rc::strong_count(&map) == 1 {
        map.borrow_mut().clear();
        let mut pool = pool.borrow_mut();
        let free = free(&mut pool);
        if free.len() < Scopes::MAX_POOL_SIZE {
            free.push(map);
        }
    } else {
        retired(&mut pool.borrow_mut()).push(map);
    }
}

/// Shares every level, like [`Scopes::new_closure`] (whose completeness
/// requirement applies).
impl Clone for Scopes {
    fn clone(&self) -> Self {
        self.new_closure()
    }
}

impl Scopes {
    pub fn new() -> Self {
        Self {
            // The global level is always complete: modules expose its maps.
            levels: vec![Level {
                variables: Rc::new(RefCell::new(new_scope_map())),
                mixins: Some(Rc::new(RefCell::new(new_scope_map()))),
                functions: Some(Rc::new(RefCell::new(new_scope_map()))),
            }],
            last_variable_index: std::cell::Cell::new(None),
            shared: Rc::default(),
            variable_spans: None,
        }
    }

    pub(super) fn retain_arena(&mut self, arena: &Rc<bumpalo::Bump>) {
        let shared = Rc::get_mut(&mut self.shared).expect("fresh root scope pool");
        shared.pool.get_mut().arena = Some(Rc::clone(arena));
    }

    pub(super) fn same_compilation(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.shared, &other.shared)
    }

    /// A fresh global scope that shares `other`'s pool and tracker, so module
    /// environments and the root env retire scopes into one list per compile
    /// and report what functions depend on to one place.
    pub fn new_sharing_pool(other: &Self) -> Self {
        let mut scopes = Self::new();
        scopes.shared = Rc::clone(&other.shared);
        scopes
    }

    #[inline]
    pub fn tracker(&self) -> &Tracker {
        &self.shared.tracker
    }

    #[inline]
    pub fn shared(&self) -> &Rc<Shared> {
        &self.shared
    }

    /// Turn on declaration-span tracking (source maps only). Must be called
    /// before any spans are recorded; scopes entered afterwards stay in sync.
    pub fn enable_span_tracking(&mut self) {
        if self.variable_spans.is_none() {
            self.variable_spans = Some(Box::new(
                self.levels
                    .iter()
                    .map(|_| Rc::new(RefCell::new(FxHashMap::default())))
                    .collect(),
            ));
        }
    }

    /// A scope stack sharing every level of this one, for a closure that
    /// outlives the current scope: a declared callable, a content block or
    /// an imported stylesheet. Creates any missing mixin and function maps
    /// first, so that later declarations in these levels reach the closure.
    pub fn capture(&mut self) -> Self {
        if !self.levels.iter().all(Level::is_complete) {
            self.complete_levels();
        }
        self.new_closure()
    }

    #[cold]
    #[inline(never)]
    fn complete_levels(&mut self) {
        let mut pool = self.shared.pool.borrow_mut();
        for level in &mut self.levels {
            if level.mixins.is_none() {
                level.mixins = Some(pool.take_mixins());
            }
            if level.functions.is_none() {
                level.functions = Some(pool.take_functions());
            }
        }
    }

    /// A scope stack sharing every level of this one, all of which must be
    /// complete (see [`Level`]): use [`Self::capture`] unless this stack was
    /// itself captured, like the environment a callable runs in.
    pub fn new_closure(&self) -> Self {
        debug_assert!(
            self.levels.iter().all(Level::is_complete),
            "a level without its mixin or function map must not be shared"
        );

        let mut levels = self
            .shared
            .pool
            .borrow_mut()
            .level_vecs
            .pop()
            .unwrap_or_default();
        levels.extend(self.levels.iter().cloned());

        Self {
            levels,
            last_variable_index: self.last_variable_index.clone(),
            shared: Rc::clone(&self.shared),
            variable_spans: self
                .variable_spans
                .as_ref()
                .map(|spans| Box::new(spans.iter().map(Rc::clone).collect())),
        }
    }

    pub fn global_variables(&self) -> SharedMap<Value> {
        Rc::clone(&self.levels[0].variables)
    }

    pub fn global_functions(&self) -> SharedMap<SassFunction> {
        Rc::clone(
            self.levels[0]
                .functions
                .as_ref()
                .expect("the global level is complete"),
        )
    }

    pub fn global_mixins(&self) -> SharedMap<Mixin> {
        Rc::clone(
            self.levels[0]
                .mixins
                .as_ref()
                .expect("the global level is complete"),
        )
    }

    pub fn find_var(&mut self, name: Identifier) -> Option<usize> {
        match self.last_variable_index.get() {
            Some((prev_name, idx)) if prev_name == name => return Some(idx),
            _ => {}
        };

        for (idx, level) in self.levels.iter().enumerate().rev() {
            if level.variables.borrow().contains_key(&name) {
                self.last_variable_index.set(Some((name, idx)));
                return Some(idx);
            }
        }

        None
    }

    pub fn len(&self) -> usize {
        self.levels.len()
    }

    const MAX_POOL_SIZE: usize = 32;

    pub fn enter_new_scope(&mut self) {
        let variables = self.take_variable_map();
        self.push_scope(variables);
    }

    /// An empty variable map for a scope that is about to be entered with
    /// [`Self::enter_scope_with_variables`]. It comes from the pool when one
    /// is free, and is invisible to every lookup until it is entered.
    #[inline]
    pub fn take_variable_map(&self) -> SharedMap<Value> {
        self.shared
            .pool
            .borrow_mut()
            .variables
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())))
    }

    /// Return a map from [`Self::take_variable_map`] that was never entered
    /// (its scope was abandoned on an error before entry).
    pub fn give_back_variable_map(&self, map: SharedMap<Value>) {
        if Rc::strong_count(&map) == 1 {
            map.borrow_mut().clear();
            let mut pool = self.shared.pool.borrow_mut();
            if pool.variables.len() < Self::MAX_POOL_SIZE {
                pool.variables.push(map);
            }
        }
    }

    /// Like [`Self::enter_new_scope`], but the new scope's variables are
    /// `variables`, already populated (a callable's bound parameters).
    pub fn enter_scope_with_variables(&mut self, variables: SharedMap<Value>) {
        self.push_scope(variables);
        // The cached index may name an outer scope that a bound parameter
        // now shadows. (`enter_new_scope` can keep it: its scope starts empty.)
        self.last_variable_index.set(None);
    }

    /// Push a scope level whose variables are `variables`. Its mixin and
    /// function maps are created on first use.
    #[inline]
    fn push_scope(&mut self, variables: SharedMap<Value>) {
        self.levels.push(Level {
            variables,
            mixins: None,
            functions: None,
        });
        if let Some(spans) = &mut self.variable_spans {
            spans.push(Rc::new(RefCell::new(FxHashMap::default())));
        }
    }

    pub fn exit_scope(&mut self) {
        // A map a closure still shares is retired rather than released (see
        // `release_map`).
        if let Some(level) = self.levels.pop() {
            let Level {
                variables,
                mixins,
                functions,
            } = level;
            release_map(
                &self.shared.pool,
                variables,
                |pool| &mut pool.variables,
                |pool| &mut pool.retired_variables,
            );
            if let Some(mixins) = mixins {
                release_map(
                    &self.shared.pool,
                    mixins,
                    |pool| &mut pool.mixins,
                    |pool| &mut pool.retired_mixins,
                );
            }
            if let Some(functions) = functions {
                release_map(
                    &self.shared.pool,
                    functions,
                    |pool| &mut pool.functions,
                    |pool| &mut pool.retired_functions,
                );
            }
        }

        if let Some(spans) = &mut self.variable_spans {
            spans.pop();
        }

        self.last_variable_index.set(None);
    }

    /// Every level's variable map, outermost first.
    pub fn variable_maps(&self) -> impl Iterator<Item = &SharedMap<Value>> {
        self.levels.iter().map(|level| &level.variables)
    }

    /// The innermost level's variable map.
    pub fn innermost_variables(&self) -> &SharedMap<Value> {
        &self.levels.last().unwrap().variables
    }

    /// The innermost level's function map, if it has one.
    pub fn innermost_functions(&self) -> Option<&SharedMap<SassFunction>> {
        self.levels.last().unwrap().functions.as_ref()
    }

    /// The innermost level's mixin map, if it has one.
    pub fn innermost_mixins(&self) -> Option<&SharedMap<Mixin>> {
        self.levels.last().unwrap().mixins.as_ref()
    }

    /// Every function map in this stack, outermost first.
    pub fn function_maps(&self) -> impl DoubleEndedIterator<Item = &SharedMap<SassFunction>> {
        self.levels
            .iter()
            .filter_map(|level| level.functions.as_ref())
    }

    /// Every mixin map in this stack, outermost first.
    pub fn mixin_maps(&self) -> impl DoubleEndedIterator<Item = &SharedMap<Mixin>> {
        self.levels.iter().filter_map(|level| level.mixins.as_ref())
    }
}

/// The contents of scope maps taken out during `Visitor` teardown (#9).
///
/// A user-defined function or mixin captures its declaring environment
/// through `Environment::capture`, which shares the declaring scope's
/// maps — including the map the callable itself is stored in. That
/// map → callable → `Rc<Environment>` → map cycle never frees on its own, so
/// every `@function`/`@mixin` leaked its closure environment on every
/// compile. A variable holding a function value (`meta.get-function`) forms
/// the same cycle through the variable map.
///
/// Emptying each shared map once breaks those cycles. The contents are held
/// here and dropped only after the caller has released every `RefCell`
/// borrow, since dropping a callable can cascade into other environments.
#[derive(Default)]
pub(crate) struct DrainedScopes {
    seen: FxHashSet<*const ()>,
    variables: Vec<ScopeMap<Value>>,
    mixins: Vec<ScopeMap<Mixin>>,
    functions: Vec<ScopeMap<SassFunction>>,
}

impl DrainedScopes {
    pub fn drain(&mut self, scopes: &Scopes) {
        Self::take_all(&mut self.seen, scopes.variable_maps(), &mut self.variables);
        Self::take_all(&mut self.seen, scopes.mixin_maps(), &mut self.mixins);
        Self::take_all(&mut self.seen, scopes.function_maps(), &mut self.functions);
    }

    fn take_all<'a, V: 'a>(
        seen: &mut FxHashSet<*const ()>,
        maps: impl Iterator<Item = &'a SharedMap<V>>,
        out: &mut Vec<ScopeMap<V>>,
    ) {
        for map in maps {
            if seen.insert(Rc::as_ptr(map).cast()) {
                out.push(mem::take(&mut *map.borrow_mut()));
            }
        }
    }

    /// Empties every map `scopes`' pool retired on scope exit.
    pub fn drain_retired(&mut self, scopes: &Scopes) {
        let mut pool = scopes.shared.pool.borrow_mut();
        let variables = mem::take(&mut pool.retired_variables);
        let mixins = mem::take(&mut pool.retired_mixins);
        let functions = mem::take(&mut pool.retired_functions);
        // The emptied maps' contents drop later, with no pool borrow held.
        drop(pool);
        Self::take_all(&mut self.seen, variables.iter(), &mut self.variables);
        Self::take_all(&mut self.seen, mixins.iter(), &mut self.mixins);
        Self::take_all(&mut self.seen, functions.iter(), &mut self.functions);
    }
}

impl Drop for Scopes {
    fn drop(&mut self) {
        // Clear content before borrowing the pool: cascading Environment drops can re-enter this pool.
        self.levels.clear();

        let mut pool = self.shared.pool.borrow_mut();
        if pool.level_vecs.len() < Self::MAX_POOL_SIZE {
            pool.level_vecs.push(mem::take(&mut self.levels));
        }
    }
}

/// Variables
impl Scopes {
    pub fn insert_var(&mut self, idx: usize, name: Identifier, v: Value) -> Option<Value> {
        if idx == 0 {
            self.tracker().wrote(name);
        }
        self.levels[idx].variables.borrow_mut().insert(name, v)
    }

    /// Always insert this variable into the innermost scope
    ///
    /// Used, for example, for variables from `@each` and `@for`
    pub fn insert_var_last(&mut self, name: Identifier, v: Value) -> Option<Value> {
        let last_idx = self.len() - 1;
        debug_assert_ne!(last_idx, 0, "assign globals through `insert_var`");
        self.last_variable_index.set(Some((name, last_idx)));
        self.levels[last_idx].variables.borrow_mut().insert(name, v)
    }

    /// Reports that a variable was read from scope `idx`, unless it is local
    /// to the running callable.
    #[inline]
    fn note_read(&self, name: Identifier, idx: usize) {
        if idx == 0 {
            self.tracker().read(name);
        }
    }

    /// The value of the innermost variable named `name`, or `None` if no
    /// scope declares it. Callers fall back to global modules before
    /// reporting an undefined variable, so a miss builds no error here.
    pub fn get_var(&mut self, name: Identifier) -> Option<Value> {
        match self.last_variable_index.get() {
            Some((prev_name, idx)) if prev_name == name => {
                self.note_read(name, idx);
                return Some(self.levels[idx].variables.borrow()[&name].clone());
            }
            _ => {}
        };

        for (idx, level) in self.levels.iter().enumerate().rev() {
            match level.variables.borrow().get(&name) {
                Some(var) => {
                    self.last_variable_index.set(Some((name, idx)));
                    self.note_read(name, idx);
                    return Some(var.clone());
                }
                None => continue,
            }
        }

        None
    }

    /// Borrows the innermost variable named `name`, resolving it exactly as
    /// [`Self::get_var`] does but without cloning the value.
    ///
    /// The guard holds a shared `RefCell` borrow of the variable's scope, so
    /// it must be dropped before anything can assign a variable.
    pub fn var_ref(&self, name: Identifier) -> Option<std::cell::Ref<'_, Value>> {
        if let Some((prev_name, idx)) = self.last_variable_index.get() {
            if prev_name == name {
                self.note_read(name, idx);
                return Some(std::cell::Ref::map(
                    self.levels[idx].variables.borrow(),
                    |scope| &scope[&name],
                ));
            }
        }

        for (idx, level) in self.levels.iter().enumerate().rev() {
            if let Ok(var) =
                std::cell::Ref::filter_map(level.variables.borrow(), |scope| scope.get(&name))
            {
                self.last_variable_index.set(Some((name, idx)));
                self.note_read(name, idx);
                return Some(var);
            }
        }

        None
    }

    /// Record the declaration-value span for a variable inserted at scope
    /// `idx`. No-op unless span tracking is enabled (source maps on).
    pub fn insert_var_span(&mut self, idx: usize, name: Identifier, span: Span) {
        if let Some(spans) = &self.variable_spans {
            spans[idx].borrow_mut().insert(name, span);
        }
    }

    /// Record the declaration-value span for a variable inserted via
    /// [`Self::insert_var_last`]. No-op unless span tracking is enabled.
    pub fn insert_var_last_span(&mut self, name: Identifier, span: Span) {
        if let Some(spans) = &self.variable_spans {
            spans.last().unwrap().borrow_mut().insert(name, span);
        }
    }

    /// Look up the recorded declaration-value span for `name`, resolving in
    /// the same scope where a `get_var` for `name` would resolve.
    ///
    /// The outer `Option` is whether the variable exists in these scopes at
    /// all (so callers can fall through to global modules exactly when
    /// `get_var` would); the inner one is whether a span was recorded for it
    /// (e.g. `Value::Null` pre-declarations never record one).
    pub fn get_var_span_entry(&self, name: Identifier) -> Option<Option<Span>> {
        let spans = self.variable_spans.as_ref()?;
        for (idx, level) in self.levels.iter().enumerate().rev() {
            if level.variables.borrow().contains_key(&name) {
                return Some(spans[idx].borrow().get(&name).copied());
            }
        }

        None
    }

    pub fn var_exists(&self, name: Identifier) -> bool {
        self.levels
            .iter()
            .any(|level| level.variables.borrow().contains_key(&name))
    }

    pub fn global_var_exists(&self, name: Identifier) -> bool {
        self.levels[0].variables.borrow().contains_key(&name)
    }
}

/// Mixins
impl Scopes {
    pub fn insert_mixin(&mut self, name: Identifier, mixin: Mixin) {
        let pool = &self.shared.pool;
        let level = self.levels.last_mut().unwrap();
        // Safe to create here: an incomplete level is never shared (see `Level`).
        let map = level
            .mixins
            .get_or_insert_with(|| pool.borrow_mut().take_mixins());
        map.borrow_mut().insert(name, mixin);
    }

    pub fn get_mixin(&self, name: Spanned<Identifier>) -> SassResult<Mixin> {
        for map in self.mixin_maps().rev() {
            if let Some(mixin) = map.borrow().get(&name.node) {
                return Ok(mixin.clone());
            }
        }

        Err(("Undefined mixin.", name.span).into())
    }

    pub fn mixin_exists(&self, name: Identifier) -> bool {
        self.mixin_maps()
            .any(|map| map.borrow().contains_key(&name))
    }
}

/// Functions
impl Scopes {
    pub fn insert_fn(&mut self, func: SassFunction) {
        let pool = &self.shared.pool;
        let level = self.levels.last_mut().unwrap();
        // Safe to create here: an incomplete level is never shared (see `Level`).
        let map = level
            .functions
            .get_or_insert_with(|| pool.borrow_mut().take_functions());
        map.borrow_mut().insert(func.name(), func);
    }

    pub fn get_fn(&self, name: Identifier) -> Option<SassFunction> {
        for map in self.function_maps().rev() {
            if let Some(func) = map.borrow().get(&name) {
                return Some(func.clone());
            }
        }

        None
    }

    pub fn fn_exists(&self, name: Identifier) -> bool {
        if self
            .function_maps()
            .any(|map| map.borrow().contains_key(&name))
        {
            return true;
        }

        name.with_str(|s| GLOBAL_FUNCTIONS.contains_key(s))
    }
}
