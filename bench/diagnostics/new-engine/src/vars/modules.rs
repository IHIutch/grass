//! `@use` and `@forward`: which names of one module another can see, and the
//! values that `with` gives to variables.
//!
//! A module is a number that is part of the name of each of its slots, so a
//! reference to a member ends up as the slot itself and costs no more than a
//! global of the same file.

use super::slots::{Member, Slots};
use crate::values::sass_modules::{builtin_variable, builtin_variables};
use crate::values::*;

/// Name lookups of what a module forwards use this id space.
const FORWARDED: u32 = 1 << 28;

/// Slot not looked up yet in the modules used with `as *`.
const UNKNOWN: u32 = NONE - 1;

const MIXED: &str = "a built-in module next to an @import of a file that uses some too";

/// `ns.name` in a module.
#[derive(Clone, Copy)]
pub struct NsRef {
    pub module: u32,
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

impl Forward<'_> {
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
    values: Vec<Given>,
}

impl Config {
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The first variable whose value was not used.
    pub fn unused(&self) -> Option<u32> {
        self.values.first().map(|given| given.sym)
    }

    /// Fails if a value was not used.
    pub fn check_used(&self) -> R<()> {
        match self.values.first() {
            None => Ok(()),
            Some(given) => {
                error_at("This variable was not declared with !default in the @used module.", Marks::at(given.at))
            }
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
        let config = std::mem::take(&mut self.config);
        if config.is_empty() { Config::default() } else { config }
    }
}

#[derive(Default)]
struct Module {
    /// String id of its path.
    path: u32,
    loading: bool,
    /// `Config::of` when it loaded.
    config_of: u32,
    /// Namespaces and the modules they stand for.
    uses: Vec<(u32, Used)>,
    /// Modules used with `as *`, and the rules that do.
    stars: Vec<(u32, Span)>,
    star_built_ins: Vec<&'static str>,
    /// A file that it imports has namespaces of its own, which are among ours.
    mixed: bool,
    /// Variables that `with` can set.
    configurable: Vec<u32>,
    /// Members it forwards, under the names its users see.
    forwarded: Vec<(Member, u32, u32)>,
    /// The rule each of them comes from.
    forwarded_by: Vec<Span>,
}

/// A module that waits while another one loads.
struct Waiting {
    now: u32,
    config: Config,
}

pub struct Modules {
    all: Vec<Module>,
    /// The module whose top level is running.
    now: u32,
    /// Values waiting for a `!default` in it.
    config: Config,
    configs: u32,
    any_stars: bool,
    /// Per own slot and kind of member: the slot `as *` supplies.
    stars: [Vec<u32>; 3],
    waiting: Vec<Waiting>,
}

impl Modules {
    pub fn new() -> Self {
        Modules {
            all: Vec::new(),
            now: 0,
            config: Config::default(),
            configs: 0,
            any_stars: false,
            stars: Default::default(),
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
        self.all.push(Module { path, loading: true, config_of: config.of, ..Module::default() });
        self.waiting.push(Waiting {
            now: std::mem::replace(&mut self.now, self.all.len() as u32 - 1),
            config: std::mem::replace(&mut self.config, config),
        });
    }

    /// Ends the running module. Returns the configuration that nothing used.
    pub fn leave(&mut self) -> Config {
        self.all[self.now as usize].loading = false;
        let waiting = self.waiting.pop().expect("a module waits");
        self.now = waiting.now;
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
        if config.of != m.config_of && config.values.iter().any(clash) {
            return error("This module was already loaded, so it can't be configured using \"with\".");
        }
        Ok(Some(at as u32))
    }

    /// `ns` is NONE for `as *`. The rule stands at `at`.
    pub fn uses(&mut self, slots: &Slots, v: &Values, ns: u32, module: u32, at: Span) -> R<()> {
        let m = &mut self.all[self.now as usize];
        if ns != NONE {
            m.uses.push((ns, Used::Module(module)));
            return Ok(());
        }
        match m.stars.iter_mut().find(|s| s.0 == module) {
            Some(star) => star.1 = at,
            None => m.stars.push((module, at)),
        }
        self.any_stars = true;
        self.stars.iter_mut().for_each(|s| s.fill(UNKNOWN));
        let theirs = self.exports(slots, v, module);
        for (_, sym, _) in theirs.into_iter().filter(|m| m.0 == Member::Var) {
            if slots.known(self.now, Member::Var, sym).is_some_and(|own| slots.defined(Member::Var, own)) {
                return both_define(v.text(sym));
            }
        }
        Ok(())
    }

    pub fn use_built_in(&mut self, slots: &Slots, v: &mut Values, ns: u32, name: &'static str, imported: bool) -> R<()> {
        let m = &mut self.all[self.now as usize];
        m.mixed |= imported;
        if ns != NONE {
            m.uses.push((ns, Used::BuiltIn(name)));
            return Ok(());
        }
        m.star_built_ins.push(name);
        for variable in builtin_variables(name) {
            let sym = v.intern_static(variable);
            if slots.known(self.now, Member::Var, sym).is_some_and(|own| slots.defined(Member::Var, own)) {
                return both_define(variable);
            }
        }
        Ok(())
    }

    pub fn star_built_in<T>(&self, module: u32, has: impl Fn(&'static str) -> Option<T>) -> R<Option<T>> {
        let m = &self.all[module as usize];
        match m.star_built_ins.iter().find_map(|name| has(name)) {
            Some(_) if m.mixed => unsupported(MIXED),
            found => Ok(found),
        }
    }

    // ---- configuration --------------------------------------------------

    /// The values of the `with` in the rule at `at`.
    pub fn configure(&mut self, values: Vec<Given>, at: Span) -> Config {
        self.configs += 1;
        Config { of: self.configs, passed_from: None, at: Some(at), values }
    }

    pub fn allow_config(&mut self, module: u32, sym: u32) {
        self.all[module as usize].configurable.push(sym);
    }

    fn is_configurable(&self, slots: &Slots, module: u32, sym: u32) -> bool {
        self.all[module as usize].configurable.contains(&sym)
            || slots.known(FORWARDED | module, Member::Var, sym).is_some_and(|slot| {
                let (owner, name) = slots.variable_name(slot);
                self.all[owner as usize].configurable.contains(&name)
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
        let config = Config { of: self.config.of, passed_from: self.config.at, at: self.config.at, values: Vec::new() };
        let mut passed = Passed { config, origin: Vec::new(), own: Vec::new(), kept: Vec::new() };
        for given in &self.config.values {
            let sym = given.sym;
            if !rule.passes(Member::Var, sym) {
                continue;
            }
            let inner = match rule.prefix {
                NONE => sym,
                prefix => match v.text(sym).strip_prefix(v.text(prefix)) {
                    Some(rest) => v.intern(rest),
                    None => continue,
                },
            };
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
    pub fn forward(&mut self, slots: &mut Slots, v: &mut Values, rule: Forward, module: u32, passed: &Passed, mut left: Config) -> R<()> {
        let used = |inner: u32| !left.values.iter().any(|l| l.sym == inner);
        for &(inner, sym) in &passed.origin {
            if used(inner) && !passed.kept.contains(&inner) {
                self.config.values.retain(|c| c.sym != sym);
            }
        }
        left.values.retain(|l| passed.own.contains(&l.sym));
        left.check_used()?;
        for (member, inner, slot) in self.exports(slots, v, module) {
            let sym = match rule.prefix {
                NONE => inner,
                prefix => {
                    let name = format!("{}{}", v.text(prefix), v.text(inner));
                    v.intern(&name)
                }
            };
            if !rule.passes(member, sym) {
                continue;
            }
            match slots.known(FORWARDED | self.now, member, sym) {
                Some(other) if other != slot => {
                    let m = &self.all[self.now as usize];
                    let before = m.forwarded.iter().position(|f| (f.0, f.1) == (member, sym)).unwrap();
                    let (kind, name) = (member.name(), v.text(sym));
                    let dollar = if member == Member::Var { "$" } else { "" };
                    return error_with(
                        format!("Two forwarded modules both define a {kind} named {dollar}{name}."),
                        "new @forward",
                        vec![(Place::Source(m.forwarded_by[before]), "original @forward".to_owned())],
                    );
                }
                Some(_) => {}
                None => {
                    slots.alias(FORWARDED | self.now, member, sym, slot);
                    let m = &mut self.all[self.now as usize];
                    m.forwarded.push((member, sym, slot));
                    m.forwarded_by.push(rule.at);
                }
            }
        }
        Ok(())
    }

    /// Every member that users of a module see.
    fn exports(&self, slots: &Slots, v: &Values, module: u32) -> Vec<(Member, u32, u32)> {
        let own = slots.members_of(module).iter().filter(|m| slots.defined(m.0, m.2));
        let forwarded = self.all[module as usize].forwarded.iter().filter(|m| {
            // Its own members come first.
            !slots.known(module, m.0, m.1).is_some_and(|own| slots.defined(m.0, own))
        });
        own.chain(forwarded).copied().filter(|m| !is_private(v, m.1)).collect()
    }

    /// The slot of one member that users of a module see.
    pub fn exported(&self, slots: &Slots, v: &Values, module: u32, member: Member, sym: u32) -> Option<u32> {
        if is_private(v, sym) {
            return None;
        }
        let own = slots.known(module, member, sym).filter(|&s| slots.defined(member, s));
        own.or_else(|| slots.known(FORWARDED | module, member, sym))
    }

    // ---- references -----------------------------------------------------

    /// The slot that `ns.name` stands for.
    pub fn named(&self, slots: &Slots, v: &Values, r: NsRef, member: Member) -> R<u32> {
        let Used::Module(module) = self.used_as(v, r.module, r.ns)? else {
            // The parser knows those of the file itself.
            return unsupported("a built-in module that another file uses");
        };
        if let Some(slot) = self.exported(slots, v, module, member, r.sym) {
            return Ok(slot);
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
        if let Used::BuiltIn(module) = self.used_as(v, r.module, r.ns)? {
            // The parser knows those that it has.
            return match builtin_variable(module, v.text(r.sym)) {
                Some(_) => unsupported(MIXED),
                None => error("Undefined variable."),
            };
        }
        let slot = self.named(slots, v, r, Member::Var)?;
        let forwarded = match self.used_as(v, r.module, r.ns)? {
            Used::Module(m) => slots.known(FORWARDED | m, Member::Var, r.sym),
            Used::BuiltIn(_) => None,
        };
        Ok(forwarded.unwrap_or(slot))
    }

    /// What `ns` stands for in `module`.
    pub fn used_as(&self, v: &Values, module: u32, ns: u32) -> R<Used> {
        let m = &self.all[module as usize];
        match m.uses.iter().find(|u| u.0 == ns) {
            Some(_) if m.mixed => unsupported(MIXED),
            Some(u) => Ok(u.1),
            None => error(format!("There is no module with the namespace \"{}\".", v.text(ns))),
        }
    }

    /// The slot that a module used with `as *` supplies for a name that
    /// `module` does not define itself.
    #[cold]
    pub fn star(&mut self, slots: &Slots, v: &Values, module: u32, member: Member, sym: u32, slot: u32) -> R<Option<u32>> {
        let table = &mut self.stars[member as usize];
        if table.len() <= slot as usize {
            table.resize(slot as usize + 256, UNKNOWN);
        }
        let known = table[slot as usize];
        if known != UNKNOWN {
            return Ok(Some(known).filter(|&s| s != NONE));
        }
        let mut found = NONE;
        let stars = &self.all[module as usize].stars;
        for &(star, _) in stars {
            if let Some(s) = self.exported(slots, v, star, member, sym) {
                if found != NONE && found != s {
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
        // A variable may still come to exist.
        if found != NONE || member != Member::Var {
            self.stars[member as usize][slot as usize] = found;
        }
        Ok(Some(found).filter(|&s| s != NONE))
    }

    /// `star` for a variable known only by its own slot.
    #[cold]
    pub fn star_variable(&mut self, slots: &Slots, v: &Values, slot: u32) -> R<Option<u32>> {
        let (module, sym) = slots.variable_name(slot);
        self.star(slots, v, module, Member::Var, sym, slot)
    }

    /// The slot that an assignment sets for a variable that the module itself
    /// does not have.
    #[cold]
    pub fn star_assigned(&mut self, slots: &Slots, v: &Values, slot: u32) -> R<u32> {
        let Some(found) = self.star_variable(slots, v, slot)? else { return Ok(slot) };
        let (module, sym) = slots.variable_name(slot);
        for &(star, _) in &self.all[module as usize].stars {
            if slots.known(FORWARDED | star, Member::Var, sym).is_some_and(|s| s != found) {
                return unsupported("assigning a variable that hides a forwarded one");
            }
        }
        Ok(found)
    }
}

fn both_define<T>(variable: &str) -> R<T> {
    error(format!("This module and the new module both define a variable named \"${variable}\"."))
}

fn is_private(v: &Values, sym: u32) -> bool {
    v.text(sym).starts_with('-')
}
