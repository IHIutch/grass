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

use super::slots::{Member, Names, Slots};
use crate::values::sass_modules::builtin_variables;
use crate::values::*;

/// Name lookups of what a module got from the `@forward`s of files that it
/// imports use this id space.
const IMPORTED: u32 = 1 << 27;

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
#[derive(Clone)]
struct Source {
    module: u32,
    prefix: u32,
    names: Vec<u32>,
    show: bool,
    hide: bool,
}

impl Source {
    fn rule(&self) -> Forward<'_> {
        Forward { prefix: self.prefix, names: &self.names, show: self.show, hide: self.hide, at: Span(0, 0) }
    }

    /// Something else takes the place of a member.
    fn loses(&mut self, member: Member, sym: u32) {
        let sym = if member == Member::Var { sym | VARIABLE } else { sym };
        if self.show {
            self.names.retain(|&name| name != sym);
        } else {
            self.hide = true;
            self.names.push(sym);
        }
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
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The first variable whose value was not used.
    pub fn unused(&self) -> Option<u32> {
        self.values.first().filter(|_| !self.implicit).map(|given| given.sym)
    }

    /// Fails if a value was not used.
    pub fn check_used(&self) -> R<()> {
        let message = "This variable was not declared with !default in the @used module.";
        match self.values.first().filter(|_| !self.implicit) {
            None => Ok(()),
            // An implicit one, which has no place.
            Some(given) if given.at == Span(0, 0) => error(message),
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
    /// Dart Sass will not notice if none is left.
    limited: bool,
}

impl Passed {
    pub fn set(&mut self, given: Given) {
        match self.config.values.iter_mut().find(|c| c.sym == given.sym) {
            Some(c) => *c = given,
            None => self.config.values.push(given),
        }
    }

    pub fn take_config(&mut self) -> Config {
        let mut config = std::mem::take(&mut self.config);
        config.implicit &= !self.origin.is_empty() || self.limited;
        // An empty one still counts as the one it comes from.
        config
    }
}

/// What the code of a module, or of a file that it imports, sees of others.
#[derive(Default)]
struct Env {
    module: u32,
    /// Namespaces and the modules they stand for.
    uses: Vec<(u32, Used)>,
    /// Modules used with `as *`, and the rules that do.
    stars: Vec<(u32, Span)>,
    star_built_ins: Vec<&'static str>,
    /// Members it forwards, under the names its users see, and which of the
    /// `rules` they come from. These are the places of the `@forward`s.
    forwarded: Vec<(Member, u32, u32)>,
    /// The same by name.
    names: Names,
    forwarded_by: Vec<u32>,
    sources: Vec<Source>,
    /// Whether one of these replaces a member that it forwards: see `Merged`.
    unsettled: bool,
    /// Whether files that it imports forward something.
    imports: bool,
    rules: Vec<Span>,
    /// Where two modules forward the same member with values of their own, the
    /// last one counts, but the first one if this is a file that is imported.
    first: Vec<(Member, u32, u32)>,
    /// Per own slot and kind of member: the slot that others supply, or NONE.
    /// It only counts if it was found in this `age`.
    found: [Vec<(u32, u32)>; 3],
}

impl Env {
    #[allow(clippy::type_complexity)]
    fn take_forwarded(&mut self) -> (Vec<(Member, u32, u32)>, Vec<u32>, Vec<Span>) {
        use std::mem::take;
        (take(&mut self.forwarded), take(&mut self.forwarded_by), take(&mut self.rules))
    }
}

#[derive(Default)]
struct Module {
    /// String id of its path.
    path: u32,
    env: u32,
    loading: bool,
    /// `Config::of` when it loaded.
    config_of: u32,
    /// Variables that `with` can set.
    configurable: Vec<u32>,
    /// Members that files it imports forward, which its own code sees too.
    imported: Vec<(Member, u32, u32)>,
}

/// Namespaces, with the names of those that are built-in modules.
pub type Namespaces = Vec<(u32, Option<&'static str>)>;

/// The environment of the code that is running.
#[derive(Clone, Copy)]
pub struct Current {
    env: u32,
    /// Index in `nested`, or NONE.
    nested: u32,
}

/// A module that waits while another one loads.
struct Waiting {
    now: u32,
    config: Config,
    current: Current,
}

/// What an `@import` returns to.
pub struct Importing {
    config: Option<Config>,
    current: Current,
}

pub struct Modules {
    all: Vec<Module>,
    envs: Vec<Env>,
    current: Current,
    /// Lists of what files forward that blocks import, one entry for each
    /// `@forward`, the last being the closest. Dart Sass shares a list among all
    /// environments that were made from one that has it.
    nested: Vec<Vec<Vec<(Member, u32, u32)>>>,
    /// Callables that were defined where there was such a list.
    captured: Vec<(u32, u32)>,
    /// Slots of variables that a module has and also forwards from somewhere
    /// else, and the slots there. That is what an assignment reaches, and by
    /// which Dart Sass tells such variables apart.
    hiding: Vec<(u32, u32)>,
    /// The module whose top level is running.
    now: u32,
    /// Values waiting for a `!default` in it.
    config: Config,
    configs: u32,
    /// Whether anything but namespaces brings members of others in sight.
    any_stars: bool,
    /// Goes up when others may supply other members than before.
    age: u32,
    merged: Merged,
    waiting: Vec<Waiting>,
}

impl Modules {
    pub fn new() -> Self {
        Modules {
            all: Vec::new(),
            envs: Vec::new(),
            current: Current { env: 0, nested: NONE },
            nested: Vec::new(),
            captured: Vec::new(),
            hiding: Vec::new(),
            now: 0,
            config: Config::default(),
            configs: 0,
            any_stars: false,
            age: 1,
            merged: Merged::default(),
            waiting: Vec::new(),
        }
    }

    #[inline(always)]
    pub fn any_stars(&self) -> bool {
        self.any_stars
    }

    pub fn now(&self) -> u32 {
        self.now
    }

    // ---- loading --------------------------------------------------------

    /// Starts to load a module.
    pub fn enter(&mut self, path: u32, config: Config) {
        let module = self.all.len() as u32;
        let env = self.new_env(module);
        self.all.push(Module { path, env, loading: true, config_of: config.of, ..Module::default() });
        self.waiting.push(Waiting {
            now: std::mem::replace(&mut self.now, module),
            config: std::mem::replace(&mut self.config, config),
            current: std::mem::replace(&mut self.current, Current { env, nested: NONE }),
        });
    }

    /// Makes an environment for code of `module`.
    pub fn new_env(&mut self, module: u32) -> u32 {
        self.envs.push(Env { module, ..Env::default() });
        self.envs.len() as u32 - 1
    }

    pub fn module_of(&self, env: u32) -> u32 {
        self.envs[env as usize].module
    }

    pub fn path_of(&self, module: u32) -> u32 {
        self.all[module as usize].path
    }

    pub fn env(&self) -> u32 {
        self.current.env
    }

    /// The code that runs next belongs to this callable. Returns what to give
    /// to `back_to` when it ends.
    #[inline(always)]
    pub fn go_to(&mut self, env: u32, callable: u32) -> R<Current> {
        let before = self.current;
        if self.envs.len() > 1 {
            self.current = Current { env, nested: NONE };
            if !self.captured.is_empty() {
                self.go_to_list(callable)?;
            }
        }
        Ok(before)
    }

    #[cold]
    fn go_to_list(&mut self, callable: u32) -> R<()> {
        if let Some(&(_, list)) = self.captured.iter().rev().find(|c| c.0 == callable) {
            if !self.nested[list as usize].is_empty() {
                return unsupported("a callable that sees what a block of its caller imported");
            }
            self.current.nested = list;
        }
        Ok(())
    }

    #[inline(always)]
    pub fn back_to(&mut self, before: Current) {
        self.current = before;
    }

    #[inline(always)]
    pub fn current(&self) -> Current {
        self.current
    }

    /// Notes a callable that is defined here.
    pub fn capture(&mut self, callable: u32) {
        if self.current.nested != NONE {
            self.captured.push((callable, self.current.nested));
        }
    }

    /// Ends the running module. Returns the configuration that nothing used.
    pub fn leave(&mut self, slots: &Slots, v: &mut Values) -> Config {
        if self.envs[self.current.env as usize].unsettled {
            self.settle(slots, v);
        }
        let forwarded = self.envs[self.current.env as usize].forwarded.iter().filter(|f| f.0 == Member::Var);
        let has_members = !slots.members_of(self.now).is_empty();
        for &(member, sym, other) in forwarded.filter(|_| has_members) {
            let own = slots.known(self.now, member, sym).filter(|&own| slots.defined(member, own) && own != other);
            self.hiding.extend(own.map(|own| (own, other)));
        }
        self.all[self.now as usize].loading = false;
        let waiting = self.waiting.pop().expect("a module waits");
        (self.now, self.current) = (waiting.now, waiting.current);
        std::mem::replace(&mut self.config, waiting.config)
    }

    /// The module of a path, if it was loaded before.
    pub fn loaded(&self, slots: &Slots, path: u32, config: &Config) -> R<Option<u32>> {
        let Some(at) = self.all.iter().position(|m| m.path == path) else { return Ok(None) };
        let m = &self.all[at];
        if m.loading {
            return error("Module loop: this module is already being loaded.");
        }
        let clash = |c: &Given| self.is_configurable(slots, at as u32, c.sym);
        if !config.implicit && config.of != m.config_of && config.values.iter().any(clash) {
            return error("This module was already loaded, so it can't be configured using \"with\".");
        }
        Ok(Some(at as u32))
    }

    /// `ns` is NONE for `as *`. The rule stands at `at`.
    pub fn uses(&mut self, slots: &Slots, v: &Values, ns: u32, module: u32, at: Span) -> R<()> {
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
        self.forget_found();
        let both = |&(sym, own): &(u32, u32)| {
            slots.defined(Member::Var, own) && self.exported(slots, v, module, Member::Var, sym).is_some()
        };
        let clash = slots.variables_of(self.now).find(both);
        clash.map_or(Ok(()), |(sym, _)| both_define(v.text(sym)))
    }

    /// Others may supply other members now.
    fn forget_found(&mut self) {
        self.age += 1;
    }

    pub fn use_built_in(&mut self, slots: &Slots, v: &mut Values, ns: u32, name: &'static str) -> R<()> {
        let env = &mut self.envs[self.current.env as usize];
        if ns != NONE {
            env.uses.push((ns, Used::BuiltIn(name)));
            return Ok(());
        }
        env.star_built_ins.push(name);
        for variable in builtin_variables(name) {
            let sym = v.intern_static(variable);
            if slots.known(self.now, Member::Var, sym).is_some_and(|own| slots.defined(Member::Var, own)) {
                return both_define(variable);
            }
        }
        Ok(())
    }

    pub fn star_built_in<T>(&self, env: u32, has: impl Fn(&'static str) -> Option<T>) -> Option<T> {
        self.envs[env as usize].star_built_ins.iter().find_map(|name| has(name))
    }

    /// The namespaces of an environment, with the names of built-in modules,
    /// and those that it uses with `as *`: built-in ones, and whether there are
    /// others.
    pub fn uses_of(&self, env: u32) -> (Namespaces, Vec<&'static str>, bool) {
        let env = &self.envs[env as usize];
        let named = env.uses.iter().map(|&(ns, used)| match used {
            Used::Module(_) => (ns, None),
            Used::BuiltIn(name) => (ns, Some(name)),
        });
        (named.collect(), env.star_built_ins.clone(), !env.stars.is_empty())
    }

    // ---- imports of files that use modules ------------------------------

    /// Starts to run such a file, which has the environment `env`.
    pub fn start_import(&mut self, env: u32, config: Option<Config>) -> Importing {
        let module = self.envs[env as usize].module;
        self.envs[env as usize] = Env { module, ..Env::default() };
        let nested = self.current.nested;
        Importing {
            config: config.map(|config| std::mem::replace(&mut self.config, config)),
            current: std::mem::replace(&mut self.current, Current { env, nested }),
        }
    }

    /// Reports whether the environment `env`, which ends, forwards something.
    pub fn end_import(&mut self, env: u32, before: Importing) -> bool {
        self.current = before.current;
        if let Some(config) = before.config {
            self.config = config;
        }
        !self.envs[env as usize].rules.is_empty()
    }

    /// The configuration for a file with `@forward`: all variables in sight,
    /// where `locals` come first.
    pub fn implicit_config(&mut self, slots: &Slots, v: &Values, mut locals: Vec<Given>, origin: impl Fn(u32) -> u32) -> R<Config> {
        let module = self.now;
        let given = |sym, slot| Given { sym, value: slots.value(slot), at: Span(0, 0), origin: origin(slot) };
        let mut others = Vec::new();
        if let Some(list) = self.nested.get(self.current.nested as usize) {
            others.extend(list.iter().rev().flatten().filter(|m| m.0 == Member::Var).map(|m| given(m.1, m.2)));
            if others.iter().any(|o: &Given| locals.iter().any(|l| l.sym == o.sym)) {
                return unsupported("a variable of a block that also imported one of that name");
            }
        }
        // Some slots are not of variables: see `Parser::known_states`.
        let own = slots.variables_of(module).filter(|&(sym, _)| !v.text(sym).starts_with('$'));
        others.extend(own.map(|(sym, slot)| given(sym, slot)));
        others.extend(self.all[module as usize].imported.iter().filter(|m| m.0 == Member::Var).map(|m| given(m.1, m.2)));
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
    pub fn import_forwards(&mut self, slots: &mut Slots, from: u32) {
        let to = self.current.env as usize;
        let module = self.envs[to].module;
        let (forwarded, forwarded_by, rules) = self.envs[from as usize].take_forwarded();
        let sources = std::mem::take(&mut self.envs[from as usize].sources);
        for &(member, sym, _) in &forwarded {
            self.envs[to].sources.iter_mut().for_each(|source| source.loses(member, sym));
        }
        self.envs[to].sources.extend(sources);
        let first = self.envs[to].rules.len() as u32;
        self.envs[to].rules.extend(rules);
        self.envs[to].imports = true;
        self.envs[to].unsettled |= self.envs[from as usize].unsettled;
        let firsts = std::mem::take(&mut self.envs[from as usize].first);
        self.envs[to].first.retain(|f| !forwarded.iter().any(|m| (m.0, m.1) == (f.0, f.1)));
        self.envs[to].first.extend(&firsts);
        for (&(member, sym, slot), by) in forwarded.iter().zip(forwarded_by) {
            // It hides the one that was there.
            let env = &mut self.envs[to];
            match env.forwarded.iter().position(|f| (f.0, f.1) == (member, sym)) {
                Some(at) => {
                    env.forwarded[at].2 = slot;
                    env.forwarded_by[at] = first + by;
                }
                None => {
                    env.forwarded.push((member, sym, slot));
                    env.forwarded_by.push(first + by);
                }
            }
            env.names.set(0, member, sym, slot);
            let slot = firsts.iter().find(|f| (f.0, f.1) == (member, sym)).map_or(slot, |f| f.2);
            slots.alias(IMPORTED | module, member, sym, slot);
            let imported = &mut self.all[module as usize].imported;
            match imported.iter_mut().find(|i| (i.0, i.1) == (member, sym)) {
                Some(old) => old.2 = slot,
                None => imported.push((member, sym, slot)),
            }
            if let Some(own) = slots.known(module, member, sym) {
                slots.remove(member, own);
            }
        }
        self.any_stars = true;
        self.forget_found();
    }

    /// The same for an `@import` in a block. Returns how many entries the list
    /// had, and the members.
    pub fn nest_forwards(&mut self, from: u32) -> (usize, Vec<(Member, u32)>) {
        if self.current.nested == NONE {
            self.current.nested = self.nested.len() as u32;
            self.nested.push(Vec::new());
        }
        let (forwarded, forwarded_by, rules) = self.envs[from as usize].take_forwarded();
        let list = &mut self.nested[self.current.nested as usize];
        let before = list.len();
        list.resize(before + rules.len(), Vec::new());
        for (&member, by) in forwarded.iter().zip(forwarded_by) {
            list[before + by as usize].push(member);
        }
        self.any_stars = true;
        (before, forwarded.iter().map(|m| (m.0, m.1)).collect())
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
        list.iter().rev().flatten().find(|m| (m.0, m.1) == (member, sym)).map(|m| m.2)
    }

    /// Whether that list has anything.
    #[inline]
    pub fn any_in_blocks(&self) -> bool {
        self.nested.get(self.current.nested as usize).is_some_and(|list| !list.is_empty())
    }

    // ---- configuration --------------------------------------------------

    /// The values of the `with` in the rule at `at`.
    pub fn configure(&mut self, values: Vec<Given>, at: Span) -> Config {
        self.configs += 1;
        Config { of: self.configs, passed_from: None, at: Some(at), implicit: false, values }
    }

    pub fn allow_config(&mut self, module: u32, sym: u32) {
        self.all[module as usize].configurable.push(sym);
    }

    fn is_configurable(&self, slots: &Slots, module: u32, sym: u32) -> bool {
        self.all[module as usize].configurable.contains(&sym)
            || self.forwarded(module).names.get(0, Member::Var, sym).is_some_and(|slot| {
                std::iter::successors(Some(slot), |&slot| self.hides(slot)).any(|slot| {
                    let (owner, name) = slots.variable_name(slot);
                    self.all[owner as usize].configurable.contains(&name)
                })
            })
    }

    /// A value `with` gives to a variable that is about to get its default.
    #[inline]
    pub fn take_configured(&mut self, slots: &Slots, slot: u32) -> Option<(V, u32)> {
        if self.config.is_empty() { None } else { self.take(slots.variable_name(slot).1) }
    }

    /// Whether the configuration has a value for the variable.
    pub fn is_configured(&self, slots: &Slots, slot: u32) -> bool {
        let sym = slots.variable_name(slot).1;
        self.config.values.iter().any(|c| c.sym == sym && !matches!(c.value.k(), K::Null))
    }

    #[cold]
    fn take(&mut self, sym: u32) -> Option<(V, u32)> {
        let at = self.config.values.iter().position(|c| c.sym == sym)?;
        let Given { value, origin, .. } = self.config.values.remove(at);
        (!matches!(value.k(), K::Null)).then_some((value, origin))
    }

    // ---- forwarding -----------------------------------------------------

    /// Our own configuration as the module forwarded by `rule` names its
    /// variables.
    pub fn pass_config(&self, v: &mut Values, rule: Forward) -> Passed {
        let Config { of, at, implicit, .. } = self.config;
        let config = Config { of, passed_from: at, at, implicit, values: Vec::new() };
        let mut passed = Passed { config, origin: Vec::new(), own: Vec::new(), kept: Vec::new(), limited: false };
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
        let limits = rule.show || rule.hide && rule.names.iter().any(|n| n & VARIABLE != 0);
        passed.limited = limits && !passed.origin.is_empty();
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
    pub fn forward(&mut self, slots: &mut Slots, v: &mut Values, rule: Forward, module: u32, passed: &Passed, left: Config) -> R<()> {
        self.forward_members(slots, v, rule, module)?;
        self.use_up(passed, left)
    }

    /// Removes from our own configuration what a module used of it.
    fn use_up(&mut self, passed: &Passed, mut left: Config) -> R<()> {
        let used = |inner: u32| !left.values.iter().any(|l| l.sym == inner);
        for &(inner, sym) in &passed.origin {
            if used(inner) && !passed.kept.contains(&inner) {
                self.config.values.retain(|c| c.sym != sym);
            }
        }
        left.values.retain(|l| passed.own.contains(&l.sym));
        left.check_used()
    }

    fn forward_members(&mut self, slots: &mut Slots, v: &mut Values, rule: Forward, module: u32) -> R<()> {
        let env = self.current.env as usize;
        self.envs[env].rules.push(rule.at);
        let by = self.envs[env].rules.len() as u32 - 1;
        self.check_settled(module)?;
        let unsettled = self.forwarded(module).unsettled || self.replaces(slots, v, module);
        let to = &mut self.envs[env];
        to.unsettled |= unsettled;
        let Forward { prefix, names, show, hide, .. } = rule;
        to.sources.push(Source { module, prefix, names: names.to_vec(), show, hide });
        let from = self.forwarded(module);
        let plain = rule.prefix == NONE && !rule.show && !rule.hide;
        if plain
            && self.envs[env].forwarded.is_empty()
            && slots.members_of(module).is_empty()
        {
            // The same names again, which is common for a file that only has
            // `@forward`s, so there is no need to look at each.
            let (forwarded, names) = (from.forwarded.clone(), from.names.clone());
            let to = &mut self.envs[env];
            to.forwarded_by = vec![by; forwarded.len()];
            (to.forwarded, to.names) = (forwarded, names);
            return Ok(());
        }
        let mut first_clash = (NONE, 0, NONE);
        for (member, inner, slot) in self.exports(slots, v, module) {
            let sym = rule.renamed(v, inner);
            if !rule.passes(member, sym) {
                continue;
            }
            let same = |a, b| identity(&self.hiding, slots, member, a) == identity(&self.hiding, slots, member, b);
            let env = &mut self.envs[env];
            match env.names.get(0, member, sym) {
                Some(old) if old == slot => {}
                Some(old) => {
                    let before = env.forwarded.iter().position(|f| (f.0, f.1) == (member, sym)).expect("it is forwarded");
                    if same(old, slot) {
                        if !env.first.iter().any(|f| (f.0, f.1) == (member, sym)) {
                            env.first.push((member, sym, old));
                        }
                        env.forwarded[before].2 = slot;
                        env.names.set(0, member, sym, slot);
                    } else {
                        let clash = (env.forwarded_by[before], member as u8, before as u32);
                        first_clash = first_clash.min(clash);
                    }
                }
                None => {
                    env.names.set(0, member, sym, slot);
                    env.forwarded.push((member, sym, slot));
                    env.forwarded_by.push(by);
                }
            }
        }
        if first_clash.2 == NONE {
            return Ok(());
        }
        let env = &self.envs[env];
        let (member, sym, _) = env.forwarded[first_clash.2 as usize];
        let (kind, name) = (member.name(), v.text(sym));
        let dollar = if member == Member::Var { "$" } else { "" };
        error_with(
            format!("Two forwarded modules both define a {kind} named {dollar}{name}."),
            "new @forward",
            vec![(Place::Source(env.rules[first_clash.0 as usize]), "original @forward".to_owned())],
        )
    }

    /// The environment with the names that a module forwards.
    fn forwarded(&self, module: u32) -> &Env {
        &self.envs[self.all[module as usize].env as usize]
    }

    /// Every member that users of a module see. A `@forward` can give a name
    /// that looks private, which it is not.
    fn exports(&self, slots: &Slots, v: &Values, module: u32) -> Vec<(Member, u32, u32)> {
        let members = slots.members_of(module);
        let own = members.iter().filter(|m| slots.defined(m.0, m.2) && !is_private(v, m.1));
        let forwarded = self.forwarded(module).forwarded.iter().filter(|m| {
            // Its own members come first.
            members.is_empty() || self.own(slots, v, module, m.0, m.1).is_none()
        });
        own.chain(forwarded).copied().collect()
    }

    /// The slot of one member that users of a module see.
    pub fn exported(&self, slots: &Slots, v: &Values, module: u32, member: Member, sym: u32) -> Option<u32> {
        self.own(slots, v, module, member, sym).or_else(|| self.forwarded(module).names.get(0, member, sym))
    }

    /// The same for what it defines itself.
    fn own(&self, slots: &Slots, v: &Values, module: u32, member: Member, sym: u32) -> Option<u32> {
        slots.known(module, member, sym).filter(|&s| slots.defined(member, s) && !is_private(v, sym))
    }

    // ---- references -----------------------------------------------------

    /// The slot that `ns.name` stands for.
    pub fn named(&self, slots: &Slots, v: &Values, r: NsRef, member: Member) -> R<u32> {
        // The parser knows the members of built-in modules.
        if let Used::Module(module) = self.used_as(v, r.env, r.ns)? {
            if let Some(slot) = self.exported(slots, v, module, member, r.sym) {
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
    pub fn named_assigned(&self, slots: &Slots, v: &Values, r: NsRef) -> R<u32> {
        let Used::Module(module) = self.used_as(v, r.env, r.ns)? else {
            // The parser knows those that it has.
            return error("Undefined variable.");
        };
        let slot = self.named(slots, v, r, Member::Var)?;
        Ok(self.hidden(self.forwarded(module).names.get(0, Member::Var, r.sym).unwrap_or(slot)))
    }

    /// What `ns` stands for in an environment.
    pub fn used_as(&self, v: &Values, env: u32, ns: u32) -> R<Used> {
        match self.envs[env as usize].uses.iter().find(|u| u.0 == ns) {
            Some(u) => Ok(u.1),
            None => error(format!("There is no module with namespace \"{}\".", v.text(ns))),
        }
    }

    /// The slot that another module supplies for a name that the running code
    /// can use without a namespace, but which its own module does not define.
    #[cold]
    pub fn star(&mut self, slots: &Slots, v: &Values, member: Member, sym: u32, slot: u32) -> R<Option<u32>> {
        if let Some(found) = self.in_blocks(member, sym) {
            return Ok(Some(found));
        }
        let env = self.current.env as usize;
        let table = &mut self.envs[env].found[member as usize];
        if table.len() <= slot as usize {
            table.resize(slot as usize + 256, (0, NONE));
        }
        let (age, known) = table[slot as usize];
        if age == self.age {
            return Ok(Some(known).filter(|&s| s != NONE));
        }
        let Env { module, stars, .. } = &self.envs[env];
        let mut found = NONE;
        if let Some(imported) = slots.known(IMPORTED | module, member, sym).filter(|&s| slots.defined(member, s)) {
            found = imported;
        } else {
            for &(star, _) in stars {
                if let Some(s) = self.exported(slots, v, star, member, sym) {
                    let of = |slot| identity(&self.hiding, slots, member, slot);
                    if found != NONE && of(found) == of(s) {
                        continue;
                    }
                    if found != NONE {
                        let kind = member.name();
                        let has = |s: &&(u32, Span)| self.exported(slots, v, s.0, member, sym).is_some();
                        let others = stars.iter().filter(has);
                        let others = others.map(|s| (Place::Source(s.1), format!("includes {kind}"))).collect();
                        let message = format!("This {kind} is available from multiple global modules.");
                        return error_with(message, member.used(), others);
                    }
                    found = s;
                }
            }
        }
        // A variable may still come to exist.
        if found != NONE || member != Member::Var {
            self.envs[env].found[member as usize][slot as usize] = (self.age, found);
        }
        Ok(Some(found).filter(|&s| s != NONE))
    }

    /// `star` for a variable known only by its own slot.
    #[cold]
    pub fn star_variable(&mut self, slots: &Slots, v: &Values, slot: u32) -> R<Option<u32>> {
        let (_, sym) = slots.variable_name(slot);
        self.star(slots, v, Member::Var, sym, slot)
    }

    /// The slot that an assignment sets for a variable that the module itself
    /// does not have.
    #[cold]
    pub fn star_assigned(&mut self, slots: &Slots, v: &Values, slot: u32) -> R<u32> {
        let Some(found) = self.star_variable(slots, v, slot)? else { return Ok(slot) };
        if self.in_blocks(Member::Var, slots.variable_name(slot).1).is_some() {
            // Dart Sass now remembers that the name is global.
            return unsupported("!global with a variable that a file forwards in a block");
        }
        Ok(self.hidden(found))
    }

    /// The slot that an assignment to one of another module sets: that of the
    /// variable it hides, if it hides one.
    pub fn hidden(&self, slot: u32) -> u32 {
        std::iter::successors(Some(slot), |&slot| self.hides(slot)).last().unwrap_or(slot)
    }

    fn hides(&self, slot: u32) -> Option<u32> {
        self.hiding.iter().find(|h| h.0 == slot).map(|h| h.1)
    }
}

/// What tells the same member that comes from two places from another one.
/// Dart Sass only looks at the module of a variable.
fn identity(hiding: &[(u32, u32)], slots: &Slots, member: Member, slot: u32) -> u32 {
    if member != Member::Var {
        return slot;
    }
    let mut slot = slot;
    while let Some(h) = hiding.iter().find(|h| h.0 == slot) {
        slot = h.1;
    }
    slots.variable_name(slot).0
}

fn both_define<T>(variable: &str) -> R<T> {
    error(format!("This module and the new module both define a variable named \"${variable}\"."))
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
struct Merged {
    /// The members of one kind that a module shows.
    views: Vec<((u32, Member), Rc<View>)>,
    /// Maps that are not merged from others: names and slots.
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
        let mut places = Names::default();
        for view in views {
            let mut last = NONE;
            for &(_, map, _) in &view.all {
                if map == last {
                    continue;
                }
                last = map;
                for &(sym, slot) in &self.maps[map as usize] {
                    match places.get(0, Member::Var, sym) {
                        Some(at) => all[at as usize] = (sym, map, slot),
                        None => {
                            places.set(0, Member::Var, sym, all.len() as u32);
                            all.push((sym, map, slot));
                        }
                    }
                }
            }
        }
        View { all }
    }
}

impl Modules {
    fn view(&mut self, slots: &Slots, v: &mut Values, module: u32, member: Member) -> Rc<View> {
        if let Some((_, view)) = self.merged.views.iter().find(|m| m.0 == (module, member)) {
            return view.clone();
        }
        let sources = self.forwarded(module).sources.clone();
        let mut views = Vec::new();
        for source in &sources {
            let mut view = self.view(slots, v, source.module, member);
            let rule = source.rule();
            let listed = rule.names.iter().any(|&n| (n & VARIABLE != 0) == (member == Member::Var));
            if rule.prefix != NONE || rule.show || rule.hide && listed {
                let names = view.all.iter().map(|&(sym, _, slot)| (rule.renamed(v, sym), slot));
                let names = names.filter(|&(sym, _)| rule.passes(member, sym)).collect();
                view = Rc::new(self.merged.plain(names));
            }
            if !view.all.is_empty() {
                views.push(view);
            }
        }
        let mut own = slots.in_order(module, member);
        // Some slots are not of variables: see `Parser::known_states`.
        own.retain(|m| !is_private(v, m.0) && !v.text(m.0).starts_with('$'));
        let mut view = Rc::new(self.merged.plain(own));
        if !views.is_empty() {
            views.push(view);
            view = Rc::new(self.merged.merge(&views));
        }
        self.merged.views.push(((module, member), view.clone()));
        view
    }

    /// The names and slots of the members that users of a module see, in the
    /// order of Dart Sass.
    pub fn members(&mut self, slots: &Slots, v: &mut Values, module: u32, member: Member) -> Vec<(u32, u32)> {
        // A module may have got new variables since the last time.
        self.merged = Merged::default();
        self.view(slots, v, module, member).all.iter().map(|&(sym, _, slot)| (sym, slot)).collect()
    }

    /// Whether a module replaces a member that it forwards.
    fn replaces(&self, slots: &Slots, v: &Values, module: u32) -> bool {
        let names = &self.forwarded(module).names;
        let mut own = slots.members_of(module).iter();
        own.any(|m| names.get(0, m.0, m.1).is_some() && self.own(slots, v, module, m.0, m.1).is_some())
    }

    /// Settles which members a module that ends forwards.
    #[cold]
    fn settle(&mut self, slots: &Slots, v: &mut Values) {
        let module = self.now;
        for member in [Member::Var, Member::Function, Member::Mixin] {
            let view = self.view(slots, v, module, member);
            for &(sym, _, slot) in &view.all {
                if self.own(slots, v, module, member, sym).is_some() {
                    continue;
                }
                let env = &mut self.envs[self.current.env as usize];
                if env.names.get(0, member, sym) != Some(slot) {
                    env.names.set(0, member, sym, slot);
                    env.forwarded.iter_mut().filter(|f| (f.0, f.1) == (member, sym)).for_each(|f| f.2 = slot);
                }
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
