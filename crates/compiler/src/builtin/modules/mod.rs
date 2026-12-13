use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
};

use rustc_hash::{FxHashMap, FxHashSet};

use codemap::{Span, Spanned};

use crate::{
    ast::{ArgumentResult, AstForwardRule, BuiltinMixin, Mixin, SassMixin},
    builtin::Builtin,
    common::{FxIndexSet, Identifier, ScopeMap},
    error::SassResult,
    evaluate::{Environment, Visitor},
    selector::ExtensionStore,
    utils::{
        BaseMapView, LimitedMapView, MapView, MergedMapView, PrefixedMapView, PublicMemberMapView,
    },
    value::{SassFunction, SassMap, Value},
};

use super::builtin_imports::QuoteKind;

mod color;
mod list;
mod map;
mod math;
mod meta;
mod selector;
mod string;

/// The identity of the module that defines a member: two forwarded members
/// with the same name conflict unless they share one.
pub(crate) type SourcePtr = *const RefCell<Module>;

/// Name → defining module for every member a module exposes, with names as
/// seen from outside it (prefixes applied, hidden members omitted). Used to
/// detect conflicting `@forward`s.
#[derive(Debug, Clone, Default)]
pub(crate) struct MemberSources {
    pub(crate) variables: FxHashMap<Identifier, SourcePtr>,
    pub(crate) functions: FxHashMap<Identifier, SourcePtr>,
    pub(crate) mixins: FxHashMap<Identifier, SourcePtr>,
}

thread_local! {
    /// Bumped whenever an already-loaded module may have gained a member,
    /// invalidating every [`MemberSourcesMemo`] and global-module variable
    /// memo on this thread.
    static MEMBER_EPOCH: Cell<u64> = const { Cell::new(0) };
}

/// Records that a module may have gained a member after it finished loading.
///
/// Modules are only forwarded once loaded, and Sass only lets one gain a
/// member afterwards in one way: a `!global` assignment, run from one of its
/// mixins or functions, that declares a new variable. Loading usually
/// predeclares those names, but not on every path (an `@import` of a
/// stylesheet that itself uses modules skips it), so callers report each
/// such declaration here instead of relying on that.
pub(crate) fn note_late_member_declared() {
    MEMBER_EPOCH.with(|epoch| epoch.set(epoch.get().wrapping_add(1)));
}

pub(crate) fn member_epoch() -> u64 {
    MEMBER_EPOCH.with(Cell::get)
}

/// A module's [`MemberSources`], kept until [`note_late_member_declared`]
/// reports that some module may have gained a member.
///
/// A cloned module is a distinct identity, so a clone starts empty.
#[derive(Debug, Default)]
pub(crate) struct MemberSourcesMemo(RefCell<Option<(u64, Rc<MemberSources>)>>);

impl MemberSourcesMemo {
    pub(crate) fn get(&self) -> Option<Rc<MemberSources>> {
        match &*self.0.borrow() {
            Some((epoch, sources)) if *epoch == member_epoch() => Some(Rc::clone(sources)),
            _ => None,
        }
    }

    pub(crate) fn set(&self, sources: Rc<MemberSources>) {
        *self.0.borrow_mut() = Some((member_epoch(), sources));
    }
}

impl Clone for MemberSourcesMemo {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// A [Module] that only exposes members that aren't shadowed by a given
/// blocklist of member names.
#[derive(Debug, Clone)]
pub(crate) struct ShadowedModule {
    pub(crate) inner: Rc<RefCell<Module>>,
    scope: ModuleScope,
    pub(crate) member_sources: MemberSourcesMemo,
}

impl ShadowedModule {
    pub fn new(
        module: Rc<RefCell<Module>>,
        variables: Option<&FxHashSet<Identifier>>,
        functions: Option<&FxHashSet<Identifier>>,
        mixins: Option<&FxHashSet<Identifier>>,
    ) -> Self {
        let module_scope = module.borrow().scope();

        let variables = Self::shadowed_map(Rc::clone(&module_scope.variables), variables);
        let functions = Self::shadowed_map(Rc::clone(&module_scope.functions), functions);
        let mixins = Self::shadowed_map(Rc::clone(&module_scope.mixins), mixins);

        let new_scope = ModuleScope {
            variables,
            functions,
            mixins,
        };

        Self {
            inner: module,
            scope: new_scope,
            member_sources: MemberSourcesMemo::default(),
        }
    }

    fn needs_blocklist<V: fmt::Debug + Clone>(
        map: Rc<dyn MapView<Value = V>>,
        blocklist: Option<&FxHashSet<Identifier>>,
    ) -> bool {
        blocklist.is_some()
            && !map.is_empty()
            && blocklist.unwrap().iter().any(|key| map.contains_key(*key))
    }

    fn shadowed_map<V: fmt::Debug + Clone + 'static>(
        map: Rc<dyn MapView<Value = V>>,
        blocklist: Option<&FxHashSet<Identifier>>,
    ) -> Rc<dyn MapView<Value = V>> {
        match blocklist {
            Some(..) if !Self::needs_blocklist(Rc::clone(&map), blocklist) => map,
            Some(blocklist) => Rc::new(LimitedMapView::blocklist(map, blocklist)),
            None => map,
        }
    }

    pub fn if_necessary(
        module: Rc<RefCell<Module>>,
        variables: Option<&FxHashSet<Identifier>>,
        functions: Option<&FxHashSet<Identifier>>,
        mixins: Option<&FxHashSet<Identifier>>,
    ) -> Option<Rc<RefCell<Module>>> {
        let module_scope = module.borrow().scope();

        let needs_blocklist = Self::needs_blocklist(Rc::clone(&module_scope.variables), variables)
            || Self::needs_blocklist(Rc::clone(&module_scope.functions), functions)
            || Self::needs_blocklist(Rc::clone(&module_scope.mixins), mixins);

        if needs_blocklist {
            Some(Rc::new(RefCell::new(Module::Shadowed(Self::new(
                module, variables, functions, mixins,
            )))))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ForwardedModule {
    scope: ModuleScope,
    pub(crate) inner: Rc<RefCell<Module>>,
    pub(crate) forward_rule: AstForwardRule<'static>,
    pub(crate) member_sources: MemberSourcesMemo,
}

impl ForwardedModule {
    pub fn new(module: Rc<RefCell<Module>>, rule: AstForwardRule<'static>) -> Self {
        let scope = (*module).borrow().scope();

        let variables = Self::forwarded_map(
            scope.variables,
            rule.prefix.as_deref(),
            rule.shown_variables.as_ref(),
            rule.hidden_variables.as_ref(),
        );

        let functions = Self::forwarded_map(
            scope.functions,
            rule.prefix.as_deref(),
            rule.shown_mixins_and_functions.as_ref(),
            rule.hidden_mixins_and_functions.as_ref(),
        );

        let mixins = Self::forwarded_map(
            scope.mixins,
            rule.prefix.as_deref(),
            rule.shown_mixins_and_functions.as_ref(),
            rule.hidden_mixins_and_functions.as_ref(),
        );

        let scope = ModuleScope {
            variables,
            mixins,
            functions,
        };

        ForwardedModule {
            inner: module,
            forward_rule: rule,
            scope,
            member_sources: MemberSourcesMemo::default(),
        }
    }

    fn forwarded_map<T: Clone + fmt::Debug + 'static>(
        mut map: Rc<dyn MapView<Value = T>>,
        prefix: Option<&str>,
        safelist: Option<&FxIndexSet<Identifier>>,
        blocklist: Option<&FxHashSet<Identifier>>,
    ) -> Rc<dyn MapView<Value = T>> {
        debug_assert!(safelist.is_none() || blocklist.is_none());

        if prefix.is_none() && safelist.is_none() && blocklist.is_none() {
            return map;
        }

        if let Some(prefix) = prefix {
            map = Rc::new(PrefixedMapView::new(map, prefix.to_owned()));
        }

        // Apply show/hide after prefix, since show/hide names are in prefixed form
        if let Some(safelist) = safelist {
            map = Rc::new(LimitedMapView::safelist(map, safelist));
        } else if let Some(blocklist) = blocklist {
            map = Rc::new(LimitedMapView::blocklist(map, blocklist));
        }

        map
    }

    pub fn if_necessary(
        module: Rc<RefCell<Module>>,
        rule: AstForwardRule<'static>,
    ) -> Rc<RefCell<Module>> {
        if rule.prefix.is_none()
            && rule.shown_mixins_and_functions.is_none()
            && rule.shown_variables.is_none()
            && rule
                .hidden_mixins_and_functions
                .as_ref()
                .is_some_and(FxHashSet::is_empty)
            && rule
                .hidden_variables
                .as_ref()
                .is_some_and(FxHashSet::is_empty)
        {
            module
        } else {
            Rc::new(RefCell::new(Module::Forwarded(ForwardedModule::new(
                module, rule,
            ))))
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ModuleScope {
    pub variables: Rc<dyn MapView<Value = Value>>,
    pub mixins: Rc<dyn MapView<Value = Mixin>>,
    pub functions: Rc<dyn MapView<Value = SassFunction>>,
}

impl ModuleScope {
    pub fn new() -> Self {
        Self {
            variables: Rc::new(BaseMapView(Rc::new(RefCell::new(ScopeMap::default())))),
            mixins: Rc::new(BaseMapView(Rc::new(RefCell::new(ScopeMap::default())))),
            functions: Rc::new(BaseMapView(Rc::new(RefCell::new(ScopeMap::default())))),
        }
    }
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum Module {
    Environment {
        scope: ModuleScope,
        upstream: Vec<Rc<RefCell<Module>>>,
        extension_store: ExtensionStore,
        env: Environment,
        member_sources: MemberSourcesMemo,
    },
    Builtin {
        scope: ModuleScope,
    },
    Forwarded(ForwardedModule),
    Shadowed(ShadowedModule),
}

#[derive(Debug, Clone)]
pub(crate) struct Modules(pub FxHashMap<Identifier, Rc<RefCell<Module>>>);

impl Modules {
    pub fn new() -> Self {
        Self(FxHashMap::default())
    }

    pub fn insert(
        &mut self,
        name: Identifier,
        module: Rc<RefCell<Module>>,
        span: Span,
    ) -> SassResult<()> {
        if self.0.contains_key(&name) {
            return Err((
                format!("There's already a module with namespace \"{name}\"."),
                span,
            )
                .into());
        }

        self.0.insert(name, module);

        Ok(())
    }

    pub fn get(&self, name: Identifier, span: Span) -> SassResult<Rc<RefCell<Module>>> {
        match self.0.get(&name) {
            Some(v) => Ok(Rc::clone(v)),
            None => Err((
                format!(
                    "There is no module with the namespace \"{}\".",
                    name.as_str()
                ),
                span,
            )
                .into()),
        }
    }

    pub fn get_mut(
        &mut self,
        name: Identifier,
        span: Span,
    ) -> SassResult<&mut Rc<RefCell<Module>>> {
        match self.0.get_mut(&name) {
            Some(v) => Ok(v),
            None => Err((
                format!(
                    "There is no module with the namespace \"{}\".",
                    name.as_str()
                ),
                span,
            )
                .into()),
        }
    }
}

fn member_map<V: fmt::Debug + Clone + 'static>(
    local: Rc<dyn MapView<Value = V>>,
    others: Vec<Rc<dyn MapView<Value = V>>>,
) -> Rc<dyn MapView<Value = V>> {
    let local_map = PublicMemberMapView(local);

    if others.is_empty() {
        return Rc::new(local_map);
    }

    let mut all_maps: Vec<Rc<dyn MapView<Value = V>>> =
        others.into_iter().filter(|map| !map.is_empty()).collect();

    if all_maps.is_empty() {
        return Rc::new(local_map);
    }

    all_maps.push(Rc::new(local_map));

    Rc::new(MergedMapView::new(all_maps))
}

impl Module {
    pub fn new_env_with_upstream(
        env: Environment,
        extension_store: ExtensionStore,
        upstream: Vec<Rc<RefCell<Module>>>,
    ) -> Self {
        let variables = {
            let variables = (*env.forwarded_modules).borrow();
            let variables = variables
                .iter()
                .map(|module| Rc::clone(&(*module).borrow().scope().variables));
            let this = Rc::new(BaseMapView(env.global_vars()));
            member_map(this, variables.collect())
        };

        let mixins = {
            let mixins = (*env.forwarded_modules).borrow();
            let mixins = mixins
                .iter()
                .map(|module| Rc::clone(&(*module).borrow().scope().mixins));
            let this = Rc::new(BaseMapView(env.global_mixins()));
            member_map(this, mixins.collect())
        };

        let functions = {
            let functions = (*env.forwarded_modules).borrow();
            let functions = functions
                .iter()
                .map(|module| Rc::clone(&(*module).borrow().scope().functions));
            let this = Rc::new(BaseMapView(env.global_functions()));
            member_map(this, functions.collect())
        };

        let scope = ModuleScope {
            variables,
            mixins,
            functions,
        };

        Module::Environment {
            scope,
            upstream,
            extension_store,
            env,
            member_sources: MemberSourcesMemo::default(),
        }
    }

    pub fn new_builtin() -> Self {
        Module::Builtin {
            scope: ModuleScope::new(),
        }
    }

    /// The memo slot for this module's [`MemberSources`]. Builtin modules are
    /// small leaves and have none.
    pub(crate) fn member_sources_memo(&self) -> Option<&MemberSourcesMemo> {
        match self {
            Self::Environment { member_sources, .. } => Some(member_sources),
            Self::Forwarded(fwd) => Some(&fwd.member_sources),
            Self::Shadowed(shd) => Some(&shd.member_sources),
            Self::Builtin { .. } => None,
        }
    }

    pub(crate) fn scope(&self) -> ModuleScope {
        match self {
            Self::Builtin { scope }
            | Self::Environment { scope, .. }
            | Self::Forwarded(ForwardedModule { scope, .. })
            | Self::Shadowed(ShadowedModule { scope, .. }) => scope.clone(),
        }
    }

    pub(crate) fn scope_ref(&self) -> &ModuleScope {
        match self {
            Self::Builtin { scope }
            | Self::Environment { scope, .. }
            | Self::Forwarded(ForwardedModule { scope, .. })
            | Self::Shadowed(ShadowedModule { scope, .. }) => scope,
        }
    }

    pub fn get_var(&self, name: Spanned<Identifier>) -> SassResult<Value> {
        let scope = self.scope_ref();

        match scope.variables.get(name.node) {
            Some(v) => Ok(v),
            None => Err(("Undefined variable.", name.span).into()),
        }
    }

    pub fn get_var_no_err(&self, name: Identifier) -> Option<Value> {
        let scope = self.scope_ref();

        scope.variables.get(name)
    }

    pub fn get_mixin_no_err(&self, name: Identifier) -> Option<Mixin> {
        let scope = self.scope_ref();

        scope.mixins.get(name)
    }

    /// The recorded declaration-value span for a variable visible through
    /// this module — dart-sass's `Module.variableNodes` lookup, used only
    /// for source maps. Resolution mirrors `get_var`: for `Environment`
    /// modules local public members win over forwarded ones (the local map
    /// is last in `new_env_with_upstream`'s `MergedMapView`, and later maps
    /// shadow earlier ones); `Forwarded`/`Shadowed` check visibility through
    /// their filtered view, then recurse with the prefix stripped. Builtin
    /// variables have no declaration site, matching dart (whose builtin
    /// modules have no `variableNodes`).
    pub fn get_var_span(&self, name: Identifier) -> Option<Span> {
        match self {
            Self::Builtin { .. } => None,
            Self::Environment { env, .. } => {
                if name.is_public() && (*env.global_vars()).borrow().contains_key(&name) {
                    return env.scopes.get_var_span_entry(name).flatten();
                }

                let forwarded = env.forwarded_modules.borrow();
                for module in forwarded.iter().rev() {
                    let m = (*module).borrow();
                    if m.var_exists(name) {
                        return m.get_var_span(name);
                    }
                }

                None
            }
            Self::Forwarded(fwd) => {
                if !self.scope_ref().variables.contains_key(name) {
                    return None;
                }

                let inner_name = match &fwd.forward_rule.prefix {
                    Some(prefix) => Identifier::from(name.as_str().strip_prefix(prefix.as_str())?),
                    None => name,
                };

                fwd.inner.borrow().get_var_span(inner_name)
            }
            Self::Shadowed(shd) => {
                if !self.scope_ref().variables.contains_key(name) {
                    return None;
                }

                shd.inner.borrow().get_var_span(name)
            }
        }
    }

    /// Record the declaration-value span for a variable just written via
    /// [`Self::update_var`] (source maps only). Mirrors `update_var`'s
    /// destination choice; callers invoke it only after `update_var`
    /// succeeded. No-op when the owning environment isn't span-tracking.
    pub fn update_var_span(&mut self, name: Identifier, span: Span) {
        match self {
            Self::Builtin { .. } => {}
            Self::Environment { env, .. } => {
                for module in env.forwarded_modules.borrow().iter() {
                    if module.borrow().var_exists(name) {
                        module.borrow_mut().update_var_span(name, span);
                        return;
                    }
                }

                env.scopes.insert_var_span(0, name, span);
            }
            Self::Forwarded(fwd) => {
                let inner_name = match &fwd.forward_rule.prefix {
                    Some(prefix) => match name.as_str().strip_prefix(prefix.as_str()) {
                        Some(stripped) => Identifier::from(stripped),
                        None => return,
                    },
                    None => name,
                };

                fwd.inner.borrow_mut().update_var_span(inner_name, span);
            }
            Self::Shadowed(shd) => shd.inner.borrow_mut().update_var_span(name, span),
        }
    }

    pub fn update_var(&mut self, name: Spanned<Identifier>, value: Value) -> SassResult<()> {
        // For Environment modules, check forwarded modules first.
        // When a midstream module shadows an upstream variable (via @forward),
        // assignment through the midstream's namespace should go to the upstream
        // (forwarded) variable, matching dart-sass's _modulesByVariable behavior.
        if let Self::Environment { env, scope, .. } = self {
            for module in env.forwarded_modules.borrow().iter() {
                if module.borrow().var_exists(name.node) {
                    module.borrow_mut().update_var(name, value)?;
                    return Ok(());
                }
            }

            if scope.variables.insert(name.node, value).is_none() {
                return Err(("Undefined variable.", name.span).into());
            }

            return Ok(());
        }

        let scope = match self {
            Self::Builtin { .. } => {
                return Err(("Cannot modify built-in variable.", name.span).into())
            }
            Self::Environment { .. } => unreachable!(),
            Self::Forwarded(ForwardedModule { scope, .. })
            | Self::Shadowed(ShadowedModule { scope, .. }) => scope.clone(),
        };

        if scope.variables.insert(name.node, value).is_none() {
            return Err(("Undefined variable.", name.span).into());
        }

        Ok(())
    }

    pub fn get_mixin(&self, name: Spanned<Identifier>) -> SassResult<Mixin> {
        let scope = self.scope_ref();

        match scope.mixins.get(name.node) {
            Some(v) => Ok(v),
            None => Err(("Undefined mixin.", name.span).into()),
        }
    }

    pub fn insert_builtin_mixin(&mut self, name: &'static str, mixin: BuiltinMixin) {
        let scope = self.scope_ref();

        scope.mixins.insert(name.into(), Mixin::Builtin(mixin));
    }

    pub fn insert_builtin_mixin_with_content(&mut self, name: &'static str, mixin: BuiltinMixin) {
        let scope = self.scope_ref();

        scope
            .mixins
            .insert(name.into(), Mixin::BuiltinWithContent(mixin));
    }

    pub fn insert_builtin_var(&mut self, name: &'static str, value: Value) {
        let ident = name.into();

        let scope = self.scope_ref();

        scope.variables.insert(ident, value);
    }

    pub fn get_fn(&self, name: Identifier) -> Option<SassFunction> {
        let scope = self.scope_ref();

        scope.functions.get(name)
    }

    pub fn var_exists(&self, name: Identifier) -> bool {
        let scope = self.scope_ref();

        scope.variables.contains_key(name)
    }

    pub fn mixin_exists(&self, name: Identifier) -> bool {
        let scope = self.scope_ref();

        scope.mixins.contains_key(name)
    }

    pub fn fn_exists(&self, name: Identifier) -> bool {
        let scope = self.scope_ref();

        scope.functions.contains_key(name)
    }

    pub fn insert_builtin(
        &mut self,
        name: &'static str,
        function: fn(ArgumentResult, &mut Visitor) -> SassResult<Value>,
    ) {
        let ident = name.into();

        let scope = match self {
            Self::Builtin { scope } => scope,
            _ => unreachable!(),
        };

        scope
            .functions
            .insert(ident, SassFunction::Builtin(Builtin::new(function), ident));
    }

    pub fn functions(&self, span: Span) -> SassMap {
        SassMap::new_with(
            self.scope_ref()
                .functions
                .iter()
                .into_iter()
                .filter(|(key, _)| !key.as_str().starts_with('-'))
                .map(|(key, value)| {
                    (
                        Value::String(key.to_string().into(), QuoteKind::Quoted).span(span),
                        Value::FunctionRef(Box::new(value)),
                    )
                })
                .collect::<Vec<_>>(),
        )
    }

    pub fn mixins(&self, span: Span) -> SassMap {
        SassMap::new_with(
            self.scope_ref()
                .mixins
                .iter()
                .into_iter()
                .filter(|(key, _)| !key.as_str().starts_with('-'))
                .map(|(key, value)| {
                    (
                        Value::String(key.to_string().into(), QuoteKind::Quoted).span(span),
                        Value::MixinRef(Box::new(SassMixin {
                            name: key,
                            mixin: value,
                        })),
                    )
                })
                .collect::<Vec<_>>(),
        )
    }

    pub fn variables(&self, span: Span) -> SassMap {
        SassMap::new_with(
            self.scope_ref()
                .variables
                .iter()
                .into_iter()
                .filter(|(key, _)| !key.as_str().starts_with('-'))
                .map(|(key, value)| {
                    (
                        Value::String(key.to_string().into(), QuoteKind::Quoted).span(span),
                        value,
                    )
                })
                .collect::<Vec<_>>(),
        )
    }
}

pub(crate) fn declare_module_color() -> Module {
    let mut module = Module::new_builtin();
    color::declare(&mut module);
    module
}

pub(crate) fn declare_module_list() -> Module {
    let mut module = Module::new_builtin();
    list::declare(&mut module);
    module
}

pub(crate) fn declare_module_map() -> Module {
    let mut module = Module::new_builtin();
    map::declare(&mut module);
    module
}

pub(crate) fn declare_module_math() -> Module {
    let mut module = Module::new_builtin();
    math::declare(&mut module);
    module
}

pub(crate) fn declare_module_meta() -> Module {
    let mut module = Module::new_builtin();
    meta::declare(&mut module);
    module
}

pub(crate) fn declare_module_selector() -> Module {
    let mut module = Module::new_builtin();
    selector::declare(&mut module);
    module
}

pub(crate) fn declare_module_string() -> Module {
    let mut module = Module::new_builtin();
    string::declare(&mut module);
    module
}
