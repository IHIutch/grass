//! Which module printed what. Each has its own root, like the stylesheets of
//! modules in Dart Sass, and they are put together at the end or where
//! `load-css()` wants them. The comments before a `@use` go along with the
//! module it loads, the imports of all modules come first, and an `@extend`
//! only reaches the modules that its own uses.

use super::out::{Kind, Out, ROOT};
use crate::values::*;

/// The modules whose CSS goes together, and how they use each other, which
/// decides how far an `@extend` reaches.
pub struct ModuleGraph<'m> {
    /// Output nodes from this one on belong to this module.
    pub marks: &'m [(u32, u32)],
    /// The modules that each module uses.
    pub upstream: Vec<&'m [u32]>,
    /// Those that take part, each before the ones it uses.
    pub users_first: Vec<usize>,
    /// Whether more may follow, so that an `@extend` need not have a target.
    pub so_far: bool,
}

struct Module {
    root: u32,
    /// Whether it or a module it uses prints something, as Sass counts it.
    prints: bool,
    /// Whether one of these has an `@extend`.
    extends: bool,
    /// Modules it uses or forwards, in order. Some come twice.
    upstream: Vec<u32>,
    /// The comments before each of them that was new.
    comments: Vec<(u32, Vec<u32>)>,
}

/// The root that is being printed to.
struct Top {
    root: u32,
    /// The last node that has only comments and imports before it, or NONE.
    front: u32,
    /// Later imports, which go behind that one.
    late: Vec<u32>,
    /// The modules that an imported file uses, if this is the root of one.
    used: Option<Vec<u32>>,
}

/// What an imported file printed that uses modules, and these.
pub struct Part {
    pub nodes: Vec<u32>,
    pub used: Vec<u32>,
}

impl Module {
    fn new(root: u32) -> Module {
        Module { root, prints: false, extends: false, upstream: Vec::new(), comments: Vec::new() }
    }
}

impl Top {
    fn new(root: u32) -> Top {
        Top { root, front: NONE, late: Vec::new(), used: None }
    }
}

pub struct Modules {
    all: Vec<Module>,
    /// The module whose top level is running.
    now: u32,
    /// Output nodes from this one on belong to this module.
    marks: Vec<(u32, u32)>,
    top: Top,
    /// Modules that wait while another one loads, and their roots.
    waiting: Vec<(u32, Top)>,
}

/// CSS that is ready to print: nodes, and the modules they come from as
/// `ModuleGraph` wants them.
pub struct Combined {
    pub nodes: Vec<u32>,
    pub users_first: Vec<usize>,
    pub extends: bool,
}

impl Modules {
    /// With the module of the entry file, which is module 0.
    pub fn new() -> Self {
        let all = vec![Module::new(ROOT)];
        Modules { all, now: 0, marks: vec![(0, 0)], top: Top::new(ROOT), waiting: Vec::new() }
    }

    /// The module of the entry file starts again. The next output node is `at`.
    pub fn start_over(&mut self, at: u32) {
        self.all[0] = Module::new(ROOT);
        (self.now, self.top) = (0, Top::new(ROOT));
        self.waiting.clear();
        self.mark(at, 0);
    }

    pub fn now(&self) -> u32 {
        self.now
    }

    /// The root that is being printed to.
    pub fn root(&self) -> u32 {
        self.top.root
    }

    /// The imports that wait for their place.
    pub fn late(&self) -> &[u32] {
        &self.top.late
    }

    /// The root of a module that ran in an earlier compile.
    pub fn root_of(&self, module: u32) -> Option<u32> {
        self.all.get(module as usize).map(|m| m.root)
    }

    /// Starts a module, which prints to this root. The next output node is `at`.
    pub fn enter(&mut self, module: u32, root: u32, at: u32) {
        if module as usize == self.all.len() {
            self.all.push(Module::new(root));
        } else {
            self.all[module as usize] = Module::new(root);
        }
        self.mark(at, module);
        let top = std::mem::replace(&mut self.top, Top::new(root));
        self.waiting.push((std::mem::replace(&mut self.now, module), top));
    }

    /// Ends the module. The next output node is `at`.
    pub fn leave(&mut self, out: &mut Out, at: u32) {
        self.end_top(out);
        let m = &self.all[self.now as usize];
        let prints =
            out.nodes[m.root as usize].first != NONE || m.upstream.iter().any(|&m| self.all[m as usize].prints);
        self.all[self.now as usize].prints = prints;
        let (now, top) = self.waiting.pop().expect("a module waits");
        (self.now, self.top) = (now, top);
        self.mark(at, now);
    }

    /// Puts late imports in their place.
    fn end_top(&mut self, out: &mut Out) {
        for node in std::mem::take(&mut self.top.late) {
            out.insert_after(self.top.root, self.top.front, node);
            self.top.front = node;
        }
    }

    /// The running module prints to another root until `end_part`, because it
    /// imports a file that uses modules.
    pub fn start_part(&mut self, root: u32) {
        let top = Top { used: Some(Vec::new()), ..Top::new(root) };
        self.waiting.push((self.now, std::mem::replace(&mut self.top, top)));
    }

    pub fn in_part(&self) -> bool {
        self.top.used.is_some()
    }

    pub fn end_part(&mut self, out: &mut Out) -> Part {
        self.end_top(out);
        let nodes = out.children(self.top.root).collect();
        let top = self.waiting.pop().expect("a module waits").1;
        let used = std::mem::replace(&mut self.top, top).used.expect("a part ends");
        Part { nodes, used }
    }

    /// The comments so far stand before `module`, which just ran.
    pub fn comments_before(&mut self, out: &mut Out, module: u32) {
        let root = self.top.root;
        if !self.all[module as usize].prints {
            return;
        }
        self.all[self.now as usize].comments.push((module, out.children(root).collect()));
        out.take_children(root);
        self.top.front = NONE;
    }

    /// Notes that the running module uses `module`. If it is a file that it
    /// imports, that does not count for the module as a whole.
    pub fn uses(&mut self, module: u32) {
        let up = self.top.used.as_mut().unwrap_or(&mut self.all[self.now as usize].upstream);
        up.push(module);
    }

    /// Notes that the running module has an `@extend`.
    pub fn extends(&mut self) {
        self.all[self.now as usize].extends = true;
    }

    // ---- imports --------------------------------------------------------

    /// Notes a comment at the root, where `before` was the last node.
    pub fn comment(&mut self, node: u32, before: u32) {
        if self.takes_import(before) {
            self.top.front = node;
        }
    }

    /// Whether an import can still go to the end of the root, after `last`.
    pub fn takes_import(&self, last: u32) -> bool {
        self.top.front == last
    }

    /// Notes an import at the root. A late one has no place in the tree yet.
    pub fn import(&mut self, node: u32, late: bool) {
        if late {
            self.top.late.push(node);
        } else {
            self.top.front = node;
        }
    }

    // ---- putting them together ------------------------------------------

    fn mark(&mut self, at: u32, module: u32) {
        match self.marks.last_mut() {
            // Nothing was printed in between.
            Some(last) if last.0 == at => last.1 = module,
            _ => self.marks.push((at, module)),
        }
    }

    /// Ends the module of the entry file.
    pub fn end(&mut self, out: &mut Out) {
        self.end_top(out);
    }

    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// The CSS of a module and of those it uses.
    pub fn combined(&self, out: &Out, module: u32) -> Combined {
        let mut all = Combining::new(self, out);
        all.visit(module);
        all.done()
    }

    /// The same for several modules, without the comments before them.
    pub fn combined_all(&self, out: &Out, modules: &[u32]) -> Combined {
        let mut all = Combining::new(self, out);
        for &module in modules.iter().filter(|&&m| self.all[m as usize].prints) {
            all.visit(module);
        }
        all.done()
    }

    pub fn graph(&self, users_first: Vec<usize>) -> ModuleGraph<'_> {
        ModuleGraph {
            marks: &self.marks,
            upstream: self.all.iter().map(|m| &m.upstream[..]).collect(),
            users_first,
            so_far: false,
        }
    }

    /// The running module while it still runs.
    pub fn so_far(&self) -> ModuleGraph<'_> {
        ModuleGraph { so_far: true, ..self.graph(vec![self.now() as usize]) }
    }
}

struct Combining<'m> {
    modules: &'m Modules,
    out: &'m Out,
    /// The imports and the comments among them, and what follows.
    front: Vec<u32>,
    rest: Vec<u32>,
    seen: Vec<bool>,
    order: Vec<usize>,
}

impl<'m> Combining<'m> {
    fn new(modules: &'m Modules, out: &'m Out) -> Self {
        let seen = vec![false; modules.all.len()];
        Combining { modules, out, front: Vec::new(), rest: Vec::new(), seen, order: Vec::new() }
    }

    fn visit(&mut self, module: u32) {
        if std::mem::replace(&mut self.seen[module as usize], true) {
            return;
        }
        let m = &self.modules.all[module as usize];
        for (i, &up) in m.upstream.iter().enumerate().filter(|(_, up)| self.modules.all[**up as usize].prints) {
            if let Some((_, comments)) = m.comments.iter().find(|c| c.0 == up && !m.upstream[..i].contains(&up)) {
                if self.rest.is_empty() { &mut self.front } else { &mut self.rest }.extend(comments);
            }
            self.visit(up);
        }
        self.order.push(module as usize);
        let start = self.rest.len();
        self.rest.extend(self.out.children(m.root));
        let kind = |node: &u32| self.out.nodes[*node as usize].kind;
        let own = &self.rest[start..];
        let end = own.iter().position(|n| !matches!(kind(n), Kind::Import | Kind::Comment)).unwrap_or(own.len());
        let imports = own[..end].iter().rposition(|n| kind(n) == Kind::Import).map_or(0, |i| i + 1);
        self.front.extend(self.rest.drain(start..start + imports));
    }

    fn done(mut self) -> Combined {
        self.front.append(&mut self.rest);
        self.order.reverse();
        let extends = self.order.iter().any(|&m| self.modules.all[m].extends);
        Combined { nodes: self.front, users_first: self.order, extends }
    }
}
