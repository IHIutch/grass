//! `@use` and `@forward`.
//!
//! Members of the built-in `sass:` modules are found while parsing. A user
//! module is a number that is part of the name of each of its slots, so a
//! reference to a member ends up as the slot itself and costs no more than a
//! global of the same file.

use crate::ast::*;
use crate::base::*;
use crate::eval::Member;
use crate::value::*;
use crate::Engine;

/// Members of a built-in module that behave as the built-in function of the
/// given name. Names left out are unsupported or do not exist.
pub fn builtin_function(module: &str, name: &str) -> Option<&'static str> {
    let table: &[(&str, &'static str)] = match module {
        "math" => &[
            ("div", "math.div"),
            ("round", "math.round"),
            ("abs", "math.abs"),
            ("min", "math.min"),
            ("max", "math.max"),
            ("percentage", "percentage"),
            ("ceil", "ceil"),
            ("floor", "floor"),
            ("unit", "unit"),
            ("is-unitless", "unitless"),
            ("compatible", "comparable"),
            ("random", "random"),
        ],
        "list" => &[
            ("length", "length"),
            ("nth", "nth"),
            ("set-nth", "set-nth"),
            ("append", "append"),
            ("join", "join"),
            ("zip", "zip"),
            ("index", "index"),
            ("separator", "list-separator"),
            ("is-bracketed", "is-bracketed"),
        ],
        "map" => &[
            ("get", "map-get"),
            ("has-key", "map-has-key"),
            ("keys", "map-keys"),
            ("values", "map-values"),
            ("merge", "map-merge"),
            ("remove", "map-remove"),
            ("set", "map.set"),
        ],
        "string" => &[
            ("unquote", "unquote"),
            ("quote", "quote"),
            ("length", "str-length"),
            ("index", "str-index"),
            ("slice", "str-slice"),
            ("insert", "str-insert"),
            ("to-upper-case", "to-upper-case"),
            ("to-lower-case", "to-lower-case"),
            ("unique-id", "unique-id"),
        ],
        "meta" => &[
            ("type-of", "type-of"),
            ("inspect", "inspect"),
            ("keywords", "keywords"),
            ("variable-exists", "variable-exists"),
            ("global-variable-exists", "global-variable-exists"),
            ("function-exists", "function-exists"),
            ("mixin-exists", "mixin-exists"),
            ("get-function", "get-function"),
            ("call", "call"),
        ],
        "color" => &[
            ("channel", "color.channel"),
            ("red", "red"),
            ("green", "green"),
            ("blue", "blue"),
            ("hue", "hue"),
            ("saturation", "saturation"),
            ("lightness", "lightness"),
            ("whiteness", "whiteness"),
            ("blackness", "blackness"),
            ("alpha", "color.alpha"),
            ("opacity", "color.alpha"),
            ("mix", "mix"),
            ("complement", "complement"),
            ("grayscale", "color.grayscale"),
            ("invert", "color.invert"),
            ("adjust", "adjust-color"),
            ("scale", "scale-color"),
            ("change", "change-color"),
            ("ie-hex-str", "ie-hex-str"),
        ],
        _ => &[],
    };
    table.iter().find(|m| m.0 == name).map(|m| m.1)
}

pub fn builtin_module(name: &str) -> Option<&'static str> {
    ["color", "list", "map", "math", "meta", "selector", "string"].into_iter().find(|m| *m == name)
}

pub fn builtin_variable(module: &str, name: &str) -> Option<f64> {
    if module != "math" {
        return None;
    }
    Some(match name {
        "pi" => std::f64::consts::PI,
        "e" => std::f64::consts::E,
        "epsilon" => f64::EPSILON,
        "max-safe-integer" => 9007199254740991.0,
        "min-safe-integer" => -9007199254740991.0,
        "max-number" => f64::MAX,
        "min-number" => 5e-324,
        _ => return None,
    })
}

/// Name lookups of what a module forwards use this id space.
const FORWARDED: u32 = 1 << 28;

#[derive(Default)]
pub struct Module {
    /// String id of its path.
    path: u32,
    loading: bool,
    /// Whether it or a module it uses prints something, as Sass counts it.
    prints: bool,
    /// The configuration it was loaded with, by `Modules::config_of`.
    config_of: u32,
    /// Namespaces and the modules they stand for.
    uses: Vec<(u32, u32)>,
    stars: Vec<u32>,
    /// Modules it uses or forwards, in order, each once.
    pub upstream: Vec<u32>,
    /// Variables that `with` can set.
    pub configurable: Vec<u32>,
    /// Members it forwards, under the names its users see.
    forwarded: Vec<(Member, u32, u32)>,
}

/// Slot not looked up yet in the modules used with `as *`.
const UNKNOWN: u32 = NONE - 1;

pub struct Modules {
    pub all: Vec<Module>,
    /// The module whose top level is running.
    pub now: u32,
    /// The module that called the built-in function now running.
    pub caller: u32,
    /// Values waiting for a `!default` in the module now loading.
    pub config: Vec<(u32, V)>,
    config_of: u32,
    configs: u32,
    pub any_stars: bool,
    /// Per own slot and kind of member: the slot `as *` supplies.
    stars: [Vec<u32>; 3],
    /// Output nodes from this one on belong to this module.
    pub marks: Vec<(u32, u32)>,
    /// Nested `@import`s now running.
    pub importing: u32,
    /// Comments that the running module printed before the `@use` at hand.
    pub pending: Vec<u32>,
    /// The table in `lead` that the running module uses, or NONE.
    lead_of: u32,
    /// Comments that stand before a module. Sass repeats them for each later
    /// `@use` that shares the table, and one is shared with every module that
    /// starts to load after it was created.
    lead: Vec<Vec<(u32, Vec<u32>)>>,
}

impl Modules {
    pub fn new() -> Self {
        Modules {
            all: vec![Module::default()],
            now: 0,
            caller: 0,
            config: Vec::new(),
            config_of: 0,
            configs: 0,
            any_stars: false,
            stars: Default::default(),
            marks: Vec::new(),
            importing: 0,
            pending: Vec::new(),
            lead_of: NONE,
            lead: Vec::new(),
        }
    }
}

impl Modules {
    /// The modules in an order where each comes before those it uses.
    pub fn users_first(&self) -> Vec<usize> {
        fn visit(all: &[Module], module: usize, seen: &mut [bool], order: &mut Vec<usize>) {
            if !std::mem::replace(&mut seen[module], true) {
                all[module].upstream.iter().for_each(|&up| visit(all, up as usize, seen, order));
                order.push(module);
            }
        }
        let mut order = Vec::with_capacity(self.all.len());
        visit(&self.all, 0, &mut vec![false; self.all.len()], &mut order);
        order.reverse();
        order
    }
}

impl<'a> Engine<'a> {
    pub fn enter_root(&mut self, entry: &str) {
        let path = self.strs.intern(entry);
        self.modules.all[0] = Module { path, loading: true, ..Module::default() };
    }

    // ---- loading --------------------------------------------------------

    pub fn use_module(&mut self, id: u32) -> R<()> {
        self.not_imported()?;
        let u = self.ast.uses[id as usize];
        let config = if u.with_len > 0 {
            let mut config = Vec::with_capacity(u.with_len as usize);
            for i in 0..u.with_len {
                let at = (u.with + i * 3) as usize;
                let v = self.expr(self.ast.extra[at + 1])?;
                config.push((self.ast.extra[at], self.unslash(v)));
            }
            self.modules.configs += 1;
            Some((self.modules.configs, config))
        } else {
            None
        };
        let (module, left) = self.load(u.url, config)?;
        if !left.is_empty() {
            return error("This variable was not declared with !default in the @used module.");
        }
        let now = self.modules.now;
        self.add_upstream(module);
        let m = &mut self.modules.all[now as usize];
        if u.name != NONE {
            m.uses.push((u.name, module));
            return Ok(());
        }
        if !m.stars.contains(&module) {
            m.stars.push(module);
        }
        self.modules.any_stars = true;
        self.modules.stars.iter_mut().for_each(|s| s.fill(UNKNOWN));
        self.memo_impure();
        self.memo.clear();
        for (member, sym, _) in self.exports(module) {
            if self.slots.known(now, member, sym).is_some_and(|own| self.defined(member, own)) {
                return error("This module and the new module both define a member of the same name.");
            }
        }
        Ok(())
    }

    fn not_imported(&self) -> R<()> {
        if self.modules.importing > 0 {
            return unsupported("@import of a file that uses modules");
        }
        Ok(())
    }

    fn add_upstream(&mut self, module: u32) {
        let up = &mut self.modules.all[self.modules.now as usize].upstream;
        if !up.contains(&module) {
            up.push(module);
        }
    }

    /// Runs the module unless it ran before. Returns it and the configuration
    /// that nothing used.
    fn load(&mut self, url: u32, config: Option<(u32, Vec<(u32, V)>)>) -> R<(u32, Vec<(u32, V)>)> {
        let text = self.strs.get(url);
        if text.starts_with("pkg:") || text.contains("://") {
            return unsupported("this kind of module URL");
        }
        let path = self.resolve(text, false)?;
        let id = self.strs.intern(&path);
        if let Some(at) = self.modules.all.iter().position(|m| m.path == id) {
            let m = &self.modules.all[at];
            if m.loading {
                return error("Module loop: this module is already being loaded.");
            }
            if let Some((of, config)) = config {
                if of != m.config_of && config.iter().any(|c| self.is_configurable(at as u32, c.0)) {
                    return error("This module was already loaded, so its configuration can't be changed.");
                }
                self.repeat_comments(at as u32)?;
                return Ok((at as u32, config));
            }
            self.repeat_comments(at as u32)?;
            return Ok((at as u32, Vec::new()));
        }
        let module = self.modules.all.len() as u32;
        let (of, config) = config.unwrap_or_default();
        self.modules.all.push(Module { path: id, loading: true, config_of: of, ..Module::default() });
        let was = std::mem::replace(&mut self.modules.config, config);
        let was_of = std::mem::replace(&mut self.modules.config_of, of);
        let now = std::mem::replace(&mut self.modules.now, module);
        self.mark(module);
        let lead_of = self.modules.lead_of;
        let pending = std::mem::take(&mut self.modules.pending);
        self.run_file(&path, module)?;
        let last = self.out.nodes[crate::out::ROOT as usize].last;
        let mine = last != NONE && (last >= self.modules.marks.last().unwrap().0 || !self.modules.pending.is_empty());
        let all = &self.modules.all;
        let prints = mine
            || self.modules.lead.get(self.modules.lead_of as usize).is_some_and(|l| !l.is_empty())
            || all[module as usize].upstream.iter().any(|&up| all[up as usize].prints);
        self.modules.all[module as usize].prints = prints;
        self.modules.lead_of = lead_of;
        self.modules.pending = pending;
        if prints && !self.modules.pending.is_empty() {
            if lead_of == NONE {
                self.modules.lead_of = self.modules.lead.len() as u32;
                self.modules.lead.push(Vec::new());
            }
            let comments = std::mem::take(&mut self.modules.pending);
            self.modules.lead[self.modules.lead_of as usize].push((module, comments));
        }
        self.mark(now);
        self.modules.now = now;
        self.modules.all[module as usize].loading = false;
        self.modules.config_of = was_of;
        let left = std::mem::replace(&mut self.modules.config, was);
        Ok((module, left))
    }

    /// Prints the comments that stand before a module that already ran.
    fn repeat_comments(&mut self, module: u32) -> R<()> {
        let table = self.modules.lead.get(self.modules.lead_of as usize);
        let Some((_, comments)) = table.and_then(|t| t.iter().find(|l| l.0 == module)) else { return Ok(()) };
        if !self.modules.pending.is_empty() {
            return unsupported("a comment before a module that already has comments");
        }
        for id in comments.clone() {
            let n = self.out.nodes[id as usize];
            self.out.add(crate::out::ROOT, n.kind, n.a, n.b);
        }
        self.ends_at(NONE);
        Ok(())
    }

    fn is_configurable(&self, module: u32, sym: u32) -> bool {
        self.modules.all[module as usize].configurable.contains(&sym)
            || self.slots.known(FORWARDED | module, Member::Var, sym).is_some_and(|slot| {
                let (owner, name) = self.slots.variable_names[slot as usize];
                self.modules.all[owner as usize].configurable.contains(&name)
            })
    }

    fn mark(&mut self, module: u32) {
        let at = self.out.nodes.len() as u32;
        match self.modules.marks.last_mut() {
            Some(last) if last.0 == at => last.1 = module,
            _ => self.modules.marks.push((at, module)),
        }
    }

    /// Whether `sym` passes `show` and `hide`.
    fn shows(&self, u: &Use, member: Member, sym: u32) -> bool {
        let sym = if member == Member::Var { sym | EXPR } else { sym };
        let listed = self.ast.extra[u.names as usize..(u.names + u.names_len) as usize].contains(&sym);
        !(u.show && !listed || u.hide && listed)
    }

    pub fn forward_module(&mut self, id: u32) -> R<()> {
        self.not_imported()?;
        let u = self.ast.uses[id as usize];
        // Our own configuration as the forwarded module names its variables.
        let mut below: Vec<(u32, V)> = Vec::new();
        let mut origin: Vec<(u32, u32)> = Vec::new();
        for (sym, v) in self.modules.config.clone() {
            if !self.shows(&u, Member::Var, sym) {
                continue;
            }
            let inner = match u.name {
                NONE => sym,
                prefix => match self.strs.get(sym).strip_prefix(self.strs.get(prefix)) {
                    Some(rest) => self.strs.intern(rest),
                    None => continue,
                },
            };
            below.push((inner, v));
            origin.push((inner, sym));
        }
        let mut of = self.modules.config_of;
        let mut own = Vec::new();
        let mut kept = Vec::new();
        if u.with_len > 0 {
            for i in 0..u.with_len {
                let at = (u.with + i * 3) as usize;
                let (sym, e, default) = (self.ast.extra[at], self.ast.extra[at + 1], self.ast.extra[at + 2] != 0);
                own.push(sym);
                let given = below.iter().position(|c| c.0 == sym);
                if default {
                    if let Some(at) = given {
                        // Taken over by this rule, so used up either way.
                        let outer = origin.iter().find(|o| o.0 == sym).unwrap().1;
                        self.modules.config.retain(|c| c.0 != outer);
                        origin.retain(|o| o.0 != sym);
                        if !matches!(below[at].1, V::Null) {
                            continue;
                        }
                    }
                } else {
                    kept.push(sym);
                }
                let v = self.expr(e)?;
                let v = self.unslash(v);
                match given {
                    Some(at) => below[at].1 = v,
                    None => below.push((sym, v)),
                }
            }
            self.modules.configs += 1;
            of = self.modules.configs;
        }
        let config = (!below.is_empty()).then_some((of, below));
        let (module, left) = self.load(u.url, config)?;
        let used = |inner: u32| !left.iter().any(|l| l.0 == inner);
        for (inner, sym) in origin {
            if used(inner) && !kept.contains(&inner) {
                self.modules.config.retain(|c| c.0 != sym);
            }
        }
        if own.iter().any(|&s| !used(s)) {
            return error("This variable was not declared with !default in the @used module.");
        }
        self.add_upstream(module);
        self.forward_members(module, &u)
    }

    fn forward_members(&mut self, module: u32, u: &Use) -> R<()> {
        let now = self.modules.now;
        let prefix = if u.name == NONE { "" } else { self.strs.get(u.name) };
        for (member, inner, slot) in self.exports(module) {
            let sym = if prefix.is_empty() {
                inner
            } else {
                let name = format!("{prefix}{}", self.strs.get(inner));
                self.strs.intern(&name)
            };
            if !self.shows(u, member, sym) {
                continue;
            }
            match self.slots.known(FORWARDED | now, member, sym) {
                Some(other) if other != slot => {
                    return error("Two forwarded modules both define a member of the same name.");
                }
                Some(_) => {}
                None => {
                    self.slots.alias(FORWARDED | now, member, sym, slot);
                    self.modules.all[now as usize].forwarded.push((member, sym, slot));
                }
            }
        }
        Ok(())
    }

    fn is_private(&self, sym: u32) -> bool {
        self.strs.get(sym).starts_with('-')
    }

    /// Whether a slot holds something now.
    fn defined(&self, member: Member, slot: u32) -> bool {
        match member {
            Member::Var => !matches!(self.slots.globals[slot as usize], V::Undef),
            Member::Function => self.slots.functions[slot as usize] != NONE,
            Member::Mixin => self.slots.mixins[slot as usize] != NONE,
        }
    }

    /// Every member that users of a module see.
    fn exports(&self, module: u32) -> Vec<(Member, u32, u32)> {
        let m = &self.modules.all[module as usize];
        let mut all: Vec<_> = self
            .slots
            .members_of(module)
            .iter()
            .copied()
            .filter(|&(member, sym, slot)| self.defined(member, slot) && !self.is_private(sym))
            .collect();
        for &(member, sym, slot) in &m.forwarded {
            let shadowed = self.slots.known(module, member, sym).is_some_and(|own| self.defined(member, own));
            if !shadowed && !self.is_private(sym) {
                all.push((member, sym, slot));
            }
        }
        all
    }

    /// The slot of one member that users of a module see.
    fn exported(&self, module: u32, member: Member, sym: u32) -> Option<u32> {
        if self.is_private(sym) {
            return None;
        }
        let own = self.slots.known(module, member, sym).filter(|&s| self.defined(member, s));
        own.or_else(|| self.slots.known(FORWARDED | module, member, sym))
    }

    // ---- references -----------------------------------------------------

    /// The slot that `ns.name` stands for.
    pub fn ns_target(&self, r: u32, member: Member) -> R<u32> {
        let n = self.ast.ns_refs[r as usize];
        let uses = &self.modules.all[n.module as usize].uses;
        let Some(&(_, module)) = uses.iter().find(|u| u.0 == n.ns) else {
            return error(format!("There is no module with the namespace \"{}\".", self.strs.get(n.ns)));
        };
        if let Some(slot) = self.exported(module, member, n.sym) {
            return Ok(slot);
        }
        error(match member {
            Member::Var => "Undefined variable.",
            Member::Function => "Undefined function.",
            Member::Mixin => "Undefined mixin.",
        })
    }

    /// The slot that a module used with `as *` supplies for a name that
    /// `module` does not define itself.
    #[cold]
    pub fn star_slot(&mut self, module: u32, member: Member, sym: u32, slot: u32) -> R<Option<u32>> {
        let table = &mut self.modules.stars[member as usize];
        if table.len() <= slot as usize {
            table.resize(slot as usize + 256, UNKNOWN);
        }
        let known = table[slot as usize];
        if known != UNKNOWN {
            return Ok(Some(known).filter(|&s| s != NONE));
        }
        let mut found = NONE;
        for &star in &self.modules.all[module as usize].stars {
            if let Some(s) = self.exported(star, member, sym) {
                if found != NONE && found != s {
                    return error("This member is available from multiple global modules.");
                }
                found = s;
            }
        }
        // A variable may still come to exist.
        if found != NONE || member != Member::Var {
            self.modules.stars[member as usize][slot as usize] = found;
        }
        Ok(Some(found).filter(|&s| s != NONE))
    }

    /// `star_slot` for a variable known only by its own slot.
    #[cold]
    pub fn star_variable(&mut self, slot: u32) -> R<Option<u32>> {
        let (module, sym) = self.slots.variable_names[slot as usize];
        self.star_slot(module, Member::Var, sym, slot)
    }

    /// The slot that an assignment sets. A module passes it on to the module
    /// it forwards the name from, even if it has such a variable itself.
    pub fn ns_assigned(&self, r: u32, slot: u32) -> u32 {
        let n = self.ast.ns_refs[r as usize];
        let uses = &self.modules.all[n.module as usize].uses;
        let module = uses.iter().find(|u| u.0 == n.ns).unwrap().1;
        self.slots.known(FORWARDED | module, Member::Var, n.sym).unwrap_or(slot)
    }

    #[cold]
    pub fn star_assigned(&mut self, slot: u32) -> R<u32> {
        let Some(found) = self.star_variable(slot)? else { return Ok(slot) };
        let (module, sym) = self.slots.variable_names[slot as usize];
        for &star in &self.modules.all[module as usize].stars {
            if self.slots.known(FORWARDED | star, Member::Var, sym).is_some_and(|s| s != found) {
                return unsupported("assigning a variable that hides a forwarded one");
            }
        }
        Ok(found)
    }

    /// A value `with` gives to a variable that is about to get its default.
    #[cold]
    pub fn take_configured(&mut self, slot: u32) -> Option<V> {
        let (_, sym) = self.slots.variable_names[slot as usize];
        let at = self.modules.config.iter().position(|c| c.0 == sym)?;
        let (_, v) = self.modules.config.remove(at);
        (!matches!(v, V::Null)).then_some(v)
    }
}
