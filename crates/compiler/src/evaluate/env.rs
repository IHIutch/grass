use codemap::{Span, Spanned};

use crate::{
    ast::{AstForwardRule, Configuration, ConfiguredValue, Mixin},
    builtin::modules::{
        member_epoch, note_late_member_declared, ForwardedModule, MemberSources, MemberSourcesMemo,
        Module, ModuleScope, Modules, ShadowedModule,
    },
    common::Identifier,
    error::SassResult,
    selector::ExtensionStore,
    value::{SassFunction, Value},
};
use std::{cell::RefCell, rc::Rc};

use rustc_hash::{FxHashMap, FxHashSet};

type Mutable<T> = Rc<RefCell<T>>;

/// A variable's value from [`Environment::var_ref`]. A local value is
/// borrowed in place, holding its scope's `RefCell` borrow until the guard
/// drops; a module member is a copy.
pub(crate) enum VarRef<'a> {
    Local(std::cell::Ref<'a, Value>),
    Owned(Value),
}

impl VarRef<'_> {
    pub fn into_owned(self) -> Value {
        match self {
            VarRef::Local(value) => value.clone(),
            VarRef::Owned(value) => value,
        }
    }
}

impl std::ops::Deref for VarRef<'_> {
    type Target = Value;

    fn deref(&self) -> &Value {
        match self {
            VarRef::Local(value) => value,
            VarRef::Owned(value) => value,
        }
    }
}

use super::{
    function_cache::{CacheSlot, Tracker},
    scope::Scopes,
    visitor::CallableContentBlock,
};

/// The modules an environment's `@use ... as *` rules made global, with
/// unnamespaced lookups through them memoized.
///
/// A list shared with a closure never changes: [`Environment::add_module`]
/// extends a list in place only while its environment is the sole owner
/// (clearing the memos), and otherwise replaces it. A closure captured
/// earlier therefore keeps the list it saw (as it kept a copy before), and
/// each memo answers for exactly one list. Every module in a
/// list has finished loading, so its functions and mixins are fixed. A
/// variable can still appear in one later (see [`note_late_member_declared`]),
/// so the variable memo records which module has each name, not its value,
/// and only for the member epoch it was filled in.
///
/// Lookups that find a name in more than one module are errors and are never
/// memoized, so they fail the same way every time.
#[derive(Default)]
pub(crate) struct GlobalModules {
    modules: Vec<Mutable<Module>>,
    functions: RefCell<FxHashMap<Identifier, Option<SassFunction>>>,
    mixins: RefCell<FxHashMap<Identifier, Option<Mixin>>>,
    variables: RefCell<VariableOwners>,
}

/// For each variable name, the index of the global module that has it.
#[derive(Default)]
struct VariableOwners {
    epoch: u64,
    owners: FxHashMap<Identifier, Option<usize>>,
}

impl std::fmt::Debug for GlobalModules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(&self.modules).finish()
    }
}

impl GlobalModules {
    pub fn modules(&self) -> &[Mutable<Module>] {
        &self.modules
    }

    /// Empties the memos. Memoized callables hold their closures, so
    /// teardown clears them along with the module lists (#9).
    fn clear_memos(&self) {
        self.functions.borrow_mut().clear();
        self.mixins.borrow_mut().clear();
        self.variables.borrow_mut().owners.clear();
    }

    /// The member `get` finds in exactly one module, or `None` if no module
    /// has it. Memoized in `memo`; see [`GlobalModules`].
    fn find_memoized<T: Clone>(
        &self,
        memo: &RefCell<FxHashMap<Identifier, Option<T>>>,
        name: Identifier,
        ty: &str,
        span: Span,
        get: impl Fn(&Mutable<Module>) -> Option<T>,
    ) -> SassResult<Option<T>> {
        if self.modules.is_empty() {
            return Ok(None);
        }
        if let Some(found) = memo.borrow().get(&name) {
            return Ok(found.clone());
        }
        let found = self.find(ty, span, |_, module| get(module))?;
        memo.borrow_mut().insert(name, found.clone());
        Ok(found)
    }

    fn function(&self, name: Identifier, span: Span) -> SassResult<Option<SassFunction>> {
        self.find_memoized(&self.functions, name, "function", span, |module| {
            (**module).borrow().get_fn(name)
        })
    }

    fn mixin(&self, name: Identifier, span: Span) -> SassResult<Option<Mixin>> {
        self.find_memoized(&self.mixins, name, "mixin", span, |module| {
            (**module).borrow().get_mixin_no_err(name)
        })
    }

    fn variable(&self, name: Identifier, span: Span) -> SassResult<Option<Value>> {
        Ok(self
            .variable_owner(name, span)?
            .and_then(|module| (**module).borrow().get_var_no_err(name)))
    }

    /// The module that has variable `name`, like [`Self::find_memoized`].
    /// A variable's value can change, so the memo keeps which module has it
    /// rather than the value.
    fn variable_owner(&self, name: Identifier, span: Span) -> SassResult<Option<&Mutable<Module>>> {
        if self.modules.is_empty() {
            return Ok(None);
        }
        let epoch = member_epoch();
        {
            let memo = self.variables.borrow();
            if memo.epoch == epoch {
                if let Some(&owner) = memo.owners.get(&name) {
                    return Ok(owner.map(|index| &self.modules[index]));
                }
            }
        }
        let owner = self.find("variable", span, |index, module| {
            (**module).borrow().var_exists(name).then_some(index)
        })?;
        let mut memo = self.variables.borrow_mut();
        if memo.epoch != epoch {
            memo.owners.clear();
            memo.epoch = epoch;
        }
        memo.owners.insert(name, owner);
        Ok(owner.map(|index| &self.modules[index]))
    }

    /// Probes every module, failing if more than one has the member.
    fn find<T>(
        &self,
        ty: &str,
        span: Span,
        get: impl Fn(usize, &Mutable<Module>) -> Option<T>,
    ) -> SassResult<Option<T>> {
        let mut value: Option<T> = None;

        for (index, module) in self.modules.iter().enumerate() {
            let value_in_module = match get(index, module) {
                Some(v) => v,
                None => continue,
            };

            if value.is_some() {
                return Err((
                    format!("This {ty} is available from multiple global modules."),
                    span,
                )
                    .into());
            }

            value = Some(value_in_module);
        }

        Ok(value)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Environment {
    pub scopes: Scopes,
    pub modules: Mutable<Modules>,
    pub global_modules: Rc<GlobalModules>,
    pub content: Option<Rc<CallableContentBlock>>,
    pub forwarded_modules: Mutable<Vec<Mutable<Module>>>,
    pub imported_modules: Mutable<Vec<Mutable<Module>>>,
    #[allow(clippy::type_complexity)]
    pub nested_forwarded_modules: Option<Mutable<Vec<Mutable<Vec<Mutable<Module>>>>>>,
    /// Cached source identity maps for conflict detection in @forward.
    /// Maps member name → source module pointer for all previously forwarded members.
    forwarded_member_sources: Rc<MemberSources>,
    forwarded_member_epoch: u64,
    /// Where the results of the function this is the closure of are kept.
    pub cache_slot: CacheSlot,
}

impl Environment {
    pub fn new() -> Self {
        Self::with_scopes(Scopes::new())
    }

    /// Where reads, writes and effects that a function's result may depend on
    /// are reported (see [`super::function_cache`]).
    #[inline]
    pub fn tracker(&self) -> &Tracker {
        self.scopes.tracker()
    }

    /// A fresh environment whose scopes share `other`'s scope pool, so one
    /// compile retires all its closure-held scopes into a single list (#9).
    pub fn new_sharing_pool(other: &Self) -> Self {
        Self::with_scopes(Scopes::new_sharing_pool(&other.scopes))
    }

    fn with_scopes(scopes: Scopes) -> Self {
        Self {
            scopes,
            modules: Rc::new(RefCell::new(Modules::new())),
            global_modules: Rc::default(),
            content: None,
            forwarded_modules: Rc::new(RefCell::new(Vec::new())),
            imported_modules: Rc::new(RefCell::new(Vec::new())),
            nested_forwarded_modules: None,
            forwarded_member_sources: Rc::new(MemberSources::default()),
            forwarded_member_epoch: member_epoch(),
            cache_slot: CacheSlot::default(),
        }
    }

    /// An environment sharing this one's scopes, for running a callable whose
    /// environment this is: this environment must itself be a closure (or a
    /// fresh module environment), as [`Scopes::new_closure`] requires.
    pub fn new_closure(&self) -> Self {
        self.with_closure_scopes(self.scopes.new_closure())
    }

    /// An environment sharing this one's scopes, for a closure that outlives
    /// the current scope: a declared callable or a content block.
    pub fn capture(&mut self) -> Self {
        let scopes = self.scopes.capture();
        self.with_closure_scopes(scopes)
    }

    fn with_closure_scopes(&self, scopes: Scopes) -> Self {
        Self {
            scopes,
            modules: Rc::clone(&self.modules),
            global_modules: Rc::clone(&self.global_modules),
            content: self.content.as_ref().map(Rc::clone),
            forwarded_modules: Rc::clone(&self.forwarded_modules),
            imported_modules: Rc::clone(&self.imported_modules),
            nested_forwarded_modules: self.nested_forwarded_modules.as_ref().map(Rc::clone),
            forwarded_member_sources: Rc::clone(&self.forwarded_member_sources),
            forwarded_member_epoch: self.forwarded_member_epoch,
            cache_slot: CacheSlot::default(),
        }
    }

    pub fn for_import(&mut self) -> Self {
        Self {
            scopes: self.scopes.capture(),
            modules: Rc::new(RefCell::new(Modules::new())),
            global_modules: Rc::default(),
            content: self.content.as_ref().map(Rc::clone),
            // Create a new forwarded_modules list for the import context.
            // The imported file's @forward rules will push to this new list,
            // and import_forwards() will process them back into the parent env.
            // Sharing the parent's list would cause @forward to leak directly
            // into the parent, bypassing import_forwards' scoping and shadowing.
            forwarded_modules: Rc::new(RefCell::new(Vec::new())),
            imported_modules: Rc::clone(&self.imported_modules),
            nested_forwarded_modules: self.nested_forwarded_modules.as_ref().map(Rc::clone),
            forwarded_member_sources: Rc::clone(&self.forwarded_member_sources),
            forwarded_member_epoch: self.forwarded_member_epoch,
            cache_slot: CacheSlot::default(),
        }
    }

    pub fn to_dummy_module(&self, span: Span) -> Module {
        Module::Environment {
            scope: ModuleScope::new(),
            upstream: Vec::new(),
            extension_store: ExtensionStore::new(span),
            env: self.clone(),
            member_sources: MemberSourcesMemo::default(),
        }
    }

    /// Makes the members forwarded by [module] available in the current
    /// environment.
    ///
    /// This is called when [module] is `@import`ed.
    pub fn import_forwards(&mut self, _env: Module) {
        if let Module::Environment { env, .. } = _env {
            let mut forwarded = env.forwarded_modules;

            if (*forwarded).borrow().is_empty() {
                return;
            }
            // Adds modules, and removes declarations they shadow.
            self.tracker().modules_changed();

            // Omit modules from [forwarded] that are already globally available and
            // forwarded in this module.
            let forwarded_modules = Rc::clone(&self.forwarded_modules);
            if !(*forwarded_modules).borrow().is_empty() {
                let fwd_ptrs: FxHashSet<*const RefCell<Module>> =
                    forwarded_modules.borrow().iter().map(Rc::as_ptr).collect();
                let global_ptrs: FxHashSet<*const RefCell<Module>> = self
                    .global_modules
                    .modules()
                    .iter()
                    .map(Rc::as_ptr)
                    .collect();
                let mut x = Vec::new();
                for entry in (*forwarded).borrow().iter() {
                    let ptr = Rc::as_ptr(entry);
                    if !fwd_ptrs.contains(&ptr) || !global_ptrs.contains(&ptr) {
                        x.push(Rc::clone(entry));
                    }
                }

                forwarded = Rc::new(RefCell::new(x));
            }

            let mut forwarded_var_names = FxHashSet::<Identifier>::default();
            let mut forwarded_fn_names = FxHashSet::<Identifier>::default();
            let mut forwarded_mixin_names = FxHashSet::<Identifier>::default();
            for module in forwarded.borrow().iter() {
                let m = (*module).borrow();
                let scope = m.scope();
                forwarded_var_names.extend(scope.variables.keys());
                forwarded_fn_names.extend(scope.functions.keys());
                forwarded_mixin_names.extend(scope.mixins.keys());
            }

            if self.at_root() {
                // Hide members from modules that have already been imported or
                // forwarded that would otherwise conflict with the @imported members.
                (*self.imported_modules).borrow_mut().retain(|module| {
                    ShadowedModule::if_necessary(
                        Rc::clone(module),
                        Some(&forwarded_var_names),
                        Some(&forwarded_fn_names),
                        Some(&forwarded_mixin_names),
                    )
                    .is_none()
                });

                (*self.forwarded_modules).borrow_mut().retain(|module| {
                    ShadowedModule::if_necessary(
                        Rc::clone(module),
                        Some(&forwarded_var_names),
                        Some(&forwarded_fn_names),
                        Some(&forwarded_mixin_names),
                    )
                    .is_none()
                });

                let mut imported_modules = (*self.imported_modules).borrow_mut();
                let mut forwarded_modules = (*self.forwarded_modules).borrow_mut();

                imported_modules.extend(forwarded.borrow().iter().map(Rc::clone));
                forwarded_modules.extend(forwarded.borrow().iter().map(Rc::clone));
            } else {
                self.nested_forwarded_modules
                    .get_or_insert_with(|| {
                        Rc::new(RefCell::new(
                            (0..self.scopes.len())
                                .map(|_| Rc::new(RefCell::new(Vec::new())))
                                .collect(),
                        ))
                    })
                    .borrow_mut()
                    .last_mut()
                    .unwrap()
                    .borrow_mut()
                    .extend(forwarded.borrow().iter().map(Rc::clone));
            }

            // Remove existing member definitions that are now shadowed by the
            // forwarded modules. `ScopeMap::remove` leaves the survivors in
            // declaration order.
            for variable in &forwarded_var_names {
                self.scopes
                    .innermost_variables()
                    .borrow_mut()
                    .remove(variable);
            }
            self.scopes.last_variable_index.set(None);

            if let Some(functions) = self.scopes.innermost_functions() {
                let mut functions = functions.borrow_mut();
                for func in &forwarded_fn_names {
                    functions.remove(func);
                }
            }
            if let Some(mixins) = self.scopes.innermost_mixins() {
                let mut mixins = mixins.borrow_mut();
                for mixin in &forwarded_mixin_names {
                    mixins.remove(mixin);
                }
            }
        }
    }

    pub fn to_implicit_configuration(&self) -> Configuration {
        let mut configuration = crate::common::ScopeMap::default();

        // Match dart-sass: iterate scope levels from global (0) to innermost,
        // interleaving module variables and scope-local variables per level.
        // At each level, module variables are added first, then scope variables
        // (which can overwrite them). Inner scopes overwrite outer scopes.
        let variables = self.scopes.variable_maps();
        let nested_forwarded = self.nested_forwarded_modules.as_ref();

        for (i, scope_vars) in variables.enumerate() {
            // Add module variables for this scope level.
            if i == 0 {
                // Global scope: use imported_modules
                for module in self.imported_modules.borrow().iter() {
                    let m = (*module).borrow();
                    for (name, value) in m.scope().variables.iter() {
                        configuration.insert(name, ConfiguredValue::implicit(value));
                    }
                }
            } else if let Some(forwarded) = nested_forwarded {
                // Non-global scope: use nested_forwarded_modules[i]
                // (grass includes an entry for each scope level including global)
                let forwarded_ref = forwarded.borrow();
                if let Some(modules) = forwarded_ref.get(i) {
                    for module in modules.borrow().iter() {
                        let m = (*module).borrow();
                        for (name, value) in m.scope().variables.iter() {
                            configuration.insert(name, ConfiguredValue::implicit(value));
                        }
                    }
                }
            }

            // Add scope-local variables (overwrite module vars at same level).
            let entries = (**scope_vars).borrow();
            for (key, value) in entries.iter() {
                configuration.insert(*key, ConfiguredValue::implicit(value.clone()));
            }
        }

        Configuration::implicit_ordered(configuration)
    }

    pub fn forward_module(
        &mut self,
        module: Rc<RefCell<Module>>,
        rule: AstForwardRule<'static>,
    ) -> SassResult<()> {
        self.tracker().modules_changed();
        if let Some(prefix) = &rule.prefix {
            self.tracker().members_prefixed(prefix);
        }

        let new_span = rule.span;
        let view = ForwardedModule::if_necessary(module, rule);

        // Check for conflicts with previously forwarded modules.
        // Uses dart-sass's approach: maintain maps of name → source identity
        // for all previously forwarded members, and check the new module against
        // them. This avoids O(n²) module-pair comparisons.
        self.assert_no_conflicts(&view, new_span)?;

        (*self.forwarded_modules).borrow_mut().push(view);
        Ok(())
    }

    pub fn insert_mixin(&mut self, name: Identifier, mixin: Mixin) {
        self.tracker().wrote(name);
        self.scopes.insert_mixin(name, mixin);
    }

    pub fn mixin_exists(&self, name: Identifier, span: Span) -> SassResult<bool> {
        self.tracker().read(name);
        if self.scopes.mixin_exists(name) {
            return Ok(true);
        }
        Ok(self.get_mixin_from_global_modules(name, span)?.is_some())
    }

    pub fn get_mixin(
        &self,
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
    ) -> SassResult<Mixin> {
        if let Some(namespace) = namespace {
            let modules = (*self.modules).borrow();
            let module = modules.get(namespace.node, namespace.span)?;
            return (*module).borrow().get_mixin(name);
        }

        match self.scopes.get_mixin(name) {
            Ok(v) => Ok(v),
            Err(e) => {
                if let Some(v) = self.get_mixin_from_global_modules(name.node, name.span)? {
                    return Ok(v);
                }

                Err(e)
            }
        }
    }

    pub fn insert_fn(&mut self, func: SassFunction) {
        self.tracker().wrote(func.name());
        self.scopes.insert_fn(func);
    }

    pub fn fn_exists(&self, name: Identifier, span: Span) -> SassResult<bool> {
        self.tracker().read(name);
        if self.scopes.fn_exists(name) {
            return Ok(true);
        }
        Ok(self.get_function_from_global_modules(name, span)?.is_some())
    }

    pub fn get_fn(
        &self,
        name: Identifier,
        namespace: Option<Spanned<Identifier>>,
        span: Span,
    ) -> SassResult<Option<SassFunction>> {
        // Functions can't be declared inside functions, so this is never a
        // local. A miss counts too: the caller falls back to a builtin or to
        // plain CSS, which a later declaration would replace.
        self.tracker().read(name);
        if let Some(namespace) = namespace {
            let modules = (*self.modules).borrow();
            let module = modules.get(namespace.node, namespace.span)?;
            return Ok((*module).borrow().get_fn(name));
        }

        match self.scopes.get_fn(name) {
            Some(v) => Ok(Some(v)),
            None => self.get_function_from_global_modules(name, span),
        }
    }

    pub fn var_exists(
        &self,
        name: Identifier,
        namespace: Option<Spanned<Identifier>>,
        span: Span,
    ) -> SassResult<bool> {
        self.tracker().read(name);
        if let Some(namespace) = namespace {
            let modules = (*self.modules).borrow();
            let module = modules.get(namespace.node, namespace.span)?;
            return Ok((*module).borrow().var_exists(name));
        }

        if self.scopes.var_exists(name) {
            return Ok(true);
        }
        Ok(self.get_variable_from_global_modules(name, span)?.is_some())
    }

    pub fn global_var_exists(&self, name: Identifier, span: Span) -> SassResult<bool> {
        self.tracker().read(name);
        if (*self.global_vars()).borrow().contains_key(&name) {
            return Ok(true);
        }
        Ok(self.get_variable_from_global_modules(name, span)?.is_some())
    }

    pub fn get_var(
        &mut self,
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
    ) -> SassResult<Value> {
        if let Some(namespace) = namespace {
            self.tracker().read(name.node);
            let modules = (*self.modules).borrow();
            let module = modules.get(namespace.node, namespace.span)?;
            return (*module).borrow().get_var(name);
        }

        if let Some(v) = self.scopes.get_var(name.node) {
            self.note_scope_read(name.node);
            return Ok(v);
        }
        self.tracker().read(name.node);
        match self.get_variable_from_global_modules(name.node, name.span)? {
            Some(v) => Ok(v),
            None => Err(("Undefined variable.", name.span).into()),
        }
    }

    /// Reads a variable the same way [`Self::get_var`] does, with the same
    /// errors, but borrows a value that lives in a local scope instead of
    /// cloning it.
    pub fn var_ref(
        &self,
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
    ) -> SassResult<VarRef<'_>> {
        // Deliberately not delegating to `get_var`: a second caller makes
        // LLVM outline it from the evaluator's hot variable-read path.
        if let Some(namespace) = namespace {
            self.tracker().read(name.node);
            let modules = (*self.modules).borrow();
            let module = modules.get(namespace.node, namespace.span)?;
            let value = (*module).borrow().get_var(name)?;
            return Ok(VarRef::Owned(value));
        }

        if let Some(value) = self.scopes.var_ref(name.node) {
            self.note_scope_read(name.node);
            return Ok(VarRef::Local(value));
        }
        self.tracker().read(name.node);
        match self.get_variable_from_global_modules(name.node, name.span)? {
            Some(v) => Ok(VarRef::Owned(v)),
            None => Err(("Undefined variable.", name.span).into()),
        }
    }

    /// Resolves a variable the same way [`Self::get_var`] does, but returns
    /// `Ok(None)` instead of an "Undefined variable" error when it isn't
    /// found. A missing namespaced module is still an error.
    pub fn try_get_var(
        &mut self,
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
    ) -> SassResult<Option<Value>> {
        if let Some(namespace) = namespace {
            self.tracker().read(name.node);
            let modules = (*self.modules).borrow();
            let module = modules.get(namespace.node, namespace.span)?;
            return Ok((*module).borrow().get_var_no_err(name.node));
        }

        if let Some(v) = self.scopes.get_var(name.node) {
            self.note_scope_read(name.node);
            return Ok(Some(v));
        }
        self.tracker().read(name.node);
        self.get_variable_from_global_modules(name.node, name.span)
    }

    /// Reports a variable just found in these scopes, unless it is local.
    /// Relies on the lookup having set `last_variable_index`.
    #[inline]
    fn note_scope_read(&self, name: Identifier) {
        let tracker = self.tracker();
        if tracker.is_recording() && matches!(self.scopes.last_variable_index.get(), Some((_, 0))) {
            tracker.read(name);
        }
    }

    /// The hot maps-off entry point: monomorphized with `RECORD = false`,
    /// so the span-recording blocks (and the dead `None` argument) compile
    /// out and codegen matches the pre-source-map-provenance version.
    pub fn insert_var(
        &mut self,
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
        value: Value,
        is_global: bool,
        in_semi_global_scope: bool,
    ) -> SassResult<()> {
        self.insert_var_impl::<false>(
            name,
            namespace,
            value,
            is_global,
            in_semi_global_scope,
            None,
        )
    }

    /// Source-maps-on variant that additionally records `decl_span` as the
    /// variable's declaration-value span, in whichever destination the
    /// insert resolves to.
    pub fn insert_var_recording_span(
        &mut self,
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
        value: Value,
        is_global: bool,
        in_semi_global_scope: bool,
        decl_span: Option<Span>,
    ) -> SassResult<()> {
        self.insert_var_impl::<true>(
            name,
            namespace,
            value,
            is_global,
            in_semi_global_scope,
            decl_span,
        )
    }

    #[inline(always)]
    fn insert_var_impl<const RECORD: bool>(
        &mut self,
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
        value: Value,
        is_global: bool,
        in_semi_global_scope: bool,
        decl_span: Option<Span>,
    ) -> SassResult<()> {
        // Assignments to the global scope itself are reported by `Scopes`.
        if let Some(namespace) = namespace {
            self.tracker().wrote(name.node);
            let mut modules = (*self.modules).borrow_mut();
            let module = modules.get_mut(namespace.node, namespace.span)?;
            (*module).borrow_mut().update_var(name, value)?;
            if RECORD {
                if let Some(span) = decl_span {
                    (*module).borrow_mut().update_var_span(name.node, span);
                }
            }
            return Ok(());
        }

        if is_global || self.at_root() {
            let is_new = !self.scopes.global_var_exists(name.node);
            // If this module doesn't already contain a variable named [name], try
            // setting it in a global module.
            if is_new {
                let module_with_name = self.from_one_module(
                    |module| module.borrow().var_exists(*name).then(|| Rc::clone(module)),
                    |global| Ok(global.variable_owner(name.node, name.span)?.map(Rc::clone)),
                )?;

                if let Some(module_with_name) = module_with_name {
                    self.tracker().wrote(name.node);
                    module_with_name.borrow_mut().update_var(name, value)?;
                    if RECORD {
                        if let Some(span) = decl_span {
                            module_with_name
                                .borrow_mut()
                                .update_var_span(name.node, span);
                        }
                    }
                    return Ok(());
                }
            }

            if is_new && !self.at_root() {
                // A `!global` from inside a callable or block: the global scope
                // may belong to a module that has already been forwarded.
                note_late_member_declared();
            }
            self.scopes.insert_var(0, name.node, value);
            if RECORD {
                if let Some(span) = decl_span {
                    self.scopes.insert_var_span(0, name.node, span);
                }
            }
            return Ok(());
        }

        let index = self.scopes.find_var(name.node);

        // If the variable isn't found in any local scope, check nested forwarded
        // modules. An @import in a nested scope makes forwarded members available,
        // and assigning to them should update the original module's variable.
        if index.is_none() {
            if let Some(ref nfm) = self.nested_forwarded_modules {
                for modules in nfm.borrow().iter().rev() {
                    for module in modules.borrow().iter().rev() {
                        if module.borrow().var_exists(name.node) {
                            self.tracker().wrote(name.node);
                            module.borrow_mut().update_var(name, value)?;
                            if RECORD {
                                if let Some(span) = decl_span {
                                    module.borrow_mut().update_var_span(name.node, span);
                                }
                            }
                            return Ok(());
                        }
                    }
                }
            }
        }

        let mut index = index.unwrap_or(self.scopes.len() - 1);

        if !in_semi_global_scope && index == 0 {
            index = self.scopes.len() - 1;
        }

        self.scopes
            .last_variable_index
            .set(Some((name.node, index)));

        self.scopes.insert_var(index, name.node, value);
        if RECORD {
            if let Some(span) = decl_span {
                self.scopes.insert_var_span(index, name.node, span);
            }
        }

        Ok(())
    }

    /// The recorded declaration-value span for the variable `get_var` would
    /// resolve for `name`/`namespace` — dart-sass's
    /// `Environment.getVariableNode`, used only when source maps are on.
    /// Resolution order mirrors `get_var` (namespaced module, then scopes,
    /// then global modules in `from_one_module` order); `None` means either
    /// the variable resolves somewhere no span was recorded (builtins,
    /// pre-declared globals) or span tracking is disabled.
    pub fn get_var_span(
        &self,
        name: Spanned<Identifier>,
        namespace: Option<Spanned<Identifier>>,
    ) -> Option<Span> {
        if let Some(namespace) = namespace {
            let modules = (*self.modules).borrow();
            let module = modules.get(namespace.node, namespace.span).ok()?;
            return (*module).borrow().get_var_span(name.node);
        }

        if let Some(span) = self.scopes.get_var_span_entry(name.node) {
            return span;
        }

        // Mirrors `from_one_module`'s search order for `get_var`'s
        // global-module fallback. The ambiguity error isn't re-checked here:
        // the value lookup for this same variable already succeeded.
        if let Some(nested_forwarded_modules) = &self.nested_forwarded_modules {
            for modules in nested_forwarded_modules.borrow().iter().rev() {
                for module in modules.borrow().iter().rev() {
                    let m = (**module).borrow();
                    if m.var_exists(name.node) {
                        return m.get_var_span(name.node);
                    }
                }
            }
        }

        for module in self.imported_modules.borrow().iter() {
            let m = (**module).borrow();
            if m.var_exists(name.node) {
                return m.get_var_span(name.node);
            }
        }

        for module in self.global_modules.modules() {
            let m = (**module).borrow();
            if m.var_exists(name.node) {
                return m.get_var_span(name.node);
            }
        }

        None
    }

    pub fn at_root(&self) -> bool {
        self.scopes.len() == 1
    }

    pub fn scopes_mut(&mut self) -> &mut Scopes {
        &mut self.scopes
    }

    /// Enter a new scope, managing both variable scopes and nested forwarded modules.
    pub fn scope_enter(&mut self) {
        self.scopes.enter_new_scope();
        self.push_nested_forwarded_scope();
    }

    /// [`Self::scope_enter`] with a pre-populated variable map (see
    /// [`Scopes::enter_scope_with_variables`]).
    pub fn scope_enter_with_variables(
        &mut self,
        variables: Rc<RefCell<crate::common::ScopeMap<Value>>>,
    ) {
        self.scopes.enter_scope_with_variables(variables);
        self.push_nested_forwarded_scope();
    }

    #[inline]
    fn push_nested_forwarded_scope(&mut self) {
        if let Some(ref nfm) = self.nested_forwarded_modules {
            nfm.borrow_mut().push(Rc::new(RefCell::new(Vec::new())));
        }
    }

    /// Exit the current scope, managing both variable scopes and nested forwarded modules.
    pub fn scope_exit(&mut self) {
        self.scopes.exit_scope();
        if let Some(ref nfm) = self.nested_forwarded_modules {
            nfm.borrow_mut().pop();
        }
    }

    pub fn global_vars(&self) -> Rc<RefCell<crate::common::ScopeMap<Value>>> {
        self.scopes.global_variables()
    }

    pub fn global_mixins(&self) -> Rc<RefCell<crate::common::ScopeMap<Mixin>>> {
        self.scopes.global_mixins()
    }

    pub fn global_functions(&self) -> Rc<RefCell<crate::common::ScopeMap<SassFunction>>> {
        self.scopes.global_functions()
    }

    /// Check that `new_module` doesn't conflict with any already-forwarded modules,
    /// then add its members to the cached source identity map.
    fn assert_no_conflicts(
        &mut self,
        new_module: &Rc<RefCell<Module>>,
        new_span: Span,
    ) -> SassResult<()> {
        // A late !global invalidates both the module memo and this environment's
        // snapshot. Only variables can be added. Preserve identities inherited
        // from a parent during @import, which has its own forwarded_modules.
        if self.forwarded_member_epoch != member_epoch() {
            for module in self.forwarded_modules.borrow().iter() {
                let sources = collect_member_sources(module);
                let cache = Rc::make_mut(&mut self.forwarded_member_sources);
                for (&name, &source) in &sources.variables {
                    cache.variables.entry(name).or_insert(source);
                }
            }
            self.forwarded_member_epoch = member_epoch();
        }

        let cache = &self.forwarded_member_sources;
        let cache_empty =
            cache.variables.is_empty() && cache.functions.is_empty() && cache.mixins.is_empty();

        let new_sources = collect_member_sources(new_module);

        if cache_empty {
            // First forwarded module: no conflicts possible. Share its
            // (memoized) sources; a later merge copies them on write.
            self.forwarded_member_sources = new_sources;
            return Ok(());
        }

        // Check against cached existing sources.
        for (name, new_source) in &new_sources.variables {
            if let Some(&existing_source) = self.forwarded_member_sources.variables.get(name) {
                if *new_source != existing_source {
                    return Err((
                        format!("Two forwarded modules both define a variable named ${name}."),
                        new_span,
                    )
                        .into());
                }
            }
        }
        for (name, new_source) in &new_sources.functions {
            if let Some(&existing_source) = self.forwarded_member_sources.functions.get(name) {
                if *new_source != existing_source {
                    return Err((
                        format!("Two forwarded modules both define a function named {name}."),
                        new_span,
                    )
                        .into());
                }
            }
        }
        for (name, new_source) in &new_sources.mixins {
            if let Some(&existing_source) = self.forwarded_member_sources.mixins.get(name) {
                if *new_source != existing_source {
                    return Err((
                        format!("Two forwarded modules both define a mixin named {name}."),
                        new_span,
                    )
                        .into());
                }
            }
        }

        // Merge new sources into the cache.
        merge_member_sources(
            Rc::make_mut(&mut self.forwarded_member_sources),
            &new_sources,
        );

        Ok(())
    }

    fn get_variable_from_global_modules(
        &self,
        name: Identifier,
        span: Span,
    ) -> SassResult<Option<Value>> {
        self.from_one_module(
            |module| (**module).borrow().get_var_no_err(name),
            |global| global.variable(name, span),
        )
    }

    fn get_function_from_global_modules(
        &self,
        name: Identifier,
        span: Span,
    ) -> SassResult<Option<SassFunction>> {
        self.from_one_module(
            |module| (**module).borrow().get_fn(name),
            |global| global.function(name, span),
        )
    }

    fn get_mixin_from_global_modules(
        &self,
        name: Identifier,
        span: Span,
    ) -> SassResult<Option<Mixin>> {
        self.from_one_module(
            |module| (**module).borrow().get_mixin_no_err(name),
            |global| global.mixin(name, span),
        )
    }

    /// Detaches this environment's global modules for teardown, emptying
    /// the memos of the list it held.
    pub(crate) fn clear_global_modules(&mut self) -> Rc<GlobalModules> {
        let list = std::mem::take(&mut self.global_modules);
        list.clear_memos();
        list
    }

    pub fn add_module(
        &mut self,
        namespace: Option<Identifier>,
        module: Rc<RefCell<Module>>,
        span: Span,
    ) -> SassResult<()> {
        match namespace {
            Some(namespace) => {
                (*self.modules)
                    .borrow_mut()
                    .insert(namespace, module, span)?;
            }
            None => {
                let globals = self.scopes.global_variables();
                let conflicts = |name: &&Identifier| (*module).borrow().var_exists(**name);
                // Probe unordered; only on a conflict pay for declaration
                // order, so the reported name is the first one dart-sass hits.
                if (*globals)
                    .borrow()
                    .keys_unordered()
                    .any(|name| conflicts(&name))
                {
                    if let Some(name) = (*globals).borrow().keys().find(conflicts) {
                        return Err((
                            format!("This module and the new module both define a variable named \"${name}\".")
                        , span).into());
                    }
                }

                if !self
                    .global_modules
                    .modules()
                    .iter()
                    .any(|m| Rc::ptr_eq(m, &module))
                {
                    self.tracker().modules_changed();
                    match Rc::get_mut(&mut self.global_modules) {
                        Some(list) => {
                            list.modules.push(module);
                            list.clear_memos();
                        }
                        None => {
                            let mut modules = self.global_modules.modules().to_vec();
                            modules.push(module);
                            self.global_modules = Rc::new(GlobalModules {
                                modules,
                                ..GlobalModules::default()
                            });
                        }
                    }
                }
            }
        }

        Ok(())
    }

    pub fn to_module_with_upstream(
        self,
        extension_store: ExtensionStore,
        upstream: Vec<Rc<RefCell<Module>>>,
    ) -> Rc<RefCell<Module>> {
        debug_assert!(self.at_root());

        Rc::new(RefCell::new(Module::new_env_with_upstream(
            self,
            extension_store,
            upstream,
        )))
    }

    /// Looks a member up outside the local scopes. Members made available by
    /// `@import` take precedence and are searched first with `imported`;
    /// `global` then looks in the (memoized) global modules.
    fn from_one_module<T>(
        &self,
        imported: impl Fn(&Rc<RefCell<Module>>) -> Option<T>,
        global: impl FnOnce(&GlobalModules) -> SassResult<Option<T>>,
    ) -> SassResult<Option<T>> {
        match self.from_forwarded_or_imported(imported) {
            Some(value) => Ok(Some(value)),
            None => global(&self.global_modules),
        }
    }

    fn from_forwarded_or_imported<T>(
        &self,
        callback: impl Fn(&Rc<RefCell<Module>>) -> Option<T>,
    ) -> Option<T> {
        if let Some(nested_forwarded_modules) = &self.nested_forwarded_modules {
            for modules in nested_forwarded_modules.borrow().iter().rev() {
                for module in modules.borrow().iter().rev() {
                    if let Some(value) = callback(module) {
                        return Some(value);
                    }
                }
            }
        }

        for module in self.imported_modules.borrow().iter() {
            if let Some(value) = callback(module) {
                return Some(value);
            }
        }

        None
    }
}

/// The [`MemberSources`] of `module`, memoized per module and shared by every
/// later `@forward` that reaches it, until a late `!global` declaration
/// invalidates the memos (see [`note_late_member_declared`]).
///
/// Each module's sources are built from its children's memoized sources, so
/// forwarding a module costs one pass over its direct children instead of a
/// walk of its whole transitive `@forward` graph.
fn collect_member_sources(module: &Rc<RefCell<Module>>) -> Rc<MemberSources> {
    let borrowed = module.borrow();

    match &*borrowed {
        Module::Forwarded(fwd) => {
            let has_prefix = fwd.forward_rule.prefix.is_some();
            let has_filter = fwd.forward_rule.shown_variables.is_some()
                || fwd.forward_rule.shown_mixins_and_functions.is_some()
                || fwd
                    .forward_rule
                    .hidden_variables
                    .as_ref()
                    .is_some_and(|s| !s.is_empty())
                || fwd
                    .forward_rule
                    .hidden_mixins_and_functions
                    .as_ref()
                    .is_some_and(|s| !s.is_empty());

            let inner = Rc::clone(&fwd.inner);

            if !has_prefix && !has_filter {
                // No prefix or show/hide: the inner module's sources pass through.
                drop(borrowed);
                return collect_member_sources(&inner);
            }

            if let Some(memo) = borrowed
                .member_sources_memo()
                .and_then(MemberSourcesMemo::get)
            {
                return memo;
            }

            let prefix = fwd.forward_rule.prefix.clone();

            // Get visible keys (already prefixed by the scope's MapView chain)
            let scope = borrowed.scope();
            let visible_var_keys: FxHashSet<Identifier> =
                scope.variables.keys().into_iter().collect();
            let visible_fn_keys: FxHashSet<Identifier> =
                scope.functions.keys().into_iter().collect();
            let visible_mixin_keys: FxHashSet<Identifier> =
                scope.mixins.keys().into_iter().collect();

            drop(borrowed);

            // The inner module's sources carry un-prefixed names.
            let inner_sources = collect_member_sources(&inner);

            // Apply this forward's prefix and filter by visibility
            let mut prefixed_names = prefix.as_ref().map(|_| FxHashMap::default());
            let mut apply_prefix = |inner_name: Identifier| match &prefix {
                Some(p) => *prefixed_names
                    .as_mut()
                    .unwrap()
                    .entry(inner_name)
                    .or_insert_with(|| Identifier::from(format!("{p}{inner_name}"))),
                None => inner_name,
            };
            let mut result = MemberSources::default();
            for (&inner_name, &source) in &inner_sources.variables {
                let outer_name = apply_prefix(inner_name);
                if visible_var_keys.contains(&outer_name) {
                    result.variables.entry(outer_name).or_insert(source);
                }
            }
            for (&inner_name, &source) in &inner_sources.functions {
                let outer_name = apply_prefix(inner_name);
                if visible_fn_keys.contains(&outer_name) {
                    result.functions.entry(outer_name).or_insert(source);
                }
            }
            for (&inner_name, &source) in &inner_sources.mixins {
                let outer_name = apply_prefix(inner_name);
                if visible_mixin_keys.contains(&outer_name) {
                    result.mixins.entry(outer_name).or_insert(source);
                }
            }

            memoize(module, result)
        }
        Module::Shadowed(shd) => {
            if let Some(memo) = borrowed
                .member_sources_memo()
                .and_then(MemberSourcesMemo::get)
            {
                return memo;
            }

            let scope = borrowed.scope();
            let visible_var_keys: FxHashSet<Identifier> =
                scope.variables.keys().into_iter().collect();
            let visible_fn_keys: FxHashSet<Identifier> =
                scope.functions.keys().into_iter().collect();
            let visible_mixin_keys: FxHashSet<Identifier> =
                scope.mixins.keys().into_iter().collect();

            let inner = Rc::clone(&shd.inner);
            drop(borrowed);

            let inner_sources = collect_member_sources(&inner);

            let mut result = MemberSources::default();
            for (name, &source) in &inner_sources.variables {
                if visible_var_keys.contains(name) {
                    result.variables.entry(*name).or_insert(source);
                }
            }
            for (name, &source) in &inner_sources.functions {
                if visible_fn_keys.contains(name) {
                    result.functions.entry(*name).or_insert(source);
                }
            }
            for (name, &source) in &inner_sources.mixins {
                if visible_mixin_keys.contains(name) {
                    result.mixins.entry(*name).or_insert(source);
                }
            }

            memoize(module, result)
        }
        Module::Environment { env, .. } => {
            if let Some(memo) = borrowed
                .member_sources_memo()
                .and_then(MemberSourcesMemo::get)
            {
                return memo;
            }

            let source_ptr = Rc::as_ptr(module);
            let forwarded: Vec<Rc<RefCell<Module>>> = env
                .forwarded_modules
                .borrow()
                .iter()
                .map(Rc::clone)
                .collect();
            let local_vars = env.scopes.global_variables();
            let local_fns = env.scopes.global_functions();
            let local_mixins = env.scopes.global_mixins();
            drop(borrowed);

            // Forwarded modules come first (they take precedence for identity).
            let mut result = MemberSources::default();
            for fwd_module in &forwarded {
                merge_member_sources(&mut result, &collect_member_sources(fwd_module));
            }

            // Add locally defined PUBLIC members (not already claimed by forwarded modules)
            for name in (*local_vars).borrow().keys_unordered() {
                if name.is_public() {
                    result.variables.entry(*name).or_insert(source_ptr);
                }
            }
            for name in (*local_fns).borrow().keys_unordered() {
                if name.is_public() {
                    result.functions.entry(*name).or_insert(source_ptr);
                }
            }
            for name in (*local_mixins).borrow().keys_unordered() {
                if name.is_public() {
                    result.mixins.entry(*name).or_insert(source_ptr);
                }
            }

            memoize(module, result)
        }
        Module::Builtin { .. } => {
            // Builtin modules are small leaves; not worth a memo slot.
            let source_ptr = Rc::as_ptr(module);
            let scope = borrowed.scope();
            let mut result = MemberSources::default();
            for name in scope.variables.keys() {
                result.variables.entry(name).or_insert(source_ptr);
            }
            for name in scope.functions.keys() {
                result.functions.entry(name).or_insert(source_ptr);
            }
            for name in scope.mixins.keys() {
                result.mixins.entry(name).or_insert(source_ptr);
            }
            Rc::new(result)
        }
    }
}

/// Stores `sources` in `module`'s memo slot and returns them.
fn memoize(module: &Rc<RefCell<Module>>, sources: MemberSources) -> Rc<MemberSources> {
    let sources = Rc::new(sources);
    if let Some(memo) = module.borrow().member_sources_memo() {
        memo.set(Rc::clone(&sources));
    }
    sources
}

/// Adds `from`'s entries to `into`, keeping `into`'s source for names both have.
fn merge_member_sources(into: &mut MemberSources, from: &MemberSources) {
    if into.variables.is_empty() && into.functions.is_empty() && into.mixins.is_empty() {
        into.clone_from(from);
        return;
    }
    for (&name, &source) in &from.variables {
        into.variables.entry(name).or_insert(source);
    }
    for (&name, &source) in &from.functions {
        into.functions.entry(name).or_insert(source);
    }
    for (&name, &source) in &from.mixins {
        into.mixins.entry(name).or_insert(source);
    }
}
