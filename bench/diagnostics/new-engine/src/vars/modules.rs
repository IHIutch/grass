//! `@use` and `@forward`: which names of one module another can see, and the
//! values that `with` gives to variables.
//!
//! A module is a number that is part of the name of each of its slots, so a
//! reference to a member ends up as the slot itself and costs no more than a
//! global of the same file.
//!
//! What a file uses is its own, though, even if an `@import` makes the file a
//! part of another module. So namespaces belong to an environment. A module has
//! one, and so does every imported file that has `@use` or `@forward`.

use std::rc::Rc;

use super::{Member, Record, Vars};
use crate::values::sass_modules::{builtin_functions, builtin_mixins, builtin_variables};
use crate::values::*;

/// `ns.name` in an environment.
#[derive(Clone, Copy)]
pub struct NsRef {
    pub env: u32,
    pub ns: u32,
    pub sym: u32,
}

/// Set in the names of variables in `Forward::names`.
pub const VARIABLE: u32 = 1 << 31;

/// What a namespace stands for.
#[derive(Clone, Copy)]
pub enum Used {
    Module(u32),
    BuiltIn(&'static str),
}

/// What `@forward` passes on.
#[derive(Clone, Copy)]
pub struct Forward<'x> {
    /// Put before each name, or NONE.
    pub prefix: u32,
    pub names: &'x [u32],
    /// Only `names`.
    pub show: bool,
    /// All but `names`.
    pub hide: bool,
    pub at: Span,
}

/// The same with the module, for later.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Source {
    pub module: u32,
    /// `Module::shows` of that.
    pub shows: u64,
    pub prefix: u32,
    pub names: Vec<u32>,
    pub show: bool,
    pub hide: bool,
}

impl Source {
    fn rule(&self) -> Forward<'_> {
        Forward { prefix: self.prefix, names: &self.names, show: self.show, hide: self.hide, at: Span(0, 0) }
    }
}

impl Forward<'_> {
    /// The name that a member gets.
    fn renamed(&self, v: &mut Values, sym: u32) -> u32 {
        if self.prefix == NONE {
            return sym;
        }
        let name = format!("{}{}", v.text(self.prefix), v.text(sym));
        v.intern(&name)
    }

    fn passes(&self, member: Member, sym: u32) -> bool {
        let sym = if member == Member::Var { sym | VARIABLE } else { sym };
        let listed = self.names.contains(&sym);
        !(self.show && !listed || self.hide && listed)
    }
}

/// A value that `with` gives to a variable.
#[derive(Clone, Copy)]
pub struct Given {
    pub sym: u32,
    pub value: V,
    pub at: Span,
    /// Where the value was written, for `engine::origins`.
    pub origin: u32,
}

/// Values that `with` gives to the variables of a module.
#[derive(Default)]
pub struct Config {
    /// Which `with` it comes from. A module can load again with the same one.
    of: u32,
    /// The rule with that `with`, unless the module loads with one of its own.
    pub passed_from: Option<Span>,
    at: Option<Span>,
    /// It has the variables in sight of an `@import` for the `@forward`s of
    /// that file, and nobody minds if a module does not know them.
    implicit: bool,
    values: Vec<Given>,
}

impl Config {
    /// The first variable whose value was not used.
    pub fn unused(&self) -> Option<u32> {
        self.values.first().filter(|_| !self.implicit).map(|given| given.sym)
    }

    /// Fails if a value was not used.
    pub fn check_used(&self) -> R<()> {
        let message = "This variable was not declared with !default in the @used module.";
        match self.values.first().filter(|_| !self.implicit) {
            None => Ok(()),
            Some(given) => error_at(message, Marks::at(given.at)),
        }
    }
}

/// The configuration of a module that is about to be forwarded.
pub struct Passed {
    config: Config,
    /// Names there and in the configuration of the module that forwards.
    origin: Vec<(u32, u32)>,
    /// Variables that the `with` of the rule itself sets, and those of them
    /// that the module cannot leave to its own users.
    own: Vec<u32>,
    kept: Vec<u32>,
}

impl Passed {
    pub fn set(&mut self, given: Given) {
        match self.config.values.iter_mut().find(|c| c.sym == given.sym) {
            Some(c) => *c = given,
            None => self.config.values.push(given),
        }
    }

    pub fn take_config(&mut self) -> Config {
        std::mem::take(&mut self.config)
    }
}

pub(super) const UNKNOWN: u32 = NONE - 1;

/// A member that a file forwards, under the name that its users see.
#[derive(Clone, Copy)]
pub(super) struct Shown {
    pub(super) member: Member,
    pub(super) sym: u32,
    pub(super) slot: u32,
    /// Which of the `rules` it comes from.
    by: u32,
}

/// What the code of a module, or of a file that it imports, sees of others.
#[derive(Default)]
pub(super) struct Env {
    module: u32,
    /// Namespaces and the modules they stand for.
    pub(super) uses: Vec<(u32, Used)>,
    /// Modules used with `as *`, and the rules that do.
    pub(super) stars: Vec<(u32, Span)>,
    forwarded: Vec<Shown>,
    /// Their places by name.
    names: Table<(Member, u32), usize>,
    pub(super) sources: Vec<Source>,
    /// Whether one of these replaces a member that it forwards: see `Merged`.
    unsettled: bool,
    /// Whether files that it imports forward something.
    imports: bool,
    /// The places of its `@forward`s.
    rules: Vec<Span>,
    /// How many of `sources` are missing in `forwarded` because they are the
    /// same as in the `last` compile. See `leave_module`.
    waits: usize,
    last: Option<Box<Env>>,
    done: bool,
    /// Tells what `Vars::found` has for this environment. It is another one as
    /// soon as others may supply other members.
    stamp: u32,
}

impl Env {
    /// The slot of a member that it forwards.
    fn forwards(&self, member: Member, sym: u32) -> Option<u32> {
        self.names.get(&(member, sym)).map(|&at| self.forwarded[at].slot)
    }

    /// Forwards a member, in place of another one with the name.
    fn show(&mut self, shown: Shown) {
        let at = *self.names.entry((shown.member, shown.sym)).or_insert(self.forwarded.len());
        match self.forwarded.get_mut(at) {
            Some(old) => *old = shown,
            None => self.forwarded.push(shown),
        }
    }
}

#[derive(Default)]
pub(super) struct Module {
    /// String id of its path.
    path: u32,
    env: u32,
    /// Whether it is a built-in one, whose variables nobody can set.
    built_in: bool,
    /// `Config::of` when it loaded.
    config_of: u32,
    /// Whether it started to run, and whether it ended.
    loaded: bool,
    done: bool,
    /// See `note_shown`.
    pub(super) shows: u64,
    pub(super) hides: u64,
    /// Variables that `with` can set.
    configurable: Vec<u32>,
    /// Members that files it imports forward, which its own code sees too.
    imported: Vec<Shown>,
}

/// Namespaces, with the names of those that are built-in modules.
pub type Namespaces = Vec<(u32, Option<&'static str>)>;

/// The environment of the code that is running.
#[derive(Clone, Copy, Default)]
pub struct Current {
    /// Its namespaces and what else it sees of other modules.
    pub env: u32,
    /// Index in `nested`, or NONE.
    pub(super) nested: u32,
}

/// A module that waits while another one loads.
pub(super) struct Waiting {
    now: u32,
    config: Config,
    current: Current,
}

/// What an `@import` returns to.
pub struct Importing {
    config: Option<Config>,
    current: Current,
}

impl Vars {
    // ---- loading --------------------------------------------------------

    /// Before the first module runs again.
    pub(super) fn unload(&mut self) {
        self.all.iter_mut().for_each(|m| (m.loaded, m.done) = (false, false));
        (self.merged, self.config) = Default::default();
        self.hiding.clear();
        self.passed_on.clear();
        self.nested.clear();
        self.waiting.clear();
        (self.now, self.current) = (0, Current { env: 0, nested: NONE });
    }

    /// Runs the next module until `leave_module`. In all compiles that follow
    /// each other it has the same number.
    pub fn enter_module(&mut self, path: u32, config: Config) {
        let module = self.by_path.get(&path).copied().unwrap_or(self.all.len() as u32);
        if module as usize == self.all.len() {
            let env = self.new_env(module);
            self.all.push(Module { path, env, ..Module::default() });
            self.by_path.insert(path, module);
        }
        let m = &mut self.all[module as usize];
        (m.config_of, m.loaded) = (config.of, true);
        m.imported.clear();
        let env = m.env;
        self.clear_env(env);
        self.waiting.push(Waiting {
            now: std::mem::replace(&mut self.now, module),
            config: std::mem::replace(&mut self.config, config),
            current: std::mem::replace(&mut self.current, Current { env, nested: NONE }),
        });
    }

    /// Makes an environment for code of `module`, such as a file it imports.
    pub fn new_env(&mut self, module: u32) -> u32 {
        self.imports_with_modules |= (module as usize) < self.all.len();
        self.stamps += 1;
        store(&mut self.envs, Env { module, stamp: self.stamps, ..Env::default() })
    }

    /// Forgets what its code saw of others.
    fn clear_env(&mut self, env: u32) {
        self.stamps += 1;
        let env = &mut self.envs[env as usize];
        let new = Env { module: env.module, stamp: self.stamps, last: env.last.take(), ..Env::default() };
        let old = std::mem::replace(env, new);
        if old.done && !old.unsettled && !old.imports {
            env.last = Some(Box::new(old));
        }
    }

    pub fn module_of(&self, env: u32) -> u32 {
        self.envs[env as usize].module
    }

    pub fn path_of(&self, module: u32) -> u32 {
        self.all[module as usize].path
    }

    /// The code that runs next belongs to a callable that was written in this
    /// environment. Returns the `current` to go back to when it ends.
    pub fn go_to(&mut self, env: u32) -> Current {
        let before = self.current;
        self.current = Current { env, nested: NONE };
        before
    }

    /// Checks that a function or mixin that is defined here would find the same
    /// later.
    pub fn capture(&self) -> R<()> {
        if self.current.nested == NONE {
            Ok(())
        } else {
            unsupported("a callable in a block that imports a file with @forward")
        }
    }

    /// Ends the running module. Returns the configuration that nothing used.
    pub fn leave_module(&mut self, v: &mut Values) -> Config {
        // These did not clash the last time.
        let _ = self.show_waiting(v, true);
        let env = &mut self.envs[self.current.env as usize];
        env.done = true;
        if env.unsettled {
            self.settle(v);
        }
        let has_members = !self.slots.members_of(self.now).is_empty();
        let forwarded = self.envs[self.current.env as usize].forwarded.iter();
        for &Shown { member, sym, slot: other, .. } in forwarded.filter(|f| has_members && f.member == Member::Var) {
            let own =
                self.slots.known(self.now, member, sym).filter(|&own| self.slots.defined(member, own) && own != other);
            self.hiding.extend(own.map(|own| (own, other)));
        }
        if self.recorder.on {
            self.note_shown();
            self.all[self.now as usize].done = true;
        }
        let waiting = self.waiting.pop().expect("a module waits");
        (self.now, self.current) = (waiting.now, waiting.current);
        std::mem::replace(&mut self.config, waiting.config)
    }

    /// The module of a path, if it was loaded before. That is an error if
    /// `config` asks for something else.
    pub fn loaded(&self, path: u32, config: &Config) -> R<Option<u32>> {
        let Some(&at) = self.by_path.get(&path) else { return Ok(None) };
        let m = &self.all[at as usize];
        if !m.loaded {
            return Ok(None);
        }
        let clash = |c: &Given| self.is_configurable(at, c.sym);
        if !config.implicit && config.of != m.config_of && config.values.iter().any(clash) {
            return error("This module was already loaded, so it can't be configured using \"with\".");
        }
        Ok(Some(at))
    }

    /// Lets the running module use another one; `ns` is NONE for `as *`.
    pub fn use_module(&mut self, v: &Values, ns: u32, module: u32, at: Span) -> R<()> {
        self.check_settled(module)?;
        let env = self.current.env as usize;
        if ns != NONE {
            self.envs[env].uses.push((ns, Used::Module(module)));
            return Ok(());
        }
        match self.envs[env].stars.iter_mut().find(|s| s.0 == module) {
            Some(star) => star.1 = at,
            None => self.envs[env].stars.push((module, at)),
        }
        self.any_stars = true;
        self.results.impure();
        let hides = self.all[module as usize].hides;
        if hides != 0 {
            self.links.hides = mix(mix(self.links.hides, env as u64), hides);
        }
        if self.imports_with_modules {
            self.forget_results();
        }
        // Else no function of this file exists yet, as `@use` comes first.
        self.forget_found(self.envs[env].module);
        let both = |&(sym, own): &(u32, u32)| {
            self.slots.defined(Member::Var, own) && self.exported(v, module, Member::Var, sym).is_some()
        };
        self.slots.variables_of(self.now).find(both).map_or(Ok(()), |(sym, _)| {
            let name = v.text(sym);
            error(format!("This module and the new module both define a variable named \"${name}\"."))
        })
    }

    /// Others may supply other members to this module now.
    fn forget_found(&mut self, module: u32) {
        // Only files that modules import have environments of their own.
        let own = self.all[module as usize].env as usize;
        let all = if self.imports_with_modules { 0..self.envs.len() } else { own..own + 1 };
        for env in self.envs[all].iter_mut().filter(|env| env.module == module) {
            self.stamps += 1;
            env.stamp = self.stamps;
        }
    }

    /// Lets the running code use a built-in one with a namespace.
    pub fn use_built_in(&mut self, ns: u32, name: &'static str) {
        self.envs[self.current.env as usize].uses.push((ns, Used::BuiltIn(name)));
    }

    /// Makes the running module the built-in one of this name.
    pub fn fill_built_in(&mut self, v: &mut Values, name: &str) {
        let module = self.now;
        self.all[module as usize].built_in = true;
        for &(name, value) in builtin_variables(name) {
            let slot = self.slots.of(module, Member::Var, v.intern_static(name));
            self.slots.set(slot, V::Num(0, value));
        }
        let functions = builtin_functions(name).map(|f| (Member::Function, f));
        for (member, (name, id)) in functions.chain(builtin_mixins(name).map(|m| (Member::Mixin, m))) {
            let slot = self.slots.of(module, member, v.intern_static(name));
            self.slots.define(member, slot, id);
        }
    }

    /// The namespaces of an environment, with the names of built-in modules.
    pub fn uses_of(&self, env: u32) -> Namespaces {
        let named = self.envs[env as usize].uses.iter().map(|&(ns, used)| match used {
            Used::Module(_) => (ns, None),
            Used::BuiltIn(name) => (ns, Some(name)),
        });
        named.collect()
    }

    // ---- imports of files that use modules ------------------------------

    /// Starts to run such a file, which has the environment `env`.
    pub fn start_import(&mut self, env: u32, config: Option<Config>) -> Importing {
        self.clear_env(env);
        let nested = self.current.nested;
        Importing {
            config: config.map(|config| std::mem::replace(&mut self.config, config)),
            current: std::mem::replace(&mut self.current, Current { env, nested }),
        }
    }

    /// Ends it, and brings what it forwards in sight of the running code. For
    /// an `@import` in a block that returns their names, and what to give to
    /// `drop_forwards` when the block ends.
    pub fn end_import(
        &mut self,
        v: &mut Values,
        env: u32,
        before: Importing,
        in_block: bool,
    ) -> Option<(usize, Vec<(Member, u32)>)> {
        self.current = before.current;
        if let Some(config) = before.config {
            self.config = config;
        }
        if self.envs[env as usize].rules.is_empty() {
            return None;
        }
        self.results.impure();
        self.forget_results();
        self.any_stars = true;
        if in_block {
            return Some(self.nest_forwards(env));
        }
        // These did not clash the last time.
        let _ = self.show_waiting(v, false);
        self.import_forwards(env);
        None
    }

    /// The configuration for a file with `@forward`: all variables in sight,
    /// where `locals` come first.
    pub fn implicit_config(&mut self, mut locals: Vec<Given>) -> R<Config> {
        let module = self.now;
        let given = |sym, slot| {
            let (value, origin) = (self.slots.value(slot), self.slots.origin(slot));
            Given { sym, value, at: Span(0, 0), origin }
        };
        let mut others = Vec::new();
        if let Some(list) = self.nested.get(self.current.nested as usize) {
            others
                .extend(list.iter().rev().flatten().filter(|m| m.member == Member::Var).map(|m| given(m.sym, m.slot)));
            if others.iter().any(|o: &Given| locals.iter().any(|l| l.sym == o.sym)) {
                return unsupported("a variable of a block that also imported one of that name");
            }
        }
        let own = self.slots.variables_of(module);
        others.extend(own.map(|(sym, slot)| given(sym, slot)));
        others.extend(
            self.all[module as usize]
                .imported
                .iter()
                .rev()
                .filter(|m| m.member == Member::Var)
                .map(|m| given(m.sym, m.slot)),
        );
        for other in others.into_iter().filter(|o| !o.value.is_undef()) {
            if !locals.iter().any(|l| l.sym == other.sym) {
                locals.push(other);
            }
        }
        self.configs += 1;
        Ok(Config { of: self.configs, passed_from: None, at: None, implicit: true, values: locals })
    }

    /// Brings what the file with the environment `from` forwards in sight of
    /// the running code, which imported it at the top level of a file.
    fn import_forwards(&mut self, from: u32) {
        let from = &mut self.envs[from as usize];
        let (forwarded, rules) = (std::mem::take(&mut from.forwarded), std::mem::take(&mut from.rules));
        let (sources, unsettled) = (std::mem::take(&mut from.sources), from.unsettled);
        let to = &mut self.envs[self.current.env as usize];
        let (module, first) = (to.module, to.rules.len() as u32);
        to.sources.extend(sources);
        to.rules.extend(rules);
        to.imports = true;
        to.unsettled |= unsettled;
        self.links.imports(&forwarded);
        for shown in forwarded {
            // It hides the one that was there.
            to.show(Shown { by: first + shown.by, ..shown });
            let Shown { member, sym, slot, .. } = shown;
            self.slots.import(module, member, sym, slot);
            self.all[module as usize].imported.push(shown);
            if let Some(own) = self.slots.known(module, member, sym).filter(|&own| self.slots.defined(member, own)) {
                self.slots.remove(member, own);
            }
        }
        self.forget_found(module);
    }

    /// The same for an `@import` in a block. Returns how many entries the list
    /// had, and the members.
    fn nest_forwards(&mut self, from: u32) -> (usize, Vec<(Member, u32)>) {
        if self.current.nested == NONE {
            self.current.nested = self.nested.len() as u32;
            self.nested.push(Vec::new());
        }
        let from = &mut self.envs[from as usize];
        let list = &mut self.nested[self.current.nested as usize];
        let before = list.len();
        list.resize(before + std::mem::take(&mut from.rules).len(), Vec::new());
        let forwarded = std::mem::take(&mut from.forwarded);
        forwarded.iter().for_each(|shown| list[before + shown.by as usize].push(*shown));
        (before, forwarded.iter().map(|m| (m.member, m.sym)).collect())
    }

    /// A block ends in which the list had this many entries before the first
    /// such `@import`.
    pub fn drop_forwards(&mut self, before: usize) {
        if let Some(list) = self.nested.get_mut(self.current.nested as usize) {
            list.truncate(before);
        }
    }

    /// The slot that the closest such block has for a member.
    pub fn in_blocks(&self, member: Member, sym: u32) -> Option<u32> {
        let list = self.nested.get(self.current.nested as usize)?;
        list.iter().rev().flatten().find(|m| (m.member, m.sym) == (member, sym)).map(|m| m.slot)
    }

    // ---- configuration --------------------------------------------------

    /// The values of the `with` in the rule at `at`.
    pub fn configure(&mut self, values: Vec<Given>, at: Span) -> Config {
        self.configs += 1;
        Config { of: self.configs, passed_from: None, at: Some(at), implicit: false, values }
    }

    /// Whether a statement that made this record would get the same from a
    /// `with` now.
    pub(super) fn gives_same(&self, v: &Values, record: &Record) -> bool {
        let values = &self.config.values;
        let looked =
            |slot: u32| record.notes.iter().any(|n| n.what == slot) || record.writes.iter().any(|w| w.0 == slot);
        let same = |a: &Given, b: &Given| (a.sym, a.origin) == (b.sym, b.origin) && v.identical(a.value, b.value);
        record.taken.iter().all(|taken| values.iter().any(|given| same(given, taken)))
            && values
                .iter()
                .filter(|given| !record.taken.iter().any(|taken| taken.sym == given.sym))
                .all(|given| self.slots.known(self.now, Member::Var, given.sym).is_none_or(|slot| !looked(slot)))
    }

    /// Takes what it took.
    pub(super) fn take_again(&mut self, taken: &[Given]) {
        self.config.values.retain(|given| !taken.iter().any(|taken| taken.sym == given.sym));
    }

    pub(super) fn has_config(&self) -> bool {
        !self.config.values.is_empty()
    }

    pub fn allow_config(&mut self, module: u32, sym: u32) {
        self.all[module as usize].configurable.push(sym);
    }

    fn is_configurable(&self, module: u32, sym: u32) -> bool {
        self.all[module as usize].configurable.contains(&sym)
            || self.forwarded(module).forwards(Member::Var, sym).is_some_and(|slot| {
                let (owner, name) = self.slots.variable_name(slot);
                self.all[owner as usize].configurable.contains(&name)
            })
    }

    /// The value `with` gives to a variable that is about to get its default,
    /// and its origin.
    pub fn take_configured(&mut self, slot: u32) -> Option<(V, u32)> {
        let sym = self.slots.variable_name(slot).1;
        let at = self.config.values.iter().position(|c| c.sym == sym)?;
        let given = self.config.values.remove(at);
        if self.recorder.on {
            self.recorder.record.taken.push(given);
        }
        let Given { value, origin, .. } = given;
        (!matches!(value.k(), K::Null)).then_some((value, origin))
    }

    /// Whether the configuration has a value for the variable.
    pub fn is_configured(&self, slot: u32) -> bool {
        let sym = self.slots.variable_name(slot).1;
        self.config.values.iter().any(|c| c.sym == sym && !matches!(c.value.k(), K::Null))
    }

    // ---- forwarding -----------------------------------------------------

    /// Our own configuration as the module forwarded by `rule` names its
    /// variables.
    pub fn pass_config(&self, v: &mut Values, rule: Forward) -> Passed {
        let Config { of, at, implicit, .. } = self.config;
        let config = Config { of, passed_from: at, at, implicit, values: Vec::new() };
        let mut passed = Passed { config, origin: Vec::new(), own: Vec::new(), kept: Vec::new() };
        for given in &self.config.values {
            let sym = given.sym;
            let inner = match rule.prefix {
                NONE => sym,
                prefix => match v.text(sym).strip_prefix(v.text(prefix)) {
                    Some(rest) => v.intern(rest),
                    None => continue,
                },
            };
            // Dart Sass looks for the names without the prefix here.
            if !rule.passes(Member::Var, inner) {
                continue;
            }
            passed.config.values.push(Given { sym: inner, ..*given });
            passed.origin.push((inner, sym));
        }
        passed
    }

    /// Whether the rule itself has to give a value to a variable it lists in
    /// `with`, where `default` leaves it to our users.
    pub fn needs_value(&mut self, passed: &mut Passed, sym: u32, default: bool, at: Span) -> bool {
        if passed.own.is_empty() {
            self.configs += 1;
            passed.config.of = self.configs;
            passed.config.passed_from = None;
            passed.config.at = Some(at);
        }
        passed.own.push(sym);
        if !default {
            passed.kept.push(sym);
            return true;
        }
        let Some(&Given { value, .. }) = passed.config.values.iter().find(|c| c.sym == sym) else { return true };
        // Taken over by this rule, so used up either way.
        let outer = passed.origin.iter().find(|o| o.0 == sym).unwrap().1;
        self.config.values.retain(|c| c.sym != outer);
        passed.origin.retain(|o| o.0 != sym);
        matches!(value.k(), K::Null)
    }

    /// Makes the running module forward `module`, which left `left` of what
    /// it was passed.
    pub fn forward(&mut self, v: &mut Values, rule: Forward, module: u32, passed: &Passed, mut left: Config) -> R<()> {
        self.forward_members(v, rule, module)?;
        // Our own configuration loses what the module used of it.
        for &(inner, sym) in &passed.origin {
            if !left.values.iter().any(|l| l.sym == inner) && !passed.kept.contains(&inner) {
                self.config.values.retain(|c| c.sym != sym);
            }
        }
        left.values.retain(|l| passed.own.contains(&l.sym));
        left.check_used()
    }

    fn forward_members(&mut self, v: &mut Values, rule: Forward, module: u32) -> R<()> {
        self.check_settled(module)?;
        let unsettled = self.forwarded(module).unsettled || self.replaces(v, module);
        let env = self.current.env as usize;
        let to = &mut self.envs[env];
        to.rules.push(rule.at);
        to.unsettled |= unsettled;
        let (Forward { prefix, names, show, hide, .. }, shows) = (rule, self.all[module as usize].shows);
        let source = Source { module, shows, prefix, names: names.to_vec(), show, hide };
        let number = to.sources.len();
        let same = to.waits == number && to.last.as_ref().is_some_and(|last| last.sources.get(number) == Some(&source));
        to.sources.push(source);
        if same {
            to.waits += 1;
            return Ok(());
        }
        self.show_waiting(v, false)?;
        self.show_members(v, number)
    }

    /// Does what waits. If this is the `end` of the module and all is the same,
    /// the members are too.
    fn show_waiting(&mut self, v: &mut Values, end: bool) -> R<()> {
        let env = &mut self.envs[self.current.env as usize];
        let (count, last) = (std::mem::take(&mut env.waits), env.last.take());
        match last.filter(|last| end && count > 0 && last.sources.len() == count) {
            Some(last) => (env.forwarded, env.names) = (last.forwarded, last.names),
            None => (0..count).try_for_each(|number| self.show_members(v, number))?,
        }
        Ok(())
    }

    /// Forwards the members of a module.
    fn show_members(&mut self, v: &mut Values, number: usize) -> R<()> {
        let (env, by) = (self.current.env as usize, number as u32);
        let to = &mut self.envs[env];
        let source = std::mem::take(&mut to.sources[number]);
        let done = self.show_all(v, env, by, source.rule(), source.module);
        self.envs[env].sources[number] = source;
        done
    }

    fn show_all(&mut self, v: &mut Values, env: usize, by: u32, rule: Forward, module: u32) -> R<()> {
        let (to, Forward { prefix, show, hide, .. }) = (&mut self.envs[env], rule);
        if prefix == NONE && !show && !hide && to.forwarded.is_empty() && self.slots.members_of(module).is_empty() {
            // The same names again, which is common for a file that only has
            // `@forward`s, so there is no need to look at each.
            let from = self.forwarded(module);
            let (forwarded, names) = (from.forwarded.iter().map(|f| Shown { by, ..*f }).collect(), from.names.clone());
            (self.envs[env].forwarded, self.envs[env].names) = (forwarded, names);
            return Ok(());
        }
        let mut clash = None;
        let exports = self.exports(v, module);
        self.envs[env].names.reserve(exports.len());
        for (member, inner, slot) in exports {
            let sym = rule.renamed(v, inner);
            if !rule.passes(member, sym) {
                continue;
            }
            match self.envs[env].names.get(&(member, sym)) {
                None => self.envs[env].show(Shown { member, sym, slot, by }),
                Some(&at) => {
                    let old = self.envs[env].forwarded[at];
                    if old.slot != slot && self.identity(member, old.slot) != self.identity(member, slot) {
                        let new = (old.by, member as u8, at);
                        clash = Some(clash.map_or(new, |first| new.min(first)));
                    }
                }
            }
        }
        let Some((by, _, at)) = clash else { return Ok(()) };
        let env = &self.envs[env];
        let Shown { member, sym, .. } = env.forwarded[at];
        let dollar = if member == Member::Var { "$" } else { "" };
        error_with(
            format!("Two forwarded modules both define a {} named {dollar}{}.", member.name(), v.text(sym)),
            "new @forward",
            vec![(Place::Source(env.rules[by as usize]), "original @forward".to_owned())],
        )
    }

    /// The environment with the names that a module forwards.
    fn forwarded(&self, module: u32) -> &Env {
        &self.envs[self.all[module as usize].env as usize]
    }

    /// Every member that users of a module see. A `@forward` can give a name
    /// that looks private, which it is not.
    fn exports(&self, v: &Values, module: u32) -> Vec<(Member, u32, u32)> {
        let members = self.slots.members_of(module);
        let own = members.iter().filter(|m| self.slots.defined(m.0, m.2) && !is_private(v, m.1));
        // Its own members come first.
        let forwarded = self.forwarded(module).forwarded.iter().map(|m| (m.member, m.sym, m.slot));
        let forwarded = forwarded.filter(|m| members.is_empty() || self.own(v, module, m.0, m.1).is_none());
        own.copied().chain(forwarded).collect()
    }

    /// The slot of one member that users of a module see.
    pub fn exported(&self, v: &Values, module: u32, member: Member, sym: u32) -> Option<u32> {
        self.own(v, module, member, sym).or_else(|| self.forwarded(module).forwards(member, sym))
    }

    /// The same for what it defines itself.
    fn own(&self, v: &Values, module: u32, member: Member, sym: u32) -> Option<u32> {
        self.slots.known(module, member, sym).filter(|&s| self.slots.defined(member, s) && !is_private(v, sym))
    }

    // ---- references -----------------------------------------------------

    /// The slot that `ns.name` stands for.
    pub fn named(&self, v: &Values, r: NsRef, member: Member) -> R<u32> {
        // The parser knows the members of built-in modules.
        if let Used::Module(module) = self.used_as(v, r.env, r.ns)? {
            if let Some(slot) = self.exported(v, module, member, r.sym) {
                return Ok(slot);
            }
        }
        error(match member {
            Member::Var => "Undefined variable.",
            Member::Function => "Undefined function.",
            Member::Mixin => "Undefined mixin.",
        })
    }

    /// The slot that an assignment to `ns.name` sets. A module passes it on
    /// to the module it forwards the name from, even if it has such a variable
    /// itself.
    pub fn named_assigned(&self, v: &Values, r: NsRef) -> R<u32> {
        let Used::Module(module) = self.used_as(v, r.env, r.ns)? else {
            // The parser knows those that it has.
            return error("Undefined variable.");
        };
        let slot = self.named(v, r, Member::Var)?;
        self.settable(self.forwarded(module).forwards(Member::Var, r.sym).unwrap_or(slot))
    }

    /// The slot that an assignment to the variable of another module sets.
    pub fn settable(&self, slot: u32) -> R<u32> {
        let slot = self.hidden(slot);
        if self.all[self.slots.variable_name(slot).0 as usize].built_in {
            return error("Cannot modify built-in variable.");
        }
        Ok(slot)
    }

    /// What `ns` stands for in an environment.
    pub fn used_as(&self, v: &Values, env: u32, ns: u32) -> R<Used> {
        match self.envs[env as usize].uses.iter().find(|u| u.0 == ns) {
            Some(u) => Ok(u.1),
            None => error(format!("There is no module with namespace \"{}\".", v.text(ns))),
        }
    }

    /// What `star` found for the running code, NONE for nothing, or UNKNOWN.
    #[inline(always)]
    fn found_before(&self, member: Member, slot: u32) -> u32 {
        match self.found[member as usize].get(slot as usize) {
            Some(&(stamp, found)) if stamp == self.envs[self.current.env as usize].stamp => found,
            _ => UNKNOWN,
        }
    }

    /// The same for `star` as a whole, which looks in blocks first.
    #[inline(always)]
    pub(super) fn quick_star(&self, member: Member, slot: u32) -> u32 {
        if self.current.nested == NONE { self.found_before(member, slot) } else { UNKNOWN }
    }

    /// The slot that another module supplies for a name that the running code
    /// can use without a namespace, but which its own module does not define.
    #[cold]
    pub fn star(&mut self, v: &Values, member: Member, sym: u32, slot: u32) -> R<Option<u32>> {
        if let Some(found) = self.in_blocks(member, sym) {
            return Ok(Some(found));
        }
        let env = self.current.env as usize;
        let known = self.found_before(member, slot);
        if known != UNKNOWN {
            return Ok(Some(known).filter(|&s| s != NONE));
        }
        let found = self.look(v, env as u32, member, sym)?;
        if found != NONE && self.recorder.on {
            self.links.star(env as u32, member, slot, self.star_and_set(member, found));
        }
        // A variable may still come to exist.
        if found != NONE || member != Member::Var {
            let table = &mut self.found[member as usize];
            if table.len() <= slot as usize {
                table.resize(slot as usize * 2 + 64, (0, UNKNOWN));
            }
            table[slot as usize] = (self.envs[env].stamp, found);
        }
        Ok(Some(found).filter(|&s| s != NONE))
    }

    /// What others supply to an environment under a name, or NONE.
    pub(super) fn look(&self, v: &Values, env: u32, member: Member, sym: u32) -> R<u32> {
        let Env { module, stars, .. } = &self.envs[env as usize];
        let mut found = NONE;
        if let Some(imported) = self.slots.imported(*module, member, sym).filter(|&s| self.slots.defined(member, s)) {
            found = imported;
        } else {
            for &(star, _) in stars {
                if let Some(s) = self.exported(v, star, member, sym) {
                    if found != NONE && self.identity(member, found) == self.identity(member, s) {
                        continue;
                    }
                    if found != NONE {
                        let kind = member.name();
                        let has = |s: &&(u32, Span)| self.exported(v, s.0, member, sym).is_some();
                        let others = stars.iter().filter(has);
                        let others = others.map(|s| (Place::Source(s.1), format!("includes {kind}"))).collect();
                        let message = format!("This {kind} is available from multiple global modules.");
                        return error_with(message, member.used(), others);
                    }
                    found = s;
                }
            }
        }
        Ok(found)
    }

    /// Whether the module that has a variable ended.
    pub(super) fn is_done(&self, slot: u32) -> bool {
        self.all[self.slots.variable_name(slot).0 as usize].done
    }

    /// `star` for a variable known only by its own slot.
    #[cold]
    pub(super) fn star_slot(&mut self, v: &Values, slot: u32) -> R<Option<u32>> {
        let (_, sym) = self.slots.variable_name(slot);
        self.star(v, Member::Var, sym, slot)
    }

    /// The slot that an assignment sets for a variable that the module itself
    /// does not have.
    pub fn star_assigned(&mut self, v: &Values, slot: u32) -> R<u32> {
        let Some(found) = self.star_slot(v, slot)? else { return Ok(slot) };
        if self.in_blocks(Member::Var, self.slots.variable_name(slot).1).is_some() {
            // Dart Sass now remembers that the name is global.
            return unsupported("!global with a variable that a file forwards in a block");
        }
        // Nobody notes this list.
        self.recorder.record.vague = true;
        let passed = (slot, self.current.env);
        if !self.passed_on.contains(&passed) {
            self.passed_on.push(passed);
        }
        self.settable(found)
    }

    /// Whether flow control sets this global variable. If not, it makes a local
    /// one.
    pub fn is_global(&mut self, v: &Values, slot: u32) -> R<bool> {
        let passed_on = self.passed_on.contains(&(slot, self.current.env));
        if self.recorder.on && self.holder(v, slot) != slot {
            // It is global only after a certain assignment.
            self.recorder.record.vague = true;
        }
        if passed_on && self.forgets.contains(&self.slots.variable_name(slot)) {
            return unsupported("an assignment in flow control after one to a variable of another module");
        }
        Ok(passed_on || !self.read(slot).is_undef())
    }

    /// The variable that one of another module hides, or itself.
    pub(super) fn hidden(&self, slot: u32) -> u32 {
        std::iter::successors(Some(slot), |&slot| self.hides(slot)).last().unwrap_or(slot)
    }

    /// What tells the same member that comes from two places from another one.
    /// Dart Sass only looks at the module of a variable.
    fn identity(&self, member: Member, slot: u32) -> u32 {
        if member == Member::Var { self.slots.variable_name(self.hidden(slot)).0 } else { slot }
    }

    fn hides(&self, slot: u32) -> Option<u32> {
        self.hiding.iter().find(|h| h.0 == slot).map(|h| h.1)
    }
}

fn is_private(v: &Values, sym: u32) -> bool {
    v.text(sym).starts_with('-')
}

/// Which member stands for a name that a file defines and also forwards from
/// another one. The file itself and its users see its own, but whoever forwards
/// the file in turn may see the other one, or the first one again a level
/// further up. It depends on the order in which Dart Sass merges its maps, so
/// this does the same. It only matters above such a file.
#[derive(Default)]
pub(super) struct Merged {
    /// The members of one kind that a module shows.
    views: Vec<((u32, Member), Rc<View>)>,
    /// Maps that are not merged from others: names and self.slots.
    maps: Vec<Vec<(u32, u32)>>,
}

struct View {
    /// Name, the map that supplies it, and the slot.
    all: Vec<(u32, u32, u32)>,
}

impl Merged {
    /// The view of a map that is not merged.
    fn plain(&mut self, names: Vec<(u32, u32)>) -> View {
        let map = self.maps.len() as u32;
        let all = names.iter().map(|&(sym, slot)| (sym, map, slot)).collect();
        self.maps.push(names);
        View { all }
    }

    /// Dart Sass takes a merged view apart: it adds the whole map behind each
    /// name, in the order of the names.
    fn merge(&self, views: &[Rc<View>]) -> View {
        let mut all: Vec<(u32, u32, u32)> = Vec::new();
        let mut places = Table::default();
        for view in views {
            let mut last = NONE;
            for &(_, map, _) in &view.all {
                if map == last {
                    continue;
                }
                last = map;
                for &(sym, slot) in &self.maps[map as usize] {
                    let at = *places.entry(sym).or_insert(all.len());
                    match all.get_mut(at) {
                        Some(old) => *old = (sym, map, slot),
                        None => all.push((sym, map, slot)),
                    }
                }
            }
        }
        View { all }
    }
}

impl Vars {
    fn view(&mut self, v: &mut Values, module: u32, member: Member) -> Rc<View> {
        if let Some((_, view)) = self.merged.views.iter().find(|m| m.0 == (module, member)) {
            return view.clone();
        }
        let sources = self.forwarded(module).sources.clone();
        let mut views = Vec::new();
        for source in &sources {
            let mut view = self.view(v, source.module, member);
            let rule = source.rule();
            if rule.prefix != NONE || rule.show || rule.hide {
                let names = view.all.iter().map(|&(sym, _, slot)| (rule.renamed(v, sym), slot));
                let names = names.filter(|&(sym, _)| rule.passes(member, sym)).collect();
                view = Rc::new(self.merged.plain(names));
            }
            views.push(view);
        }
        let mut own = self.slots.in_order(module, member);
        own.retain(|m| !is_private(v, m.0));
        views.push(Rc::new(self.merged.plain(own)));
        let view = Rc::new(self.merged.merge(&views));
        self.merged.views.push(((module, member), view.clone()));
        view
    }

    /// The names of the members that users of a module see, in the order of Dart
    /// Sass, with the value of each variable and a reference to anything else.
    pub fn members(&mut self, v: &mut Values, module: u32, member: Member) -> Vec<(u32, V)> {
        // A module may have got new variables since the last time.
        self.merged = Merged::default();
        let view = self.view(v, module, member);
        let value = |slot| match member {
            Member::Var => self.slots.value(slot),
            Member::Function => V::Func(self.slots.callable(member, slot)),
            Member::Mixin => V::Mixin(self.slots.callable(member, slot)),
        };
        view.all.iter().map(|&(sym, _, slot)| (sym, value(slot))).collect()
    }

    /// Whether a module replaces a member that it forwards.
    fn replaces(&self, v: &Values, module: u32) -> bool {
        let forwarded = self.forwarded(module);
        let mut own = self.slots.members_of(module).iter();
        own.any(|m| forwarded.forwards(m.0, m.1).is_some() && self.own(v, module, m.0, m.1).is_some())
    }

    /// Settles which members a module that ends forwards.
    fn settle(&mut self, v: &mut Values) {
        let module = self.now;
        for member in [Member::Var, Member::Function, Member::Mixin] {
            let view = self.view(v, module, member);
            for &(sym, _, slot) in &view.all {
                if self.own(v, module, member, sym).is_some() {
                    continue;
                }
                let env = &mut self.envs[self.current.env as usize];
                let at = env.names[&(member, sym)];
                env.forwarded[at].slot = slot;
            }
        }
    }

    fn check_settled(&self, module: u32) -> R<()> {
        let env = self.forwarded(module);
        if env.unsettled && env.imports {
            return unsupported("a file that forwards by importing, above one that replaces what it forwards");
        }
        Ok(())
    }
}
