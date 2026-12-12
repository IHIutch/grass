use std::rc::Rc;
use std::{cell::RefCell, mem};

use rustc_hash::{FxHashMap, FxHashSet};

fn new_scope_map<V>() -> ScopeMap<V> {
    ScopeMap::default()
}

use codemap::{Span, Spanned};

use crate::{
    ast::Mixin,
    builtin::GLOBAL_FUNCTIONS,
    common::{Identifier, ScopeMap},
    error::SassResult,
    value::{SassFunction, Value},
};

/// Scope stack for variable, mixin, and function lookups.
///
/// The outer Vec is owned directly (no Rc<RefCell<>>), eliminating 2 layers of
/// indirection per variable lookup compared to the previous design. The inner
/// `Rc<RefCell<FxHashMap>>` is retained because `new_closure()` must share map
/// instances with closures so mutations in enclosing scopes are visible.
#[allow(clippy::type_complexity)]
#[derive(Debug, Default, Clone)]
pub(crate) struct Scopes {
    variables: Vec<Rc<RefCell<ScopeMap<Value>>>>,
    mixins: Vec<Rc<RefCell<ScopeMap<Mixin>>>>,
    functions: Vec<Rc<RefCell<ScopeMap<SassFunction>>>>,
    /// Where the most recently read or written variable lives. A `Cell` so
    /// that borrowed reads ([`Self::var_ref`]) can update it through `&self`.
    pub last_variable_index: std::cell::Cell<Option<(Identifier, usize)>>,
    /// Shared by every scope stack of one compilation (closures and module
    /// environments alike). Its recycled maps are empty; its `retired` maps
    /// do hold callables and so form cycles, which `Visitor` teardown breaks
    /// through [`DrainedScopes::drain_retired`].
    pool: Rc<RefCell<ScopePool>>,
    /// Per-scope spans of each variable's declaration-value expression —
    /// grass's equivalent of dart-sass's `Environment.variableNodes`, used
    /// for the source-map second segment on `b: $var` declarations.
    ///
    /// `None` unless source maps are enabled (`enable_span_tracking`), so the
    /// maps-off cost is a single never-taken branch at the few maintenance
    /// sites; `get_var` and `insert_var` themselves are untouched. When
    /// `Some`, the outer Vec stays in lockstep with `variables` (same length,
    /// same sharing via `new_closure`). These maps never enter the
    /// `ScopePool`; they hold only `Copy` spans, so dropping them cannot
    /// re-enter the pool.
    variable_spans: Option<Box<Vec<Rc<RefCell<FxHashMap<Identifier, Span>>>>>>,
}

#[allow(clippy::type_complexity)]
#[derive(Debug, Default)]
struct ScopePool {
    variables: Vec<Rc<RefCell<ScopeMap<Value>>>>,
    mixins: Vec<Rc<RefCell<ScopeMap<Mixin>>>>,
    functions: Vec<Rc<RefCell<ScopeMap<SassFunction>>>>,
    variable_vecs: Vec<Vec<Rc<RefCell<ScopeMap<Value>>>>>,
    mixin_vecs: Vec<Vec<Rc<RefCell<ScopeMap<Mixin>>>>>,
    function_vecs: Vec<Vec<Rc<RefCell<ScopeMap<SassFunction>>>>>,
    /// Exited scope maps that a closure still shares, such as the scope of a
    /// style rule that declared a mixin. They stay in use for as long as the
    /// closure does, so they are kept here until teardown empties them (#9).
    retired_variables: Vec<Rc<RefCell<ScopeMap<Value>>>>,
    retired_mixins: Vec<Rc<RefCell<ScopeMap<Mixin>>>>,
    retired_functions: Vec<Rc<RefCell<ScopeMap<SassFunction>>>>,
}

impl Scopes {
    pub fn new() -> Self {
        Self {
            // Globals stay lazy too; their three allocations are negligible, and this keeps one map-construction policy.
            variables: vec![Rc::new(RefCell::new(new_scope_map()))],
            mixins: vec![Rc::new(RefCell::new(new_scope_map()))],
            functions: vec![Rc::new(RefCell::new(new_scope_map()))],
            last_variable_index: std::cell::Cell::new(None),
            pool: Rc::new(RefCell::new(ScopePool::default())),
            variable_spans: None,
        }
    }

    /// A fresh global scope that shares `other`'s pool, so module
    /// environments and the root env retire scopes into one list per compile.
    pub fn new_sharing_pool(other: &Self) -> Self {
        let mut scopes = Self::new();
        scopes.pool = Rc::clone(&other.pool);
        scopes
    }

    /// Turn on declaration-span tracking (source maps only). Must be called
    /// before any spans are recorded; scopes entered afterwards stay in sync.
    pub fn enable_span_tracking(&mut self) {
        if self.variable_spans.is_none() {
            self.variable_spans = Some(Box::new(
                self.variables
                    .iter()
                    .map(|_| Rc::new(RefCell::new(FxHashMap::default())))
                    .collect(),
            ));
        }
    }

    pub fn new_closure(&self) -> Self {
        debug_assert_eq!(self.len(), self.variables.len());

        let mut pool = self.pool.borrow_mut();
        let mut variables = pool.variable_vecs.pop().unwrap_or_default();
        let mut mixins = pool.mixin_vecs.pop().unwrap_or_default();
        let mut functions = pool.function_vecs.pop().unwrap_or_default();
        variables.extend(self.variables.iter().map(Rc::clone));
        mixins.extend(self.mixins.iter().map(Rc::clone));
        functions.extend(self.functions.iter().map(Rc::clone));
        drop(pool);

        Self {
            variables,
            mixins,
            functions,
            last_variable_index: self.last_variable_index.clone(),
            pool: Rc::clone(&self.pool),
            variable_spans: self
                .variable_spans
                .as_ref()
                .map(|spans| Box::new(spans.iter().map(Rc::clone).collect())),
        }
    }

    pub fn global_variables(&self) -> Rc<RefCell<ScopeMap<Value>>> {
        debug_assert_eq!(self.len(), self.variables.len());
        Rc::clone(&self.variables[0])
    }

    pub fn global_functions(&self) -> Rc<RefCell<ScopeMap<SassFunction>>> {
        Rc::clone(&self.functions[0])
    }

    pub fn global_mixins(&self) -> Rc<RefCell<ScopeMap<Mixin>>> {
        Rc::clone(&self.mixins[0])
    }

    pub fn find_var(&mut self, name: Identifier) -> Option<usize> {
        debug_assert_eq!(self.len(), self.variables.len());

        match self.last_variable_index.get() {
            Some((prev_name, idx)) if prev_name == name => return Some(idx),
            _ => {}
        };

        for (idx, scope) in self.variables.iter().enumerate().rev() {
            if scope.borrow().contains_key(&name) {
                self.last_variable_index.set(Some((name, idx)));
                return Some(idx);
            }
        }

        None
    }

    pub fn len(&self) -> usize {
        self.variables.len()
    }

    const MAX_POOL_SIZE: usize = 32;

    pub fn enter_new_scope(&mut self) {
        debug_assert_eq!(self.len(), self.variables.len());
        let mut pool = self.pool.borrow_mut();
        let var = pool
            .variables
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())));
        let mixin = pool
            .mixins
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())));
        let func = pool
            .functions
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())));
        drop(pool);
        self.variables.push(var);
        self.mixins.push(mixin);
        self.functions.push(func);
        if let Some(spans) = &mut self.variable_spans {
            spans.push(Rc::new(RefCell::new(FxHashMap::default())));
        }
    }

    /// An empty variable map for a scope that is about to be entered with
    /// [`Self::enter_scope_with_variables`]. It comes from the pool when one
    /// is free, and is invisible to every lookup until it is entered.
    pub fn take_variable_map(&self) -> Rc<RefCell<ScopeMap<Value>>> {
        self.pool
            .borrow_mut()
            .variables
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())))
    }

    /// Return a map from [`Self::take_variable_map`] that was never entered
    /// (its scope was abandoned on an error before entry).
    pub fn give_back_variable_map(&self, map: Rc<RefCell<ScopeMap<Value>>>) {
        if Rc::strong_count(&map) == 1 {
            map.borrow_mut().clear();
            let mut pool = self.pool.borrow_mut();
            if pool.variables.len() < Self::MAX_POOL_SIZE {
                pool.variables.push(map);
            }
        }
    }

    /// Like [`Self::enter_new_scope`], but the new scope's variables are
    /// `variables`, already populated (a callable's bound parameters).
    pub fn enter_scope_with_variables(&mut self, variables: Rc<RefCell<ScopeMap<Value>>>) {
        debug_assert_eq!(self.len(), self.variables.len());
        let mut pool = self.pool.borrow_mut();
        let mixin = pool
            .mixins
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())));
        let func = pool
            .functions
            .pop()
            .unwrap_or_else(|| Rc::new(RefCell::new(new_scope_map())));
        drop(pool);
        self.variables.push(variables);
        self.mixins.push(mixin);
        self.functions.push(func);
        if let Some(spans) = &mut self.variable_spans {
            spans.push(Rc::new(RefCell::new(FxHashMap::default())));
        }
        // The cached index may name an outer scope that a bound parameter
        // now shadows.
        self.last_variable_index.set(None);
    }

    pub fn exit_scope(&mut self) {
        debug_assert_eq!(self.len(), self.variables.len());

        // The pool borrow must never span content drops: cascading Environment drops can re-enter this pool.
        // A map a closure still shares is retired rather than released: if it
        // holds that closure's own callable, the two form a cycle (#9).
        if let Some(scope) = self.variables.pop() {
            if Rc::strong_count(&scope) == 1 {
                scope.borrow_mut().clear();
                let mut pool = self.pool.borrow_mut();
                if pool.variables.len() < Self::MAX_POOL_SIZE {
                    pool.variables.push(scope);
                }
            } else {
                self.pool.borrow_mut().retired_variables.push(scope);
            }
        }
        if let Some(scope) = self.mixins.pop() {
            if Rc::strong_count(&scope) == 1 {
                scope.borrow_mut().clear();
                let mut pool = self.pool.borrow_mut();
                if pool.mixins.len() < Self::MAX_POOL_SIZE {
                    pool.mixins.push(scope);
                }
            } else {
                self.pool.borrow_mut().retired_mixins.push(scope);
            }
        }
        if let Some(scope) = self.functions.pop() {
            if Rc::strong_count(&scope) == 1 {
                scope.borrow_mut().clear();
                let mut pool = self.pool.borrow_mut();
                if pool.functions.len() < Self::MAX_POOL_SIZE {
                    pool.functions.push(scope);
                }
            } else {
                self.pool.borrow_mut().retired_functions.push(scope);
            }
        }

        if let Some(spans) = &mut self.variable_spans {
            spans.pop();
        }

        self.last_variable_index.set(None);
    }

    /// Direct access to variable Vec for env.rs forward/import operations
    pub fn variables(&self) -> &Vec<Rc<RefCell<ScopeMap<Value>>>> {
        &self.variables
    }

    /// Mutable access to variable Vec for env.rs forward/import operations
    pub fn variables_mut(&mut self) -> &mut Vec<Rc<RefCell<ScopeMap<Value>>>> {
        &mut self.variables
    }

    /// Direct access to function Vec for env.rs forward/import operations
    pub fn functions_mut(&mut self) -> &mut Vec<Rc<RefCell<ScopeMap<SassFunction>>>> {
        &mut self.functions
    }

    /// Direct access to mixin Vec for env.rs forward/import operations
    pub fn mixins_mut(&mut self) -> &mut Vec<Rc<RefCell<ScopeMap<Mixin>>>> {
        &mut self.mixins
    }
}

/// The contents of scope maps taken out during `Visitor` teardown (#9).
///
/// A user-defined function or mixin captures its declaring environment
/// through `Environment::new_closure`, which shares the declaring scope's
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
        self.drain_maps(&scopes.variables, &scopes.mixins, &scopes.functions);
    }

    fn drain_maps(
        &mut self,
        variables: &[Rc<RefCell<ScopeMap<Value>>>],
        mixins: &[Rc<RefCell<ScopeMap<Mixin>>>],
        functions: &[Rc<RefCell<ScopeMap<SassFunction>>>],
    ) {
        fn take_all<V>(
            seen: &mut FxHashSet<*const ()>,
            maps: &[Rc<RefCell<ScopeMap<V>>>],
            out: &mut Vec<ScopeMap<V>>,
        ) {
            for map in maps {
                if seen.insert(Rc::as_ptr(map).cast()) {
                    out.push(mem::take(&mut *map.borrow_mut()));
                }
            }
        }
        take_all(&mut self.seen, variables, &mut self.variables);
        take_all(&mut self.seen, mixins, &mut self.mixins);
        take_all(&mut self.seen, functions, &mut self.functions);
    }

    /// Empties every map `scopes`' pool retired on scope exit.
    pub fn drain_retired(&mut self, scopes: &Scopes) {
        let mut pool = scopes.pool.borrow_mut();
        let variables = mem::take(&mut pool.retired_variables);
        let mixins = mem::take(&mut pool.retired_mixins);
        let functions = mem::take(&mut pool.retired_functions);
        // The emptied maps' contents drop later, with no pool borrow held.
        drop(pool);
        self.drain_maps(&variables, &mixins, &functions);
    }
}

impl Drop for Scopes {
    fn drop(&mut self) {
        // Clear content before borrowing the pool: cascading Environment drops can re-enter this pool.
        self.variables.clear();
        self.mixins.clear();
        self.functions.clear();

        let mut pool = self.pool.borrow_mut();
        if pool.variable_vecs.len() < Self::MAX_POOL_SIZE {
            pool.variable_vecs.push(mem::take(&mut self.variables));
        }

        if pool.mixin_vecs.len() < Self::MAX_POOL_SIZE {
            pool.mixin_vecs.push(mem::take(&mut self.mixins));
        }

        if pool.function_vecs.len() < Self::MAX_POOL_SIZE {
            pool.function_vecs.push(mem::take(&mut self.functions));
        }
    }
}

/// Variables
impl Scopes {
    pub fn insert_var(&mut self, idx: usize, name: Identifier, v: Value) -> Option<Value> {
        debug_assert_eq!(self.len(), self.variables.len());
        self.variables[idx].borrow_mut().insert(name, v)
    }

    /// Always insert this variable into the innermost scope
    ///
    /// Used, for example, for variables from `@each` and `@for`
    pub fn insert_var_last(&mut self, name: Identifier, v: Value) -> Option<Value> {
        debug_assert_eq!(self.len(), self.variables.len());
        let last_idx = self.len() - 1;
        self.last_variable_index.set(Some((name, last_idx)));
        self.variables[last_idx].borrow_mut().insert(name, v)
    }

    /// The value of the innermost variable named `name`, or `None` if no
    /// scope declares it. Callers fall back to global modules before
    /// reporting an undefined variable, so a miss builds no error here.
    pub fn get_var(&mut self, name: Identifier) -> Option<Value> {
        debug_assert_eq!(self.len(), self.variables.len());

        match self.last_variable_index.get() {
            Some((prev_name, idx)) if prev_name == name => {
                return Some(self.variables[idx].borrow()[&name].clone());
            }
            _ => {}
        };

        for (idx, scope) in self.variables.iter().enumerate().rev() {
            match scope.borrow().get(&name) {
                Some(var) => {
                    self.last_variable_index.set(Some((name, idx)));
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
        debug_assert_eq!(self.len(), self.variables.len());

        if let Some((prev_name, idx)) = self.last_variable_index.get() {
            if prev_name == name {
                return Some(std::cell::Ref::map(self.variables[idx].borrow(), |scope| {
                    &scope[&name]
                }));
            }
        }

        for (idx, scope) in self.variables.iter().enumerate().rev() {
            if let Ok(var) = std::cell::Ref::filter_map(scope.borrow(), |scope| scope.get(&name)) {
                self.last_variable_index.set(Some((name, idx)));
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
        for (idx, scope) in self.variables.iter().enumerate().rev() {
            if scope.borrow().contains_key(&name) {
                return Some(spans[idx].borrow().get(&name).copied());
            }
        }

        None
    }

    pub fn var_exists(&self, name: Identifier) -> bool {
        debug_assert_eq!(self.len(), self.variables.len());
        for scope in self.variables.iter() {
            if scope.borrow().contains_key(&name) {
                return true;
            }
        }

        false
    }

    pub fn global_var_exists(&self, name: Identifier) -> bool {
        self.global_variables().borrow().contains_key(&name)
    }
}

/// Mixins
impl Scopes {
    pub fn insert_mixin(&mut self, name: Identifier, mixin: Mixin) {
        debug_assert_eq!(self.len(), self.variables.len());
        self.mixins
            .last_mut()
            .unwrap()
            .borrow_mut()
            .insert(name, mixin);
    }

    pub fn get_mixin(&self, name: Spanned<Identifier>) -> SassResult<Mixin> {
        debug_assert_eq!(self.len(), self.variables.len());
        for scope in self.mixins.iter().rev() {
            match scope.borrow().get(&name.node) {
                Some(mixin) => return Ok(mixin.clone()),
                None => continue,
            }
        }

        Err(("Undefined mixin.", name.span).into())
    }

    pub fn mixin_exists(&self, name: Identifier) -> bool {
        debug_assert_eq!(self.len(), self.variables.len());
        for scope in self.mixins.iter() {
            if scope.borrow().contains_key(&name) {
                return true;
            }
        }

        false
    }
}

/// Functions
impl Scopes {
    pub fn insert_fn(&mut self, func: SassFunction) {
        debug_assert_eq!(self.len(), self.variables.len());
        self.functions
            .last_mut()
            .unwrap()
            .borrow_mut()
            .insert(func.name(), func);
    }

    pub fn get_fn(&self, name: Identifier) -> Option<SassFunction> {
        debug_assert_eq!(self.len(), self.variables.len());
        for scope in self.functions.iter().rev() {
            let func = scope.borrow().get(&name).cloned();

            if func.is_some() {
                return func;
            }
        }

        None
    }

    pub fn fn_exists(&self, name: Identifier) -> bool {
        debug_assert_eq!(self.len(), self.variables.len());
        for scope in self.functions.iter() {
            if scope.borrow().contains_key(&name) {
                return true;
            }
        }

        GLOBAL_FUNCTIONS.contains_key(name.as_str())
    }
}
