//! Which module printed what. Sass prints the comments before a `@use` along
//! with the module it loads, and an `@extend` only reaches the modules that
//! its own uses.

use crate::values::*;

/// How modules use each other, which decides how far an `@extend` reaches.
pub struct ModuleGraph {
    /// Output nodes from this one on belong to this module.
    pub marks: Vec<(u32, u32)>,
    /// The modules each module uses.
    pub upstream: Vec<Vec<u32>>,
    /// Every module before those it uses.
    pub users_first: Vec<usize>,
}

#[derive(Default)]
struct Module {
    /// Whether it or a module it uses prints something, as Sass counts it.
    prints: bool,
    /// Modules it uses or forwards, in order, each once.
    upstream: Vec<u32>,
}

pub struct Modules {
    all: Vec<Module>,
    /// The module whose top level is running.
    now: u32,
    /// Output nodes from this one on belong to this module.
    marks: Vec<(u32, u32)>,
    /// Comments that the running module printed before the `@use` at hand.
    pending: Vec<u32>,
    /// The table in `lead` that the running module uses, or NONE.
    lead_of: u32,
    /// Comments that stand before a module. Sass repeats them for each later
    /// `@use` that shares the table, and one is shared with every module that
    /// starts to load after it was created.
    lead: Vec<Vec<(u32, Vec<u32>)>>,
    waiting: Vec<Waiting>,
}

/// A module that waits while another one loads.
struct Waiting {
    now: u32,
    lead_of: u32,
    pending: Vec<u32>,
}

impl Modules {
    /// With the module of the entry file, which is module 0.
    pub fn new() -> Self {
        Modules {
            all: vec![Module::default()],
            now: 0,
            marks: Vec::new(),
            pending: Vec::new(),
            lead_of: NONE,
            lead: Vec::new(),
            waiting: Vec::new(),
        }
    }

    pub fn now(&self) -> u32 {
        self.now
    }

    /// Starts the next module. Its output starts at node `at`.
    pub fn enter(&mut self, at: u32) {
        self.all.push(Module::default());
        let module = self.all.len() as u32 - 1;
        self.mark(at, module);
        self.waiting.push(Waiting {
            now: std::mem::replace(&mut self.now, module),
            lead_of: self.lead_of,
            pending: std::mem::take(&mut self.pending),
        });
    }

    /// Ends the module. Output goes on at node `at`; `last` is the last node
    /// at the top level.
    pub fn leave(&mut self, at: u32, last: u32) {
        let waiting = self.waiting.pop().expect("a module waits");
        let module = self.now;
        let mine = last != NONE && (last >= self.marks.last().unwrap().0 || !self.pending.is_empty());
        let prints = mine
            || self.lead.get(self.lead_of as usize).is_some_and(|l| !l.is_empty())
            || self.all[module as usize].upstream.iter().any(|&up| self.all[up as usize].prints);
        self.all[module as usize].prints = prints;
        self.lead_of = waiting.lead_of;
        self.pending = waiting.pending;
        if prints && !self.pending.is_empty() {
            if self.lead_of == NONE {
                self.lead_of = self.lead.len() as u32;
                self.lead.push(Vec::new());
            }
            let comments = std::mem::take(&mut self.pending);
            self.lead[self.lead_of as usize].push((module, comments));
        }
        self.now = waiting.now;
        self.mark(at, self.now);
    }

    /// Notes that the running module uses `module`.
    pub fn uses(&mut self, module: u32) {
        let up = &mut self.all[self.now as usize].upstream;
        if !up.contains(&module) {
            up.push(module);
        }
    }

    /// Notes a comment at the top level.
    pub fn comment(&mut self, node: u32) {
        self.pending.push(node);
    }

    /// The comments that stand before a module that already ran.
    pub fn comments_before(&self, module: u32) -> R<Vec<u32>> {
        let table = self.lead.get(self.lead_of as usize);
        let Some((_, comments)) = table.and_then(|t| t.iter().find(|l| l.0 == module)) else { return Ok(Vec::new()) };
        if !self.pending.is_empty() {
            return unsupported("a comment before a module that already has comments");
        }
        Ok(comments.clone())
    }

    fn mark(&mut self, at: u32, module: u32) {
        match self.marks.last_mut() {
            Some(last) if last.0 == at => last.1 = module,
            _ => self.marks.push((at, module)),
        }
    }

    /// The modules in an order where each comes before those it uses.
    fn users_first(&self) -> Vec<usize> {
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

    pub fn graph(&self) -> ModuleGraph {
        ModuleGraph {
            marks: self.marks.clone(),
            upstream: self.all.iter().map(|m| m.upstream.clone()).collect(),
            users_first: self.users_first(),
        }
    }
}
