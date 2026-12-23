//! The functions and mixins of `sass:meta` that need more than their
//! arguments.

use super::call::{misfit, ArgList};
use super::eval::*;
use super::origins::Track;
use crate::program::*;
use crate::values::builtins::{calc_only, string, the_map, Ask, Builtin, BUILTINS};
use crate::values::deprecated::Deprecation;
use crate::values::sass_modules::*;
use crate::values::signatures;
use crate::values::*;
use crate::vars::{Config, Given, Member as Kind, Used};

/// The value for a module of this number, which goes by this name.
fn reference(module: Used, name: u32) -> V {
    match module {
        Used::Module(module) => V::Module(name, module),
        Used::BuiltIn(builtin) => V::Module(name, MEMBER | module_number(builtin)),
    }
}

/// The function of a built-in module: a tagged id for `V::Func`.
fn member_function(function: u32) -> u32 {
    match member_name(function) {
        // The only one that is the same function as the global one.
        name @ "ie-hex-str" => BUILTIN | BUILTINS.iter().position(|b| b.name == name).expect("it is global") as u32,
        _ => MEMBER | function,
    }
}

impl<'a> Engine<'a> {
    // ---- functions ------------------------------------------------------

    #[cold]
    #[inline(never)]
    pub(super) fn answer(&mut self, ask: Ask, a: &[V], at: Span) -> R<V> {
        let function = match ask {
            Ask::Selectors(function) => {
                let done = self.sheet.selector_function(&mut self.v, function, a);
                return done.map_err(|e| self.in_argument(e));
            }
            Ask::AcceptsContent => {
                let accepts = match a[0].k() {
                    K::Mixin(f) if f & MEMBER != 0 => builtin_mixin_name(f & !MEMBER) == "apply",
                    K::Mixin(f) => self.ast.callables[f as usize].has_content,
                    _ => return error(format!("$mixin: {} is not a mixin reference.", self.v.show(a[0]))),
                };
                return Ok(V::Bool(accepts));
            }
            Ask::ContentExists => {
                if self.ast.in_mixin.binary_search(&self.run.caller).is_err() {
                    return error("content-exists() may only be called within a mixin.");
                }
                return Ok(V::Bool(self.run.content != NONE));
            }
            Ask::Variables => return self.members(a[0], Kind::Var),
            Ask::Functions => return self.members(a[0], Kind::Function),
            Ask::Mixins => return self.members(a[0], Kind::Mixin),
            Ask::GetModule => {
                let module = self.module_of(a[0], None)?;
                return Ok(self.reference_to(module));
            }
            Ask::Load => {
                // It may print, and set variables.
                self.vars.impure();
                let on = std::mem::replace(&mut self.origins.on, self.origins.track != Track::None);
                let module = self.load_named(a[0], a[1], "load", at)?;
                self.origins.on = on;
                return Ok(self.reference_to(module));
            }
            Ask::LocalVariable => "variable-exists",
            Ask::Variable => "global-variable-exists",
            Ask::Function => "function-exists",
            Ask::Mixin => "mixin-exists",
            Ask::GetFunction => "get-function",
            Ask::GetMixin => "get-mixin",
        };
        let (_, name) = string(&self.v, a[0], "name")?;
        let given = a.get(if ask == Ask::GetFunction { 2 } else { 1 }).filter(|v| !v.is_unset());
        let of_module = |engine: &mut Self| match given {
            Some(&module) => engine.module_of(module, Some(function).filter(|_| ask != Ask::GetMixin)).map(Some),
            None => Ok(None),
        };
        // In the order that Dart Sass looks at them, which it warns in.
        let mut found = if ask == Ask::GetFunction { of_module(self)? } else { None };
        let sym = self.v.meta_name(a[0], function, &format!("meta.{function}(%s)")).unwrap_or(0);
        if ask != Ask::GetFunction {
            found = of_module(self)?;
        }
        let module = found;
        if ask == Ask::GetMixin {
            return match self.find_mixin(sym, module)? {
                Some(f) => {
                    self.take(f);
                    Ok(V::Mixin(f))
                }
                None => error(format!("Mixin not found: {}", self.v.show(a[0]))),
            };
        }
        if ask == Ask::GetFunction {
            if !a[1].is_undef() && truthy(a[1]) {
                if module.is_some() {
                    return error("$css and $module may not both be passed at once.");
                }
                return Ok(V::Func(PLAIN | name));
            }
            return match self.find_any_function(sym, module)? {
                Some(f) => {
                    self.take(f);
                    Ok(V::Func(f))
                }
                None => error(format!("Function not found: {}", self.v.show(a[0]))),
            };
        }
        self.vars.impure();
        Ok(V::Bool(match ask {
            Ask::Variable => self.variable_exists(sym, module, false)?,
            Ask::LocalVariable => self.variable_exists(sym, module, true)?,
            Ask::Function => self.find_any_function(sym, module)?.is_some(),
            _ => self.find_mixin(sym, module)?.is_some(),
        }))
    }

    /// The module that an argument called `$module` stands for. `caller` is the
    /// function that got it, unless that is about modules anyway.
    fn module_of(&mut self, v: V, caller: Option<&str>) -> R<Used> {
        let id = match v.k() {
            K::Module(_, id) if id & MEMBER != 0 => return Ok(Used::BuiltIn(module_called(id & !MEMBER))),
            K::Module(_, id) => return Ok(Used::Module(id)),
            K::Str(_, id) => id,
            _ => return error(format!("$module: {} is neither a string nor a module reference.", self.v.show(v))),
        };
        let call = caller.map_or("meta.get-module(%s)".to_owned(), |caller| format!("meta.{caller}(..., $module: %s)"));
        match self.v.meta_name(v, caller.unwrap_or("get-module"), &call) {
            Some(_) => self.vars.used_as(&self.v, self.caller(), id),
            None => error(format!("There is no module with namespace \"{}\".", self.v.text(id))),
        }
    }

    fn reference_to(&mut self, module: Used) -> V {
        let name = match module {
            Used::BuiltIn(name) => Some(name),
            Used::Module(module) => default_namespace(self.v.text(self.vars.path_of(module))).ok(),
        };
        let name = name.map_or(NONE, |name| self.v.intern(name));
        reference(module, name)
    }

    /// A map of what users of a module see.
    fn members(&mut self, module: V, member: Kind) -> R<V> {
        self.vars.impure();
        let members: Vec<(u32, V)> = match self.module_of(module, None)? {
            Used::Module(module) => self.vars.members(&mut self.v, module, member),
            Used::BuiltIn(module) => {
                let members: Vec<(&str, V)> = match member {
                    Kind::Var => {
                        let value = |name| V::Num(0, builtin_variable(module, name).expect("it has one"));
                        builtin_variables(module).map(|name| (name, value(name))).collect()
                    }
                    Kind::Function => {
                        builtin_functions(module).map(|(name, f)| (name, V::Func(member_function(f)))).collect()
                    }
                    Kind::Mixin => builtin_mixins(module).map(|(name, f)| (name, V::Mixin(MEMBER | f))).collect(),
                };
                members.into_iter().map(|(name, v)| (self.v.intern(name), v)).collect()
            }
        };
        let entries: Vec<MapEntry> = members.iter().map(|&(name, v)| self.v.entry(V::Str(true, name), v)).collect();
        Ok(self.v.map(&entries))
    }

    /// `call()` with collected arguments. `fresh` if it goes by its global name
    /// and that was not warned about yet.
    pub(super) fn call_by_reference(&mut self, b: &Builtin, mut list: ArgList, at: Span, fresh: bool) -> R<V> {
        let count = list.pos.len();
        let names: Vec<u32> = list.named.iter().map(|n| n.0).collect();
        if fresh {
            self.say_global(b, count, &names, at);
        }
        let named = names.iter().position(|&n| self.v.text(n) == "function");
        let function = match named {
            Some(i) if count == 0 => list.named.remove(i).1,
            None if count > 0 => {
                list.origins.remove(0);
                list.pos.remove(0)
            }
            _ => return misfit(b).map_err(|e| self.builtin_failed(e, b, count, &names, at)),
        };
        if self.origins.on {
            // Dart Sass passes them on as one list.
            let origin = self.origins.of_place(at);
            list.origins.fill(origin);
            list.named.iter_mut().for_each(|n| n.2 = origin);
        }
        let f = match function.k() {
            K::Func(f) => f,
            K::Str(_, id) => {
                self.v.say_call_string(function);
                self.pass_on(at);
                match self.v.usual_name(id) {
                    None => PLAIN | id,
                    Some(sym) => match self.find_any_function(sym, None)? {
                        Some(f) => f,
                        None => {
                            let name = resolved(self.v.text(id)).expect("it is one");
                            let lower = name.to_ascii_lowercase();
                            if BUILTINS.iter().any(|b| b.name == lower && b.calc.is_some_and(|kind| !kind.legacy())) {
                                return error_at("Rest arguments can't be used with calculations.", Marks::at(at));
                            }
                            PLAIN | self.v.intern(&name)
                        }
                    },
                }
            }
            _ => {
                let e = error(format!("$function: {} is not a function reference.", self.v.show(function)));
                return e.map_err(|e| located(e, at));
            }
        };
        self.call_value(f, list, at)
    }

    /// A value is about to refer to a function or mixin. If a block defined it,
    /// the variables of that must stay.
    fn take(&mut self, f: u32) {
        if f & (BUILTIN | PLAIN | MEMBER) != 0 || self.ast.callables[f as usize].outer == NONE {
            return;
        }
        // Another run may give another one.
        self.vars.impure();
        let callable = &mut self.ast.callables[f as usize];
        callable.taken = true;
        if !self.run.kept.contains(&(callable.outer as usize)) {
            self.run.kept.push(callable.outer as usize);
        }
    }

    // ---- finding members ------------------------------------------------
    //
    // These look for a member the way the built-in function that is running
    // does: in a module, or among what is in sight where that was called.

    /// The function of that name: a tagged id for `V::Func`.
    fn find_any_function(&mut self, sym: u32, module: Option<Used>) -> R<Option<u32>> {
        let found = self.find_function(sym, module)?;
        let global = || {
            let built_in = global_function(sym).filter(|&f| !calc_only(f));
            built_in.or_else(|| self.hosted.find(sym)).filter(|_| module.is_none())
        };
        Ok(found.or_else(global))
    }

    /// The same without the global built-in ones.
    fn find_function(&mut self, sym: u32, module: Option<Used>) -> R<Option<u32>> {
        let own = self.find(Kind::Function, sym, module)?;
        let name = self.v.text(sym);
        match (own, self.find_built_in(module, |m| builtin_function(m, name))) {
            (NONE, built_in) => Ok(built_in.map(member_function)),
            (own, None) => Ok(Some(own)),
            _ => unsupported("a function that a built-in module used with `as *` has too"),
        }
    }

    /// The same for a mixin and `V::Mixin`.
    fn find_mixin(&mut self, sym: u32, module: Option<Used>) -> R<Option<u32>> {
        let own = self.find(Kind::Mixin, sym, module)?;
        let name = self.v.text(sym);
        let built_in = self.find_built_in(module, |m| builtin_mixin(m, name)).map(|f| MEMBER | f);
        Ok(if own == NONE { built_in } else { Some(own) })
    }

    /// Where the caller of the built-in function that is running may have a
    /// local variable of that name.
    fn sight_of(&self, sym: u32) -> Option<u32> {
        let at = self.ast.in_sight.binary_search_by_key(&self.run.caller, |s| s.0).ok()?;
        let (_, start, len) = self.ast.in_sight[at];
        let names = &self.ast.extra[start as usize..(start + len) as usize];
        names.chunks(2).find(|n| n[0] == sym).map(|n| n[1])
    }

    /// The same for functions and mixins.
    fn chain_of(&self, member: Kind, sym: u32) -> Option<u32> {
        let at = self.ast.callables_in_sight.binary_search_by_key(&self.run.caller, |s| s.0).ok()?;
        let (_, start, len) = self.ast.callables_in_sight[at];
        let name = sym | if member == Kind::Mixin { MIXIN } else { 0 };
        self.ast.parts(Tpl { start, len }).chunks(2).find(|n| n[0] == name).map(|n| n[1])
    }

    fn global_exists(&mut self, sym: u32) -> R<bool> {
        let module = self.vars.module_of(self.caller());
        let slot = self.vars.slot(module, Kind::Var, sym);
        Ok(!self.vars.variable(&self.v, slot)?.is_undef())
    }

    /// The environment that called the built-in function now running.
    fn caller(&self) -> u32 {
        self.ast.calls[self.run.caller as usize].env
    }

    /// `local` if local variables count too.
    fn variable_exists(&mut self, sym: u32, module: Option<Used>, local: bool) -> R<bool> {
        let own = match module {
            Some(Used::Module(module)) => self.vars.has_variable(&self.v, module, sym),
            Some(Used::BuiltIn(_)) => false,
            None if local => match self.sight_of(sym) {
                Some(sight) => !self.look(sight)?.is_undef(),
                None => self.global_exists(sym)?,
            },
            None => self.global_exists(sym)?,
        };
        let name = self.v.text(sym);
        Ok(own || self.find_built_in(module, |m| builtin_variable(m, name)).is_some())
    }

    /// The user function or mixin, or NONE.
    fn find(&mut self, member: Kind, sym: u32, module: Option<Used>) -> R<u32> {
        match module {
            Some(Used::Module(module)) => Ok(self.vars.callable_of(&self.v, module, member, sym)),
            Some(Used::BuiltIn(_)) => Ok(NONE),
            None => {
                let module = self.vars.module_of(self.caller());
                let slot = self.vars.slot(module, member, sym);
                if let Some(chain) = self.chain_of(member, sym) {
                    if let Some(id) = self.defined_in_block(member, chain, slot)? {
                        return Ok(id);
                    }
                }
                self.vars.callable(&self.v, member, sym, slot)
            }
        }
    }

    /// What `has` finds in a built-in module, or in those used with `as *`.
    fn find_built_in<T>(&self, module: Option<Used>, has: impl Fn(&'static str) -> Option<T>) -> Option<T> {
        match module {
            None => self.vars.star_built_in(self.caller(), has),
            Some(Used::BuiltIn(name)) => has(name),
            Some(Used::Module(_)) => None,
        }
    }

    // ---- mixins ---------------------------------------------------------

    /// Runs the `@include` of a mixin that is not the stylesheet's own.
    /// `module` is the built-in one that its namespace stands for, if it has
    /// one.
    #[cold]
    #[inline(never)]
    pub(super) fn include_built_in(&mut self, call: &Call, module: Option<&'static str>) -> R<()> {
        let name = self.v.text(call.sym);
        let known = match module {
            Some(module) => builtin_mixin(module, name).is_some(),
            None => self.vars.star_built_in(call.env, |m| builtin_mixin(m, name)).is_some(),
        };
        if !known {
            return error("Undefined mixin.");
        }
        let list = self.arg_list_of(&call.args)?;
        let mark = self.run.contents.len();
        let content = self.pass_content(call.content);
        self.run_built_in_mixin(name, list, content, call.span)?;
        self.run.contents.truncate(mark);
        Ok(())
    }

    /// Runs one of them with collected arguments.
    pub(super) fn run_built_in_mixin(&mut self, name: &str, mut list: ArgList, content: u32, at: Span) -> R<()> {
        let names: Vec<&str> = list.named.iter().map(|n| self.v.text(n.0)).collect();
        let (whole, misfit) = signatures::mixin_misfit(name, list.pos.len(), &names);
        let declaration = || {
            let text = format!("@mixin {whole} {{");
            let place = Place::Text { name: Some("sass:meta"), text, start: 7, end: 7 + whole.len() };
            Marks::with(at, "invocation", vec![(place, "declaration".to_owned())])
        };
        if content != NONE && name != "apply" {
            return error_at("Mixin doesn't accept a content block.", declaration());
        }
        if let Some(misfit) = misfit {
            return error_at(misfit.message, if misfit.declaration.is_some() { declaration() } else { Marks::at(at) });
        }
        if name == "apply" {
            let mixin = if list.pos.is_empty() {
                let at = list.named.iter().position(|n| self.v.text(n.0) == "mixin");
                list.named.remove(at.expect("it is given")).1
            } else {
                list.origins.remove(0);
                list.pos.remove(0)
            };
            let K::Mixin(mixin) = mixin.k() else {
                return error(format!("$mixin: {} is not a mixin reference.", self.v.show(mixin)));
            };
            return self.apply(mixin, list, content, at);
        }
        let of = |i: usize, name: &str| {
            let named = || list.named.iter().find(|n| self.v.text(n.0) == name).map(|n| n.1);
            list.pos.get(i).copied().or_else(named)
        };
        let module = if name == "css" {
            self.module_of(of(0, "module").unwrap_or(V::Null), None)?
        } else {
            let (url, with) = (of(0, "url").unwrap_or(V::Null), of(1, "with").unwrap_or(V::Null));
            self.load_named(url, with, "load-css", at)?
        };
        let Used::Module(module) = module else { return Ok(()) };
        if !self.run.prefix.is_empty() && !self.sheet.is_empty_module(module) {
            return unsupported("load-css() within nested declarations");
        }
        self.enter(at, Member::Meta(builtin_mixin_name(builtin_mixin("meta", name).expect("it is one"))))?;
        self.sheet.print_module(&mut self.v, module).map_err(|e| self.at_load(e))?;
        self.run.frames.pop();
        Ok(())
    }

    /// Loads the module that `caller`, a function or mixin of `sass:meta`, wants.
    fn load_named(&mut self, url: V, with: V, caller: &'static str, at: Span) -> R<Used> {
        let (_, url) = string(&self.v, url, "url")?;
        let configured = !with.is_unset();
        let mut values: Vec<Given> = Vec::new();
        if configured {
            let origin = if self.origins.on { self.origins.of_place(at) } else { NONE };
            for entry in the_map(&self.v, with, "with")?.entries() {
                let (_, key) = string(&self.v, entry.key, "with key")?;
                let sym = self.v.meta_name(entry.key, caller, &format!("meta.{caller}(..., $with: (%s: ...))"));
                self.pass_on(at);
                let name = self.v.text(key);
                let Some(sym) = sym else {
                    return error(format!("${name} was not declared with !default in the @used module."));
                };
                if values.iter().any(|given| given.sym == sym) {
                    return error(format!("The variable ${name} was configured twice."));
                }
                if name.starts_with(['-', '_']) && !values.iter().any(|given| self.v.text(given.sym).starts_with('-')) {
                    let text = format!(
                        "Configuring private variables (such as ${name}) is deprecated.\nThis will be an error in \
                         Dart Sass 2.0.0."
                    );
                    self.v.said.push((Some(Deprecation::WithPrivate), text));
                    self.pass_on(at);
                }
                let value = self.v.unslash(entry.value);
                values.push(Given { sym, value, at, origin });
            }
        }
        let text = self.v.text(url);
        if let Some(module) = text.strip_prefix("sass:").and_then(builtin_module) {
            if configured {
                return error(format!("Built-in module {text} can't be configured."));
            }
            return Ok(Used::BuiltIn(module));
        }
        let config = if configured { self.vars.configure(values, at) } else { Config::default() };
        self.enter(at, Member::Meta(caller))?;
        // The module knows nothing about where it is loaded.
        let from = self.files.sources.find(at.0).0;
        let prefix = std::mem::take(&mut self.run.prefix);
        let content = std::mem::replace(&mut self.run.content, NONE);
        let (module, left, _) = self.load(from, url, config, true)?;
        (self.run.prefix, self.run.content) = (prefix, content);
        self.run.frames.pop();
        match left.unused() {
            Some(sym) => error(format!("${} was not declared with !default in the @used module.", self.v.text(sym))),
            None => Ok(Used::Module(module)),
        }
    }
}
