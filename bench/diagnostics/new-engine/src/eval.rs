//! Runs statements and expressions. Local variables live in slots of one
//! stack. Function results are remembered by function and argument ids, with
//! the versions of the globals each run read.

use crate::ast::*;
use crate::base::*;
use crate::out::{Kind, ROOT};
use crate::parse::Parser;
use crate::value::*;
use crate::Engine;

/// Tags in a function slot and in `V::Func`; no tag means a callable id.
pub const BUILTIN: u32 = 1 << 31;
pub const PLAIN: u32 = 1 << 30;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Member {
    Var,
    Function,
    Mixin,
}

/// Global names to slots, and what each slot holds now.
pub struct Slots {
    table: Vec<(u64, u32)>,
    count: usize,
    /// Shortcut for the first module: string id to slot, per kind of member.
    direct: [Col<u32>; 3],
    pub globals: Vec<V>,
    /// Bumped when a global changes.
    versions: Vec<u32>,
    pub functions: Vec<u32>,
    pub mixins: Vec<u32>,
    /// Module and name of each global.
    pub variable_names: Vec<(u32, u32)>,
    /// What each module other than the first names itself.
    members: Vec<Vec<(Member, u32, u32)>>,
}

impl Slots {
    pub fn new() -> Self {
        Slots {
            table: vec![(0, NONE); 16],
            count: 0,
            direct: [Col::new(NONE), Col::new(NONE), Col::new(NONE)],
            globals: Vec::with_capacity(2048),
            versions: Vec::with_capacity(2048),
            functions: Vec::with_capacity(256),
            mixins: Vec::with_capacity(256),
            variable_names: Vec::with_capacity(2048),
            members: Vec::new(),
        }
    }

    pub fn members_of(&self, module: u32) -> &[(Member, u32, u32)] {
        self.members.get(module as usize).map_or(&[], |m| m)
    }

    fn add_member(&mut self, module: u32, member: Member, sym: u32, slot: u32) {
        if module == 0 {
            self.direct[member as usize].set(sym, slot);
            return;
        }
        if self.members.len() <= module as usize {
            self.members.resize(module as usize + 1, Vec::new());
        }
        self.members[module as usize].push((member, sym, slot));
    }

    /// The slot for a name, or `Err` with the place to add it.
    fn find(&self, key: u64) -> Result<u32, usize> {
        let mask = self.table.len() - 1;
        let mut at = mix(key, 7) as usize & mask;
        loop {
            let (k, slot) = self.table[at];
            if slot == NONE {
                return Err(at);
            }
            if k == key {
                return Ok(slot);
            }
            at = (at + 1) & mask;
        }
    }

    fn insert(&mut self, at: usize, key: u64, slot: u32) {
        self.table[at] = (key, slot);
        self.count += 1;
        if self.count * 2 > self.table.len() {
            let old = std::mem::take(&mut self.table);
            self.table = vec![(0, NONE); old.len() * 2];
            for (k, s) in old {
                if s != NONE {
                    let at = self.find(k).unwrap_err();
                    self.table[at] = (k, s);
                }
            }
        }
    }

    pub fn key(module: u32, member: Member, sym: u32) -> u64 {
        u64::from(module) << 34 | (member as u64) << 32 | u64::from(sym)
    }

    pub fn known(&self, module: u32, member: Member, sym: u32) -> Option<u32> {
        self.find(Self::key(module, member, sym)).ok()
    }

    /// Makes a name an alias of an existing slot.
    pub fn alias(&mut self, module: u32, member: Member, sym: u32, slot: u32) {
        let key = Self::key(module, member, sym);
        if let Err(at) = self.find(key) {
            self.insert(at, key, slot);
        }
    }
}

/// A content block with the frame it was written in.
#[derive(Clone, Copy)]
struct Content {
    block: u32,
    base: usize,
    outer: u32,
}

/// Everything about the point the program has reached.
pub struct Run {
    stack: Vec<V>,
    base: usize,
    ret: V,
    contents: Vec<Content>,
    content: u32,
    /// Output node that receives children.
    parent: u32,
    /// Output node of the current rule; copies of it name this one.
    rule_node: u32,
    /// The rule's selector ignoring `@at-root`.
    outer_rule: u32,
    pub media: u32,
    media_sources: Vec<u32>,
    in_function: u32,
    in_keyframes: bool,
    in_at_rule: bool,
    prefix: String,
    /// Where the last output statement ended, for trailing comments. NONE
    /// when not known.
    last_end: u32,
    /// `last_end` is the opening brace of the parent, which has no child yet.
    at_open: bool,
    file: u32,
    depth: u32,
    /// Files by path and module: statements and slots.
    parsed: Vec<(u32, u32, Block, u32)>,
    /// Source text of every file, by its offset in the whole program.
    sources: Vec<(u32, &'static str)>,
}

impl Run {
    pub fn new() -> Self {
        Run {
            stack: Vec::with_capacity(4096),
            base: 0,
            ret: V::Null,
            contents: Vec::with_capacity(64),
            content: NONE,
            parent: ROOT,
            rule_node: NONE,
            outer_rule: NONE,
            media: NONE,
            media_sources: Vec::new(),
            in_function: 0,
            in_keyframes: false,
            in_at_rule: false,
            prefix: String::new(),
            last_end: NONE,
            at_open: false,
            file: NONE,
            depth: 0,
            parsed: Vec::new(),
            sources: Vec::new(),
        }
    }
}

struct Entry {
    hash: u64,
    callable: u32,
    args: u32,
    args_len: u32,
    deps: u32,
    deps_len: u32,
    /// The last moment every dependency was known to be unchanged.
    epoch: u32,
    result: V,
}

pub struct Memo {
    table: Vec<u32>,
    entries: Vec<Entry>,
    args: Vec<V>,
    /// (global slot, version)
    deps: Vec<(u32, u32)>,
    /// Globals read by the functions running now.
    reads: Vec<u32>,
    /// Per global: the run that last recorded a read of it.
    seen: Vec<u32>,
    stamp: u32,
    stamps: u32,
    /// Counts events that make a result unsafe to remember.
    pub impure: u32,
    /// Moves when any global changes.
    epoch: u32,
}

impl Memo {
    pub fn new() -> Self {
        Memo {
            table: vec![NONE; 1 << 12],
            entries: Vec::with_capacity(1024),
            args: Vec::with_capacity(2048),
            deps: Vec::with_capacity(1024),
            reads: Vec::with_capacity(256),
            seen: Vec::new(),
            stamp: 0,
            stamps: 0,
            impure: 0,
            epoch: 0,
        }
    }

    pub fn clear(&mut self) {
        if !self.entries.is_empty() {
            self.table.fill(NONE);
            self.entries.clear();
            self.args.clear();
            self.deps.clear();
        }
    }
}

/// The identity of a value: same bits, same value.
#[inline]
pub fn bits(v: V) -> (u64, u64) {
    match v {
        V::Undef => (0, 0),
        V::Null => (1, 0),
        V::Bool(b) => (2, u64::from(b)),
        V::Num(u, n) => (3 | u64::from(u) << 8, n.to_bits()),
        V::Slash(i) => (4, u64::from(i)),
        V::Str(q, i) => (5 | u64::from(q) << 8, u64::from(i)),
        V::Color(i) => (6, u64::from(i)),
        V::List(i) => (7, u64::from(i)),
        V::Map(i) => (8, u64::from(i)),
        V::Calc(i) => (9, u64::from(i)),
        V::CalcOp(i) => (10, u64::from(i)),
        V::Func(i) => (11, u64::from(i)),
        V::Mixin(i) => (12, u64::from(i)),
    }
}

#[inline]
pub fn truthy(v: V) -> bool {
    !matches!(v, V::Null | V::Bool(false))
}

/// Arguments collected the slow way: positional values and (name, value).
#[derive(Default)]
pub struct ArgList {
    pub pos: Vec<V>,
    pub named: Vec<(u32, V)>,
    /// The separator of the list they came from.
    pub sep: Option<Sep>,
}

const MAX_DEPTH: u32 = 400;

impl<'a> Engine<'a> {
    // ---- slots ----------------------------------------------------------

    #[inline]
    pub fn global_slot(&mut self, module: u32, sym: u32) -> u32 {
        if module == 0 {
            let slot = self.slots.direct[Member::Var as usize].get(sym);
            if slot != NONE {
                return slot;
            }
        }
        self.global_slot_in(module, sym)
    }

    fn global_slot_in(&mut self, module: u32, sym: u32) -> u32 {
        let key = Slots::key(module, Member::Var, sym);
        match self.slots.find(key) {
            Ok(slot) => slot,
            Err(at) => {
                let slot = self.slots.globals.len() as u32;
                self.slots.globals.push(V::Undef);
                self.slots.versions.push(0);
                self.slots.variable_names.push((module, sym));
                self.memo.seen.push(NONE);
                self.slots.insert(at, key, slot);
                self.slots.add_member(module, Member::Var, sym, slot);
                slot
            }
        }
    }

    #[inline]
    pub fn function_slot(&mut self, module: u32, sym: u32) -> u32 {
        if module == 0 {
            let slot = self.slots.direct[Member::Function as usize].get(sym);
            if slot != NONE {
                return slot;
            }
        }
        self.function_slot_in(module, sym)
    }

    fn function_slot_in(&mut self, module: u32, sym: u32) -> u32 {
        let key = Slots::key(module, Member::Function, sym);
        match self.slots.find(key) {
            Ok(slot) => slot,
            Err(at) => {
                let slot = self.slots.functions.len() as u32;
                self.slots.functions.push(NONE);
                self.slots.insert(at, key, slot);
                self.slots.add_member(module, Member::Function, sym, slot);
                slot
            }
        }
    }

    #[inline]
    pub fn mixin_slot(&mut self, module: u32, sym: u32) -> u32 {
        if module == 0 {
            let slot = self.slots.direct[Member::Mixin as usize].get(sym);
            if slot != NONE {
                return slot;
            }
        }
        self.mixin_slot_in(module, sym)
    }

    fn mixin_slot_in(&mut self, module: u32, sym: u32) -> u32 {
        let key = Slots::key(module, Member::Mixin, sym);
        match self.slots.find(key) {
            Ok(slot) => slot,
            Err(at) => {
                let slot = self.slots.mixins.len() as u32;
                self.slots.mixins.push(NONE);
                self.slots.insert(at, key, slot);
                self.slots.add_member(module, Member::Mixin, sym, slot);
                slot
            }
        }
    }

    #[inline]
    pub fn set_global(&mut self, slot: u32, v: V) {
        let old = std::mem::replace(&mut self.slots.globals[slot as usize], v);
        if bits(old) != bits(v) {
            self.slots.versions[slot as usize] += 1;
            self.memo.epoch += 1;
        }
        if self.run.in_function > 0 {
            self.memo.impure += 1;
        }
    }

    #[inline]
    fn read_global(&mut self, slot: u32) -> V {
        if self.run.in_function > 0 && self.memo.seen[slot as usize] != self.memo.stamp {
            self.memo.seen[slot as usize] = self.memo.stamp;
            self.memo.reads.push(slot);
        }
        self.slots.globals[slot as usize]
    }

    // ---- files ----------------------------------------------------------

    pub fn compile(&mut self, entry: &str) -> R<String> {
        self.intern_fixed();
        if !self.tree.files.contains_key(entry) {
            return error(format!("no such file: {entry}"));
        }
        if !entry.ends_with(".scss") {
            return unsupported(format!("compiling {entry}"));
        }
        self.enter_root(entry);
        self.run_file(entry, 0)?;
        self.finish()
    }

    pub fn run_file(&mut self, path: &str, module: u32) -> R<()> {
        self.run.depth += 1;
        if self.run.depth > MAX_DEPTH {
            return error("This file is already being loaded.");
        }
        let id = self.strs.intern(path);
        let known = self.run.parsed.iter().find(|p| p.0 == id && p.1 == module);
        let (block, slots) = match known {
            Some(p) => (p.2, p.3),
            None => {
                let bytes: &'a [u8] = &self.tree.files[path];
                let Ok(src) = std::str::from_utf8(bytes) else {
                    return if bytes.starts_with(&[0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe]) {
                        unsupported("UTF-16")
                    } else {
                        error(format!("{path}: Invalid UTF-8."))
                    };
                };
                let base = self.run.sources.last().map_or(0, |s| s.0 + s.1.len() as u32 + 1);
                // SAFETY: the text lives in `self.tree`, which outlives the
                // engine; `sources` never leaves it.
                let kept: &'static str = unsafe { std::mem::transmute::<&str, &'static str>(src) };
                self.run.sources.push((base, kept));
                let (block, slots) = Parser::new(self, src, module, base).file().map_err(|mut e| {
                    e.message = format!("{path}: {}", e.message);
                    e
                })?;
                self.run.parsed.push((id, module, block, slots));
                (block, slots)
            }
        };
        let file = std::mem::replace(&mut self.run.file, id);
        let base = self.run.base;
        let new_base = self.run.stack.len();
        self.run.stack.resize(new_base + slots as usize, V::Undef);
        self.run.base = new_base;
        self.exec(block)?;
        self.run.stack.truncate(new_base);
        self.run.base = base;
        self.run.file = file;
        self.run.depth -= 1;
        Ok(())
    }

    /// Finds the file that `@import "url"` or `@use "url"` names in the
    /// current file.
    pub fn resolve(&self, url: &str, import: bool) -> R<String> {
        let from = self.strs.get(self.run.file);
        let dir = from.rfind('/').map_or("", |i| if i == 0 { "/" } else { &from[..i] });
        if let Some(found) = self.resolve_in(dir, url, import)? {
            return Ok(found);
        }
        for dir in self.load_paths {
            if let Some(found) = self.resolve_in(dir, url, import)? {
                return Ok(found);
            }
        }
        error(format!("Can't find stylesheet to import: {url}"))
    }

    fn resolve_in(&self, dir: &str, url: &str, import: bool) -> R<Option<String>> {
        // Nothing to normalize: the directory of a known file and plain names.
        if dir.len() > 1 && !url.is_empty() && !url.starts_with('/') && !url.contains("//") && !url.contains("./") {
            let mut path = String::with_capacity(dir.len() + url.len() + 8);
            for part in [dir, "/", url] {
                path.push_str(part);
            }
            if let Some(found) = self.resolve_partial(&path, import)? {
                return Ok(Some(found));
            }
        }
        let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        for part in url.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.last().is_some_and(|p| *p != "..") {
                        parts.pop();
                    } else {
                        parts.push("..");
                    }
                }
                _ => parts.push(part),
            }
        }
        let root = if dir.starts_with('/') { "/" } else { "" };
        let path = format!("{root}{}", parts.join("/"));
        if let Some(found) = self.resolve_partial(&path, import)? {
            return Ok(Some(found));
        }
        if [".scss", ".sass", ".css"].iter().any(|e| path.ends_with(e)) {
            return Ok(None);
        }
        self.resolve_partial(&format!("{path}/index"), import)
    }

    fn resolve_partial(&self, path: &str, import: bool) -> R<Option<String>> {
        let at = path.rfind('/').map_or(0, |i| i + 1);
        let (dir, name) = path.split_at(at);
        if import && self.tree.import_only {
            let stem = name.rsplit_once('.').filter(|p| matches!(p.1, "scss" | "sass" | "css")).map_or(name, |p| p.0);
            for ext in ["scss", "sass", "css"] {
                let at = |prefix| self.tree.files.contains_key(&format!("{dir}{prefix}{stem}.import.{ext}"));
                if at("_") || at("") {
                    return unsupported("import-only files");
                }
            }
        }
        let exact = [".scss", ".sass", ".css"].iter().any(|e| name.ends_with(e));
        let mut buf = String::with_capacity(path.len() + 8);
        let mut find = |ext: &str| -> R<Option<String>> {
            let mut found = None;
            for prefix in ["_", ""] {
                buf.clear();
                for part in [dir, prefix, name, ext] {
                    buf.push_str(part);
                }
                if self.tree.files.contains_key(&buf) {
                    if found.is_some() {
                        return error("It's not clear which file to import.");
                    }
                    found = Some(buf.clone());
                }
            }
            Ok(found)
        };
        let found = if exact {
            find("")?
        } else {
            let scss = find(".scss")?;
            if find(".sass")?.is_some() {
                return unsupported(format!("the indented syntax ({path}.sass)"));
            }
            match scss {
                Some(f) => Some(f),
                None => find(".css")?,
            }
        };
        match &found {
            Some(f) if !f.ends_with(".scss") => unsupported(format!("importing {f}")),
            _ => Ok(found),
        }
    }

    // ---- statements -----------------------------------------------------

    /// Runs statements. True when `@return` ended them.
    pub fn exec(&mut self, block: Block) -> R<bool> {
        for i in block.start..block.start + block.len {
            match self.ast.stmts[i as usize] {
                Stmt::Decl(d) => self.declaration(d)?,
                Stmt::SetLocal(slot, e) => {
                    let v = self.operand(e)?;
                    let v = self.unslash(v);
                    self.set_local(slot, v);
                }
                Stmt::DefaultLocal(slot, e) => {
                    if matches!(self.local(slot), V::Null | V::Undef) {
                        let v = self.operand(e)?;
                        let v = self.unslash(v);
                        self.set_local(slot, v);
                    }
                }
                Stmt::SetGlobal(mut slot, e) => {
                    let v = self.operand(e)?;
                    let v = self.unslash(v);
                    slot = self.assigned_slot(slot)?;
                    self.set_global(slot, v);
                }
                Stmt::DefaultGlobal(mut slot, e, top) => {
                    if top && !self.modules.config.is_empty() {
                        if let Some(v) = self.take_configured(slot) {
                            let slot = self.assigned_slot(slot)?;
                            self.set_global(slot, v);
                            continue;
                        }
                    }
                    slot = self.assigned_slot(slot)?;
                    if matches!(self.slots.globals[slot as usize], V::Null | V::Undef) {
                        let v = self.operand(e)?;
                        let v = self.unslash(v);
                        self.set_global(slot, v);
                    }
                }
                Stmt::SetMaybe(id) => self.set_maybe(id)?,
                Stmt::Clear(slot) => self.set_local(slot, V::Undef),
                Stmt::Rule(sel, body, open, end) => self.style_rule(sel, body, open, end)?,
                Stmt::If(start, count) => {
                    for c in 0..count {
                        let at = (start + c * 3) as usize;
                        let cond = self.ast.extra[at];
                        if cond == NONE || truthy(self.expr(cond)?) {
                            let body = Block { start: self.ast.extra[at + 1], len: self.ast.extra[at + 2] };
                            if self.exec(body)? {
                                return Ok(true);
                            }
                            break;
                        }
                    }
                }
                Stmt::Include(call) => match self.include(call) {
                    Ok(()) => {}
                    Err(e) => return self.inside_of("@include", call, e),
                },
                Stmt::Return(e) => {
                    let v = self.operand(e)?;
                    self.run.ret = self.unslash(v);
                    return Ok(true);
                }
                Stmt::Each(id) => {
                    if self.each(id)? {
                        return Ok(true);
                    }
                }
                Stmt::For(id) => {
                    if self.for_loop(id)? {
                        return Ok(true);
                    }
                }
                Stmt::While(cond, body) => {
                    if self.numeric_loop(cond, body) {
                        continue;
                    }
                    while truthy(self.expr(cond)?) {
                        if self.exec(body)? {
                            return Ok(true);
                        }
                    }
                }
                Stmt::Content(call) => self.content(call)?,
                Stmt::Media(query, body) => self.media_rule(query, body)?,
                Stmt::Supports(cond, body) => {
                    let text = self.text_of(cond)?;
                    self.block_rule(Kind::Supports, text, body, false)?;
                }
                Stmt::At(name, value, body) => self.at_rule(name, value, body)?,
                Stmt::AtLeaf(name, value) => {
                    let text = self.at_text(name, value)?;
                    let parent = self.leaf_parent(self.run.parent);
                    self.run.parent = parent;
                    self.out.add(parent, Kind::AtLeaf, text, 0);
                    self.ends_at(NONE);
                }
                Stmt::AtRoot(sel, body) => self.at_root(sel, body)?,
                Stmt::Import(url) => {
                    let path = self.resolve(self.strs.get(url), true)?;
                    self.modules.importing += 1;
                    self.run_file(&path, self.modules.now)?;
                    self.modules.importing -= 1;
                }
                Stmt::CustomDecl(d) => self.custom_declaration(d)?,
                Stmt::NestedDecl(d, body) => {
                    if self.ast.decls[d as usize].value != NONE {
                        self.declaration(d)?;
                    }
                    self.check_declaration()?;
                    let name = self.text_of(self.ast.decls[d as usize].name)?;
                    let old = self.run.prefix.clone();
                    self.run.prefix = format!("{old}{}-", self.strs.get(name));
                    self.exec(body)?;
                    self.run.prefix = old;
                }
                Stmt::Comment(id) => self.comment(id)?,
                Stmt::Extend(text, optional) => {
                    let text = self.text_of(text)?;
                    self.add_extend(text, optional)?;
                }
                Stmt::Warn(e) | Stmt::Debug(e) => {
                    let v = self.operand(e)?;
                    if !matches!(v, V::Str(..)) && matches!(self.ast.stmts[i as usize], Stmt::Warn(_)) {
                        let mut text = Vec::new();
                        self.write(&mut text, v, false, true)?;
                    }
                    self.memo.impure += 1;
                }
                Stmt::Error(e) => {
                    let v = self.operand(e)?;
                    return error(self.inspect(v));
                }
                Stmt::DefineMixin(slot, id) => self.slots.mixins[slot as usize] = id,
                Stmt::DefineFunction(slot, id) => {
                    self.slots.functions[slot as usize] = id;
                    self.memo.clear();
                }
                Stmt::SetNs(r, e, default) => {
                    let slot = self.ns_target(r, Member::Var)?;
                    let slot = self.ns_assigned(r, slot);
                    if !default || matches!(self.read_global(slot), V::Null) {
                        let v = self.operand(e)?;
                        let v = self.unslash(v);
                        self.set_global(slot, v);
                    }
                }
                Stmt::Use(id) => self.use_module(id)?,
                Stmt::Forward(id) => self.forward_module(id)?,
            }
        }
        Ok(false)
    }

    /// The slot that an assignment to a global sets: that of a module used
    /// with `as *` if this module has none.
    #[inline]
    fn assigned_slot(&mut self, slot: u32) -> R<u32> {
        if self.modules.any_stars && matches!(self.slots.globals[slot as usize], V::Undef) {
            return self.star_assigned(slot);
        }
        Ok(slot)
    }

    #[inline]
    pub fn local(&self, slot: u32) -> V {
        self.run.stack[self.run.base + slot as usize]
    }
    #[inline]
    pub fn set_local(&mut self, slot: u32, v: V) {
        self.run.stack[self.run.base + slot as usize] = v;
    }

    fn set_maybe(&mut self, id: u32) -> R<()> {
        let m = self.ast.maybes[id as usize];
        let local = self.local(m.slot);
        let global = self.slots.globals[m.global as usize];
        if m.default {
            let now = if matches!(local, V::Undef) { self.variable(m.global)? } else { local };
            if !matches!(now, V::Undef | V::Null) {
                return Ok(());
            }
        }
        let v = self.expr(m.value)?;
        let v = self.unslash(v);
        if matches!(local, V::Undef) && m.flow && !matches!(global, V::Undef) {
            self.set_global(m.global, v);
        } else {
            self.set_local(m.slot, v);
        }
        Ok(())
    }

    fn each(&mut self, id: u32) -> R<bool> {
        let each = self.ast.eaches[id as usize];
        let v = self.expr(each.list)?;
        let slot = |e: &Self, i: u32| e.ast.extra[(each.vars + i) as usize];
        if let (V::Map(m), 2) = (v, each.vars_len) {
            for entry in self.maps[m as usize].entries() {
                let (a, b) = (slot(self, 0), slot(self, 1));
                self.set_local(a, self.unslash(entry.key));
                self.set_local(b, self.unslash(entry.value));
                if self.exec(each.body)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        let list = self.as_list(v);
        for &item in list.items() {
            if each.vars_len == 1 {
                let s = slot(self, 0);
                self.set_local(s, self.unslash(item));
            } else {
                let parts = self.as_list(item);
                for i in 0..each.vars_len {
                    let v = parts.items().get(i as usize).copied().unwrap_or(V::Null);
                    let s = slot(self, i);
                    self.set_local(s, self.unslash(v));
                }
            }
            if self.exec(each.body)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn for_loop(&mut self, id: u32) -> R<bool> {
        let f = self.ast.fors[id as usize];
        let from = self.expr(f.from)?;
        let (unit, from) = self.number(from, "")?;
        let to = self.expr(f.to)?;
        let (to_unit, mut to) = self.number(to, "")?;
        if to_unit != unit && unit != 0 && to_unit != 0 {
            let Some(factor) = self.unit_factor(to_unit, unit) else {
                return error("Incompatible units in @for.");
            };
            to *= factor;
        }
        let (Some(from), Some(to)) = (fuzzy_int(from), fuzzy_int(to)) else {
            return error("@for bounds must be integers.");
        };
        let step = if from > to { -1 } else { 1 };
        let mut count = (to - from).abs() + i64::from(f.inclusive);
        let mut i = from;
        while count > 0 {
            self.set_local(f.slot, V::Num(unit, i as f64));
            if self.exec(f.body)? {
                return Ok(true);
            }
            i += step;
            count -= 1;
        }
        Ok(false)
    }

    // ---- text -----------------------------------------------------------

    /// Evaluates a template and interns it.
    pub fn text_of(&mut self, t: Tpl) -> R<u32> {
        if t.len == 0 {
            return Ok(0);
        }
        let first = self.ast.extra[t.start as usize];
        if t.len == 1 && first & EXPR == 0 {
            return Ok(first);
        }
        self.template(t, false)
    }

    /// `raw` copies strings as they are instead of folding newlines.
    fn template(&mut self, t: Tpl, raw: bool) -> R<u32> {
        let mark = self.scratch.len();
        self.append_template(t, raw)?;
        Ok(self.scratch_done(mark))
    }

    fn append_template(&mut self, t: Tpl, raw: bool) -> R<()> {
        for i in t.start..t.start + t.len {
            let part = self.ast.extra[i as usize];
            if part & EXPR == 0 {
                put(&mut self.scratch, self.strs.get(part).as_bytes());
            } else {
                match self.operand(part & !EXPR)? {
                    V::Str(_, id) if raw => put(&mut self.scratch, self.strs.get(id).as_bytes()),
                    v => self.scratch_write(v, false)?,
                }
            }
        }
        Ok(())
    }

    /// Appends an expression as CSS without making a value of it first, for
    /// the kinds that would only build a string or list to print once.
    /// Reports whether it is blank, or None if the expression is another kind
    /// and was not evaluated.
    fn append_direct(&mut self, e: u32) -> R<Option<bool>> {
        if cfg!(feature = "no-direct-printing") {
            return Ok(None);
        }
        let mark = self.scratch.len();
        match self.ast.exprs[e as usize] {
            Expr::Text(false, t) => {
                self.append_template(t, true)?;
                let text = &self.scratch[mark..];
                if !plain_text(text) {
                    // SAFETY: only `str`s and ASCII are ever written.
                    let text = unsafe { String::from_utf8_unchecked(text.to_vec()) };
                    self.scratch.truncate(mark);
                    write_unquoted(&mut self.scratch, &text);
                }
                Ok(Some(self.scratch.len() == mark))
            }
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
                let sep: &[u8] = match l.sep {
                    Sep::Space => b" ",
                    Sep::Comma => b", ",
                    _ => return Ok(None),
                };
                if l.brackets || l.len == 0 {
                    return Ok(None);
                }
                let mut blank = true;
                for i in 0..l.len {
                    let at = self.scratch.len();
                    if !blank {
                        put(&mut self.scratch, sep);
                    }
                    let item = self.ast.extra[(l.start + i) as usize];
                    let empty = match self.append_direct(item)? {
                        Some(empty) => empty,
                        None => {
                            let v = self.operand(item)?;
                            let empty = self.is_blank(v);
                            if !empty {
                                self.scratch_write(v, true)?;
                            }
                            empty
                        }
                    };
                    if empty {
                        self.scratch.truncate(at);
                    }
                    blank &= empty;
                }
                Ok(Some(blank))
            }
            Expr::Call(c) => {
                let call = self.ast.calls[c as usize];
                let plain = !call.namespaced
                    && !self.modules.any_stars
                    && call.slot != NONE
                    && self.slots.functions[call.slot as usize] == NONE
                    && call.sym.wrapping_sub(crate::syms::FIRST_BUILTIN) as usize >= crate::builtins::BUILTINS.len()
                    && !self.strs.get(call.name).bytes().any(|b| b.is_ascii_uppercase());
                if !plain {
                    return Ok(None);
                }
                self.append_plain_call(call.name, &call.args)?;
                Ok(Some(false))
            }
            _ => Ok(None),
        }
    }

    /// Appends a value as CSS to the scratch text.
    #[inline]
    pub fn scratch_write(&mut self, v: V, quote: bool) -> R<()> {
        let mut out = std::mem::take(&mut self.scratch);
        self.write(&mut out, v, false, quote)?;
        self.scratch = out;
        Ok(())
    }

    /// Interns the scratch text after `mark` and removes it.
    #[inline]
    pub fn scratch_done(&mut self, mark: usize) -> u32 {
        // SAFETY: only `str`s and ASCII are ever written.
        let id = self.strs.intern(unsafe { std::str::from_utf8_unchecked(&self.scratch[mark..]) });
        self.scratch.truncate(mark);
        id
    }

    // ---- output statements ----------------------------------------------

    fn check_declaration(&self) -> R<()> {
        if self.rule == NONE && !self.run.in_at_rule && !self.run.in_keyframes {
            return error("Declarations may only be used within style rules.");
        }
        Ok(())
    }

    fn declaration(&mut self, id: u32) -> R<()> {
        self.check_declaration()?;
        let d = self.ast.decls[id as usize];
        let mark = self.scratch.len();
        self.append_template(d.name, false)?;
        let name_end = self.scratch.len();
        if let Some(blank) = self.append_direct(d.value)? {
            if blank {
                let custom = self.run.prefix.is_empty() && self.scratch[mark..name_end].starts_with(b"--");
                self.scratch.truncate(mark);
                return if custom { unsupported("an empty custom property") } else { Ok(()) };
            }
            self.print_declaration(mark, name_end, b": ", d.end);
            return Ok(());
        }
        let v = self.expr(d.value)?;
        if self.is_blank(v) && !self.as_map(v).is_some_and(|m| m.len == 0) {
            let custom = self.run.prefix.is_empty() && self.scratch[mark..name_end].starts_with(b"--");
            self.scratch.truncate(mark);
            return if custom { unsupported("an empty custom property") } else { Ok(()) };
        }
        self.scratch_write(v, true)?;
        self.print_declaration(mark, name_end, b": ", d.end);
        Ok(())
    }

    /// Prints the name and value that sit in the scratch text after `mark`.
    fn print_declaration(&mut self, mark: usize, name_end: usize, colon: &[u8], end: u32) {
        let node = self.text_node();
        let depth = self.out.nodes[node as usize].depth as usize;
        let n = &mut self.out.nodes[node as usize];
        let out = &mut self.out.text;
        if n.a != n.b {
            out.push(b'\n');
        }
        crate::out::indent(out, depth);
        put(out, self.run.prefix.as_bytes());
        put(out, &self.scratch[mark..name_end]);
        out.extend_from_slice(colon);
        put(out, &self.scratch[name_end..]);
        out.push(b';');
        n.b = out.len() as u32;
        self.scratch.truncate(mark);
        self.ends_at(end);
    }

    fn custom_declaration(&mut self, id: u32) -> R<()> {
        self.check_declaration()?;
        if !self.run.prefix.is_empty() {
            return error("Declarations whose names begin with \"--\" may not be nested.");
        }
        let d = self.ast.decls[id as usize];
        let Expr::Text(_, value) = self.ast.exprs[d.value as usize] else { unreachable!() };
        let mark = self.scratch.len();
        self.append_template(d.name, false)?;
        let name_end = self.scratch.len();
        self.append_template(value, true)?;
        let text = &self.scratch[name_end..];
        if text.is_empty() {
            return unsupported("an empty custom property");
        }
        if text.contains(&b'\n') {
            return unsupported("a custom property over several lines");
        }
        self.print_declaration(mark, name_end, b":", d.end);
        Ok(())
    }

    /// The text node the next declaration goes to: the last one if nothing
    /// was written since.
    fn text_node(&mut self) -> u32 {
        let parent = self.leaf_parent(self.run.parent);
        self.run.parent = parent;
        let last = self.out.nodes[parent as usize].last;
        let here = self.out.text.len() as u32;
        if last != NONE {
            let l = &self.out.nodes[last as usize];
            if l.kind == Kind::Text && l.b == here {
                return last;
            }
        }
        self.out.add(parent, Kind::Text, here, here)
    }

    /// Whether a comment starts on the line where the previous output ended.
    fn is_trailing(&self, c: &Comment) -> R<bool> {
        if !c.same_line {
            return Ok(false);
        }
        let last = self.run.last_end;
        if last == NONE {
            return unsupported("a comment on the same line as this statement");
        }
        let at = self.run.sources.partition_point(|s| s.0 <= c.start) - 1;
        let (base, text) = self.run.sources[at];
        let newline = |from: u32, to: u32| {
            text.as_bytes()[(from - base) as usize..(to - base) as usize].contains(&b'\n')
        };
        if last < base || last > base + text.len() as u32 {
            return Ok(false);
        }
        if last > c.start {
            if !newline(c.start, last) {
                return unsupported("a comment printed after later text of its own line");
            }
            return Ok(false);
        }
        let mut from = last;
        if self.run.at_open {
            // The nearest brace counts, even that of an `@include` block.
            let between = &text[(last - base) as usize..(c.start - base) as usize];
            from += between.rfind('{').map_or(0, |i| i as u32);
        }
        Ok(!newline(from, c.start))
    }

    pub fn ends_at(&mut self, offset: u32) {
        self.run.last_end = offset;
        self.run.at_open = false;
    }

    fn comment(&mut self, id: u32) -> R<()> {
        if self.run.in_function > 0 {
            return Ok(());
        }
        let c = self.ast.comments[id as usize];
        let text = self.text_of(c.text)?;
        let s = self.strs.get(text);
        let parent = self.leaf_parent(self.run.parent);
        self.run.parent = parent;
        let trailing = if self.out.nodes[parent as usize].last == NONE && !self.run.at_open && c.same_line {
            // First in a rule that is printed again. Its brace counts.
            let at = self.run.sources.partition_point(|s| s.0 <= c.start) - 1;
            let (base, text) = self.run.sources[at];
            let line = text[..(c.start - base) as usize].rsplit('\n').next().unwrap();
            if line.contains('{') {
                return unsupported("a comment after a rule on the line of the outer rule");
            }
            false
        } else {
            self.is_trailing(&c)?
        };
        if s.starts_with("/*# sourceMappingURL=") || s.starts_with("/*# sourceURL=") {
            return unsupported("source map comments");
        }
        let start = self.out.text.len() as u32;
        let node = self.out.add(parent, Kind::Comment, start, start);
        let depth = self.out.nodes[node as usize].depth as usize;
        self.out.nodes[node as usize].trailing = trailing;
        if parent == ROOT {
            self.modules.pending.push(node);
        }
        let out = &mut self.out.text;
        crate::out::indent(out, depth);
        let mut lines = s.split('\n');
        put(out, lines.next().unwrap().as_bytes());
        let rest: Vec<&str> = lines.collect();
        if !rest.is_empty() {
            let blank = |l: &str| l.bytes().all(|b| b == b' ' || b == b'\t');
            let min = rest
                .iter()
                .filter(|l| !blank(l))
                .map(|l| l.bytes().take_while(|b| matches!(b, b' ' | b'\t')).count())
                .min();
            let min = min.unwrap_or(0).min(c.column as usize);
            for (i, line) in rest.iter().enumerate() {
                if blank(line) {
                    if i + 1 == rest.len() {
                        out.push(b' ');
                    } else {
                        out.push(b'\n');
                    }
                    continue;
                }
                out.push(b'\n');
                crate::out::indent(out, depth);
                out.extend_from_slice(&line.as_bytes()[min..]);
            }
        }
        self.out.nodes[node as usize].b = self.out.text.len() as u32;
        self.ends_at(c.start + s.len() as u32);
        if c.text.len > 1 {
            self.ends_at(NONE);
        }
        Ok(())
    }

    fn style_rule(&mut self, sel: Tpl, body: Block, open: u32, end: u32) -> R<()> {
        if !self.run.prefix.is_empty() {
            return error("Style rules may not be used within nested declarations.");
        }
        let text = self.text_of(sel)?;
        if self.run.in_keyframes {
            return self.keyframe(text, body);
        }
        let parsed = self.parse_selector(text)?;
        let implicit = self.rule != NONE || self.run.outer_rule == NONE;
        let sel = self.resolve_selector(parsed, self.run.outer_rule, implicit)?;
        self.rule_with(sel, body, open, end)
    }

    fn rule_with(&mut self, sel: u32, body: Block, open: u32, end: u32) -> R<()> {
        let node = self.add_block(self.run.parent, Kind::Rule, sel, NONE, |e, n| e.is_rule_node(n))?;
        self.run.last_end = open;
        self.run.at_open = true;
        let parent = std::mem::replace(&mut self.run.parent, node);
        let rule = std::mem::replace(&mut self.rule, sel);
        let rule_node = std::mem::replace(&mut self.run.rule_node, node);
        let outer = std::mem::replace(&mut self.run.outer_rule, sel);
        self.exec(body)?;
        self.run.parent = parent;
        self.rule = rule;
        self.run.rule_node = rule_node;
        self.run.outer_rule = outer;
        self.ends_at(end);
        if rule == NONE {
            let last = self.out.nodes[parent as usize].last;
            if last != NONE {
                self.out.nodes[last as usize].group_end = true;
            }
        }
        Ok(())
    }

    fn keyframe(&mut self, text: u32, body: Block) -> R<()> {
        if self.out.nodes[self.run.parent as usize].kind == Kind::Keyframe {
            return error("Style rules may not be used within keyframe blocks.");
        }
        let mut names = Vec::new();
        for part in self.strs.get(text).split(',') {
            let part = part.trim();
            let lower = part.to_ascii_lowercase();
            if lower == "from" || lower == "to" {
                names.push(lower);
            } else if let Some(n) = part.strip_suffix('%') {
                if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                    return unsupported(format!("the keyframe selector {part}"));
                }
                names.push(part.to_owned());
            } else {
                return error("Expected \"to\" or \"from\".");
            }
        }
        let text = self.strs.intern(&names.join(", "));
        let node = self.add_block(self.run.parent, Kind::Keyframe, text, 0, |e, n| e.is_rule_node(n))?;
        let parent = std::mem::replace(&mut self.run.parent, node);
        self.ends_at(NONE);
        self.exec(body)?;
        self.run.parent = parent;
        self.ends_at(NONE);
        Ok(())
    }

    fn media_rule(&mut self, query: Tpl, body: Block) -> R<()> {
        if !self.run.prefix.is_empty() {
            return error("Media rules may not be used within nested declarations.");
        }
        let text = self.text_of(query)?;
        let mut list = self.parse_media(text)?;
        let mut sources = Vec::new();
        let outer = self.run.media;
        if outer != NONE {
            if let Some((merged, all)) = self.merge_media(outer, list, self.run.media_sources.clone()) {
                if merged == NONE {
                    return Ok(());
                }
                list = merged;
                sources = all;
            }
        }
        let text = self.media.texts[list as usize];
        let through = sources.clone();
        let node = self.add_block(self.run.parent, Kind::Media, text, list, |e, n| {
            let n = &e.out.nodes[n as usize];
            n.kind == Kind::Rule
                || n.kind == Kind::Media
                    && !through.is_empty()
                    && e.media.lists[n.b as usize].iter().all(|q| through.contains(&q.text))
        })?;
        let old_media = std::mem::replace(&mut self.run.media, list);
        let old_sources = std::mem::replace(&mut self.run.media_sources, sources);
        self.inside(node, body, true)?;
        self.run.media = old_media;
        self.run.media_sources = old_sources;
        Ok(())
    }

    /// Runs `body` in `node`, below a copy of the current rule if asked.
    fn inside(&mut self, node: u32, body: Block, copy_rule: bool) -> R<()> {
        let mut inner = node;
        if copy_rule && self.rule != NONE {
            inner = self.out.add(node, Kind::Rule, self.rule, self.run.rule_node);
        }
        let parent = std::mem::replace(&mut self.run.parent, inner);
        self.ends_at(NONE);
        self.exec(body)?;
        self.run.parent = parent;
        self.ends_at(NONE);
        Ok(())
    }

    fn block_rule(&mut self, kind: Kind, text: u32, body: Block, bare: bool) -> R<()> {
        if !self.run.prefix.is_empty() {
            return error("At-rules may not be used within nested declarations.");
        }
        let node = self.add_block(self.run.parent, kind, text, 0, |e, n| e.is_rule_node(n))?;
        self.inside(node, body, !bare)
    }

    fn at_text(&mut self, name: Tpl, value: Tpl) -> R<u32> {
        let name = self.text_of(name)?;
        let value = self.text_of(value)?;
        let value = self.strs.get(value).trim();
        if value.is_empty() {
            return Ok(name);
        }
        let text = format!("{} {value}", self.strs.get(name));
        Ok(self.strs.intern(&text))
    }

    fn at_rule(&mut self, name: Tpl, value: Tpl, body: Block) -> R<()> {
        let text = self.at_text(name, value)?;
        let name = self.text_of(name)?;
        let name = &self.strs.get(name)[1..];
        let keyframes = crate::sel::unvendor(name) == "keyframes";
        let was = (self.run.in_keyframes, self.run.in_at_rule);
        if keyframes {
            self.run.in_keyframes = true;
        } else {
            self.run.in_at_rule = true;
        }
        let bare = self.run.in_keyframes || name == "font-face";
        self.block_rule(Kind::At, text, body, bare)?;
        (self.run.in_keyframes, self.run.in_at_rule) = was;
        Ok(())
    }

    fn at_root(&mut self, sel: Tpl, body: Block) -> R<()> {
        let mut at = self.run.parent;
        while at != ROOT {
            let n = self.out.nodes[at as usize];
            if n.kind != Kind::Rule {
                return unsupported("@at-root inside an at-rule");
            }
            at = n.parent;
        }
        let parent = std::mem::replace(&mut self.run.parent, ROOT);
        let rule = std::mem::replace(&mut self.rule, NONE);
        let rule_node = std::mem::replace(&mut self.run.rule_node, NONE);
        if sel.len == 0 {
            self.exec(body)?;
        } else {
            let text = self.text_of(sel)?;
            let parsed = self.parse_selector(text)?;
            let sel = self.resolve_selector(parsed, self.run.outer_rule, self.run.outer_rule == NONE)?;
            self.rule_with(sel, body, NONE, NONE)?;
        }
        self.run.parent = parent;
        self.rule = rule;
        self.run.rule_node = rule_node;
        self.ends_at(NONE);
        Ok(())
    }

    /// The current rule's output node, for `@extend`.
    pub fn current_rule(&self) -> u32 {
        self.run.rule_node
    }

    // ---- calls ----------------------------------------------------------

    /// Adds the name of a call to an error that came out of it.
    #[cold]
    #[inline(never)]
    fn inside_of<T>(&self, what: &str, call: u32, mut e: Box<Error>) -> R<T> {
        if e.message.len() < 2000 {
            e.message.push_str(&format!("\n  in {what} {}", self.strs.get(self.ast.calls[call as usize].sym)));
        }
        Err(e)
    }

    fn enter(&mut self) -> R<()> {
        self.run.depth += 1;
        if self.run.depth > MAX_DEPTH {
            return unsupported("calls nested this deep");
        }
        Ok(())
    }

    /// Evaluates arguments into a new frame on top of the stack. Returns its
    /// base and how many slots the arguments fill.
    fn bind(&mut self, id: u32, args: &Args) -> R<(usize, usize)> {
        let decl = self.ast.callables[id as usize];
        let base = self.run.stack.len();
        let params = decl.params_len as usize;
        if args.rest != NONE || args.named_len > 0 || args.len as usize > params {
            let list = self.arg_list_of(args)?;
            return self.bind_list(id, base, list);
        }
        for i in args.start..args.start + args.len {
            let v = self.operand(self.ast.extra[i as usize])?;
            let v = self.unslash(v);
            self.run.stack.push(v);
        }
        self.run.stack.resize(base + params, V::Undef);
        if decl.rest {
            let v = self.arg_list(&[], Sep::Comma, false, NO_KEYWORDS);
            self.run.stack.push(v);
        }
        Ok((base, params + usize::from(decl.rest)))
    }

    pub fn arg_list_of(&mut self, args: &Args) -> R<ArgList> {
        let mut list = ArgList::default();
        for i in args.start..args.start + args.len {
            let v = self.expr(self.ast.extra[i as usize])?;
            list.pos.push(self.unslash(v));
        }
        for i in 0..args.named_len {
            let at = (args.named + i * 2) as usize;
            let v = self.expr(self.ast.extra[at + 1])?;
            list.named.push((self.ast.extra[at], self.unslash(v)));
        }
        if args.rest != NONE {
            let rest = self.expr(args.rest)?;
            self.spread(&mut list, rest)?;
            if args.keyword_rest != NONE {
                let map = self.expr(args.keyword_rest)?;
                match self.as_map(map) {
                    Some(m) => self.spread_map(&mut list, m)?,
                    None => return error("Variable keyword arguments must be a map."),
                }
            }
        }
        Ok(list)
    }

    fn spread(&mut self, list: &mut ArgList, rest: V) -> R<()> {
        match rest {
            V::Map(m) => self.spread_map(list, self.maps[m as usize]),
            V::List(l) => {
                let l = self.lists[l as usize];
                list.sep = (l.sep != Sep::Undecided).then_some(l.sep);
                list.pos.extend(l.items().iter().map(|&v| self.unslash(v)));
                if l.is_args() && l.keywords != NO_KEYWORDS {
                    self.spread_map(list, self.maps[l.keywords as usize])?;
                }
                Ok(())
            }
            v => {
                list.pos.push(self.unslash(v));
                Ok(())
            }
        }
    }

    fn spread_map(&mut self, list: &mut ArgList, map: Map) -> R<()> {
        for e in map.entries() {
            let V::Str(_, key) = e.key else {
                return error(format!("Variable keyword argument map must have string keys: {}", self.inspect(e.key)));
            };
            let name = self.strs.get(key);
            let sym = if name.contains('_') { self.strs.intern(&name.replace('_', "-")) } else { key };
            if list.named.iter().any(|n| n.0 == sym) {
                return error("Duplicate argument.");
            }
            list.named.push((sym, self.unslash(e.value)));
        }
        Ok(())
    }

    /// Places arguments into the parameters of `id` at `base`, which must be
    /// the top of the stack.
    fn bind_list(&mut self, id: u32, base: usize, mut list: ArgList) -> R<(usize, usize)> {
        let decl = self.ast.callables[id as usize];
        let params = decl.params_len as usize;
        debug_assert_eq!(base, self.run.stack.len());
        self.run.stack.resize(base + params, V::Undef);
        let direct = list.pos.len().min(params);
        self.run.stack[base..base + direct].copy_from_slice(&list.pos[..direct]);
        for i in 0..params {
            let sym = self.ast.params[decl.params as usize + i].sym;
            if let Some(at) = list.named.iter().position(|n| n.0 == sym) {
                if i < direct {
                    return error(format!(
                        "Argument ${} was passed both by position and by name.",
                        self.strs.get(sym)
                    ));
                }
                self.run.stack[base + i] = list.named.remove(at).1;
            }
        }
        if !decl.rest {
            if list.pos.len() > params {
                return error(format!(
                    "Only {params} arguments allowed, but {} were passed.",
                    list.pos.len()
                ));
            }
            if let Some(n) = list.named.first() {
                return error(format!("No parameter named ${}.", self.strs.get(n.0)));
            }
            return Ok((base, params));
        }
        let keywords = if list.named.is_empty() {
            NO_KEYWORDS
        } else {
            let entries: Vec<MapEntry> =
                list.named.iter().map(|&(k, v)| self.entry(V::Str(false, k), v)).collect();
            let V::Map(m) = self.map(&entries) else { unreachable!() };
            m
        };
        let v = self.arg_list(&list.pos[direct..], list.sep.unwrap_or(Sep::Comma), false, keywords);
        self.run.stack.push(v);
        Ok((base, params + 1))
    }

    /// Fills in defaults for the frame at `base`, which becomes current.
    fn defaults(&mut self, id: u32, base: usize) -> R<()> {
        let decl = self.ast.callables[id as usize];
        self.run.stack.resize(base + decl.slots as usize, V::Undef);
        for i in 0..decl.params_len {
            if matches!(self.run.stack[base + i as usize], V::Undef) {
                let p = self.ast.params[(decl.params + i) as usize];
                if p.default == NONE {
                    return error(format!("Missing argument ${}.", self.strs.get(p.sym)));
                }
                let v = self.operand(p.default)?;
                self.run.stack[base + i as usize] = self.unslash(v);
            }
        }
        Ok(())
    }

    fn include(&mut self, call: u32) -> R<()> {
        let at = call as usize;
        let mut call = self.ast.calls[at];
        self.price_of_a_name(call.sym);
        if call.namespaced {
            // Only looked up once: a defined member stays where it is.
            call.slot = self.ns_target(call.slot, Member::Mixin)?;
            self.ast.calls[at].slot = call.slot;
            self.ast.calls[at].namespaced = false;
        }
        let mut id = self.slots.mixins[call.slot as usize];
        if id == NONE && self.modules.any_stars {
            if let Some(slot) = self.star_slot(call.module, Member::Mixin, call.sym, call.slot)? {
                id = self.slots.mixins[slot as usize];
            }
        }
        if id == NONE {
            return error(format!("Undefined mixin {}.", self.strs.get(call.sym)));
        }
        if call.content != NONE && !self.ast.callables[id as usize].has_content {
            return error("Mixin doesn't accept a content block.");
        }
        self.enter()?;
        let (base, _) = self.bind(id, &call.args)?;
        let old_base = std::mem::replace(&mut self.run.base, base);
        self.defaults(id, base)?;
        let mark = self.run.contents.len();
        let mut content = NONE;
        if call.content != NONE {
            self.run.contents.push(Content { block: call.content, base: old_base, outer: self.run.content });
            content = mark as u32;
        }
        let old_content = std::mem::replace(&mut self.run.content, content);
        self.exec(self.ast.callables[id as usize].body)?;
        self.run.content = old_content;
        self.run.contents.truncate(mark);
        self.run.base = old_base;
        self.run.stack.truncate(base);
        self.run.depth -= 1;
        Ok(())
    }

    fn content(&mut self, call: u32) -> R<()> {
        if self.run.content == NONE {
            return Ok(());
        }
        let c = self.run.contents[self.run.content as usize];
        let args = self.ast.calls[call as usize].args;
        let decl = self.ast.callables[c.block as usize];
        self.enter()?;
        // Its parameters are slots of the frame the block was written in.
        let (base, count) = self.bind(c.block, &args)?;
        for i in 0..count {
            let v = self.run.stack[base + i];
            self.run.stack[c.base + decl.slots as usize + i] = v;
        }
        self.run.stack.truncate(base);
        let old_base = std::mem::replace(&mut self.run.base, c.base);
        for i in 0..decl.params_len {
            let slot = decl.slots + i;
            if matches!(self.local(slot), V::Undef) {
                let p = self.ast.params[(decl.params + i) as usize];
                if p.default == NONE {
                    return error(format!("Missing argument ${}.", self.strs.get(p.sym)));
                }
                let v = self.expr(p.default)?;
                self.set_local(slot, self.unslash(v));
            }
        }
        let old_content = std::mem::replace(&mut self.run.content, c.outer);
        self.exec(decl.body)?;
        self.run.content = old_content;
        self.run.base = old_base;
        self.run.depth -= 1;
        Ok(())
    }

    /// Calls a user function whose arguments sit at `base`.
    fn run_function(&mut self, id: u32, base: usize, args: usize) -> R<V> {
        #[cfg(not(feature = "no-memo"))]
        let hash = {
            let mut hash = u64::from(id);
            for &v in &self.run.stack[base..base + args] {
                let (a, b) = bits(v);
                hash = mix(hash ^ a, b);
            }
            if let Some(v) = self.remembered(hash, id, base, args) {
                self.run.stack.truncate(base);
                return Ok(v);
            }
            hash
        };
        self.enter()?;
        self.memo.stamps += 1;
        let stamp = std::mem::replace(&mut self.memo.stamp, self.memo.stamps);
        let reads = self.memo.reads.len();
        let impure = self.memo.impure;
        #[cfg(not(feature = "no-memo"))]
        let key = {
            let at = self.memo.args.len();
            self.memo.args.extend_from_slice(&self.run.stack[base..base + args]);
            at
        };
        self.run.in_function += 1;
        let old_base = std::mem::replace(&mut self.run.base, base);
        self.defaults(id, base)?;
        let returned = self.exec(self.ast.callables[id as usize].body)?;
        if !returned {
            return error("Function finished without @return.");
        }
        self.run.base = old_base;
        self.run.stack.truncate(base);
        self.run.in_function -= 1;
        self.run.depth -= 1;
        self.memo.stamp = stamp;
        let result = self.run.ret;
        #[cfg(not(feature = "no-memo"))]
        if self.memo.impure == impure {
            self.remember(hash, id, key, args, reads, result);
        }
        let _ = (impure, reads);
        if self.run.in_function == 0 {
            self.memo.reads.clear();
        }
        Ok(result)
    }

    #[cfg(not(feature = "no-memo"))]
    fn remembered(&mut self, hash: u64, id: u32, base: usize, args: usize) -> Option<V> {
        let mask = self.memo.table.len() - 1;
        let mut at = hash as usize & mask;
        loop {
            let e = self.memo.table[at];
            if e == NONE {
                return None;
            }
            let entry = &self.memo.entries[e as usize];
            if entry.hash == hash && entry.callable == id && entry.args_len as usize == args {
                let key = &self.memo.args[entry.args as usize..entry.args as usize + args];
                let same = key.iter().zip(&self.run.stack[base..]).all(|(&a, &b)| bits(a) == bits(b));
                if same {
                    let (deps, len) = (entry.deps as usize, entry.deps_len as usize);
                    if entry.epoch != self.memo.epoch {
                        let fresh = self.memo.deps[deps..deps + len]
                            .iter()
                            .all(|&(slot, version)| self.slots.versions[slot as usize] == version);
                        if !fresh {
                            return None;
                        }
                        self.memo.entries[e as usize].epoch = self.memo.epoch;
                    }
                    if self.run.in_function > 0 {
                        for i in deps..deps + len {
                            let slot = self.memo.deps[i].0;
                            self.read_global(slot);
                        }
                    }
                    return Some(self.memo.entries[e as usize].result);
                }
            }
            at = (at + 1) & mask;
        }
    }

    #[cfg(not(feature = "no-memo"))]
    fn remember(&mut self, hash: u64, id: u32, key: usize, args: usize, reads: usize, result: V) {
        let deps = self.memo.deps.len();
        for i in reads..self.memo.reads.len() {
            let slot = self.memo.reads[i];
            let dep = (slot, self.slots.versions[slot as usize]);
            if !self.memo.deps[deps..].contains(&dep) {
                self.memo.deps.push(dep);
            }
        }
        let entry = Entry {
            hash,
            callable: id,
            args: key as u32,
            args_len: args as u32,
            deps: deps as u32,
            deps_len: (self.memo.deps.len() - deps) as u32,
            epoch: self.memo.epoch,
            result,
        };
        let mask = self.memo.table.len() - 1;
        let mut at = hash as usize & mask;
        loop {
            let e = self.memo.table[at];
            if e == NONE {
                break;
            }
            // A stale entry for the same call makes way.
            let old = &self.memo.entries[e as usize];
            if old.hash == hash && old.callable == id {
                self.memo.entries[e as usize] = entry;
                return;
            }
            at = (at + 1) & mask;
        }
        self.memo.table[at] = self.memo.entries.len() as u32;
        self.memo.entries.push(entry);
        if self.memo.entries.len() * 2 > self.memo.table.len() {
            let size = self.memo.table.len() * 4;
            self.memo.table = vec![NONE; size];
            for (i, e) in self.memo.entries.iter().enumerate() {
                let mut at = e.hash as usize & (size - 1);
                while self.memo.table[at] != NONE {
                    at = (at + 1) & (size - 1);
                }
                self.memo.table[at] = i as u32;
            }
        }
    }

    fn call(&mut self, id: u32) -> R<V> {
        let call = &self.ast.calls[id as usize];
        self.price_of_a_name(call.sym);
        let quick = call.quick;
        if quick != Quick::No
            && self.slots.functions[call.slot as usize] == NONE
            && !(self.modules.any_stars && self.star_function(id)?)
        {
            let call = &self.ast.calls[id as usize];
            let at = call.args.start as usize;
            let v = self.operand(self.ast.extra[at])?;
            if quick == Quick::TypeOf {
                return Ok(V::Str(false, self.type_ids[crate::builtins::type_index(self, v)]));
            }
            let key = self.ast.extra[at + 1];
            if let (V::Map(m), Expr::Lit(key)) = (v, self.ast.exprs[key as usize]) {
                let map = self.maps[m as usize];
                let call = &self.ast.calls[id as usize];
                let mut at = call.last_at;
                if call.last_map != m {
                    let found = self.map_find(map, self.ast.lits[key as usize]);
                    at = found.map_or(NONE, |i| i as u32);
                    let call = &mut self.ast.calls[id as usize];
                    (call.last_map, call.last_at) = (m, at);
                }
                return Ok(match quick {
                    Quick::MapHasKey => V::Bool(at != NONE),
                    _ if at == NONE => V::Null,
                    _ => self.unslash(map.entries()[at as usize].value),
                });
            }
            let key = self.operand(key)?;
            let map = crate::builtins::the_map(self, v, "map")?;
            let found = self.map_find(map, key);
            return Ok(match quick {
                Quick::MapHasKey => V::Bool(found.is_some()),
                _ => found.map_or(V::Null, |i| self.unslash(map.entries()[i].value)),
            });
        }
        let mut call = self.ast.calls[id as usize];
        if call.namespaced {
            call.slot = self.ns_target(call.slot, Member::Function)?;
            self.ast.calls[id as usize].slot = call.slot;
            self.ast.calls[id as usize].namespaced = false;
        }
        if call.slot == NONE {
            let name = self.text_of(call.dynamic_name)?;
            return self.plain_call(name, &call.args);
        }
        let mut f = self.slots.functions[call.slot as usize];
        if f == NONE && self.modules.any_stars {
            if let Some(slot) = self.star_slot(call.module, Member::Function, call.sym, call.slot)? {
                f = self.slots.functions[slot as usize];
            }
        }
        if f & (BUILTIN | PLAIN) == 0 {
            let (base, args) = self.bind(f, &call.args)?;
            return self.run_function(f, base, args);
        }
        // Calculations and built-in functions, unless the name was defined.
        let builtin = call.sym.wrapping_sub(crate::syms::FIRST_BUILTIN);
        if let Some(b) = crate::builtins::BUILTINS.get(builtin as usize) {
            if let Some(kind) = b.calc {
                if let Some(v) = self.calculation(kind, call.name, &call.args)? {
                    return Ok(v);
                }
            }
            self.modules.caller = call.module;
            let v = self.call_builtin(builtin, &call.args)?;
            return Ok(self.unslash(v));
        }
        let name = self.strs.get(call.name);
        if name.bytes().any(|b| b.is_ascii_uppercase()) {
            let lower = name.to_ascii_lowercase();
            let known = crate::builtins::BUILTINS.iter().any(|b| b.calc.is_some() && b.name == lower);
            if known {
                return unsupported("calculations written in capitals");
            }
        }
        self.plain_call(call.name, &call.args)
    }

    /// Whether a module used with `as *` defines the function a call names.
    #[cold]
    fn star_function(&mut self, call: u32) -> R<bool> {
        let call = &self.ast.calls[call as usize];
        let (module, sym, slot) = (call.module, call.sym, call.slot);
        Ok(self.star_slot(module, Member::Function, sym, slot)?.is_some())
    }

    /// A function Sass does not know, passed through as CSS.
    fn plain_call(&mut self, name: u32, args: &Args) -> R<V> {
        let mark = self.scratch.len();
        self.append_plain_call(name, args)?;
        Ok(V::Str(false, self.scratch_done(mark)))
    }

    fn append_plain_call(&mut self, name: u32, args: &Args) -> R<()> {
        if args.named_len > 0 || args.keyword_rest != NONE {
            return error("Plain CSS functions don't support keyword arguments.");
        }
        put(&mut self.scratch, self.strs.get(name).as_bytes());
        self.scratch.push(b'(');
        for i in 0..args.len {
            if i > 0 {
                put(&mut self.scratch, b", ");
            }
            let arg = self.ast.extra[(args.start + i) as usize];
            if self.append_direct(arg)?.is_none() {
                let v = self.operand(arg)?;
                self.scratch_write(v, true)?;
            }
        }
        if args.rest != NONE {
            let rest = self.operand(args.rest)?;
            if args.len > 0 {
                put(&mut self.scratch, b", ");
            }
            self.scratch_write(rest, true)?;
        }
        self.scratch.push(b')');
        Ok(())
    }

    /// Calls a function value with collected arguments.
    pub fn call_value(&mut self, f: u32, list: ArgList) -> R<V> {
        if f & BUILTIN != 0 {
            let v = self.call_builtin_list(f & !BUILTIN, list)?;
            return Ok(self.unslash(v));
        }
        if f & PLAIN != 0 {
            if !list.named.is_empty() {
                return error("Plain CSS functions don't support keyword arguments.");
            }
            let mut buf = self.strs.get(f & !PLAIN).as_bytes().to_vec();
            buf.push(b'(');
            for (i, &v) in list.pos.iter().enumerate() {
                if i > 0 {
                    put(&mut buf, b", ");
                }
                self.write(&mut buf, v, false, true)?;
            }
            buf.push(b')');
            let text = String::from_utf8(buf).unwrap();
            return Ok(self.str(false, &text));
        }
        let base = self.run.stack.len();
        let (base, args) = self.bind_list(f, base, list)?;
        self.run_function(f, base, args)
    }

    /// The function a name refers to now: a tagged id for `V::Func`.
    pub fn find_function(&mut self, sym: u32) -> R<Option<u32>> {
        let module = self.modules.caller;
        let mut slot = self.function_slot(module, sym);
        if self.slots.functions[slot as usize] == NONE && self.modules.any_stars {
            slot = self.star_slot(module, Member::Function, sym, slot)?.unwrap_or(slot);
        }
        let f = self.slots.functions[slot as usize];
        if f != NONE {
            return Ok(Some(f));
        }
        let b = sym.wrapping_sub(crate::syms::FIRST_BUILTIN);
        let named = crate::builtins::BUILTINS.get(b as usize).is_some_and(|b| !b.name.contains('.'));
        Ok(named.then_some(BUILTIN | b))
    }

    pub fn function_name(&self, f: u32) -> &'a str {
        if f & BUILTIN != 0 {
            crate::builtins::BUILTINS[(f & !BUILTIN) as usize].name
        } else if f & PLAIN != 0 {
            self.strs.get(f & !PLAIN)
        } else {
            self.strs.get(self.ast.callables[f as usize].name)
        }
    }

    pub fn global_exists(&mut self, sym: u32) -> R<bool> {
        let slot = self.global_slot(self.modules.caller, sym);
        Ok(!matches!(self.variable(slot)?, V::Undef))
    }

    pub fn mixin_exists(&mut self, sym: u32) -> R<bool> {
        let module = self.modules.caller;
        let mut slot = self.mixin_slot(module, sym);
        if self.slots.mixins[slot as usize] == NONE && self.modules.any_stars {
            slot = self.star_slot(module, Member::Mixin, sym, slot)?.unwrap_or(slot);
        }
        Ok(self.slots.mixins[slot as usize] != NONE)
    }

    /// The value of a global, which `as *` may supply. Undef if none does.
    #[inline]
    fn variable(&mut self, slot: u32) -> R<V> {
        self.price_of_a_name(slot);
        let v = self.read_global(slot);
        if matches!(v, V::Undef) && self.modules.any_stars {
            if let Some(slot) = self.star_variable(slot)? {
                return Ok(self.read_global(slot));
            }
        }
        Ok(v)
    }

    // ---- expressions ----------------------------------------------------

    /// One hash lookup, if the build asks for what names would cost.
    #[inline(always)]
    fn price_of_a_name(&self, name: u32) {
        if cfg!(feature = "name-lookups") {
            std::hint::black_box(self.slots.known(std::hint::black_box(0), Member::Var, name));
        }
    }

    /// `expr`, without a call for a literal or a local variable.
    #[inline(always)]
    pub fn operand(&mut self, e: u32) -> R<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Ok(self.ast.lits[l as usize]),
            Expr::Local(slot) if !matches!(self.local(slot), V::Undef) => {
                self.price_of_a_name(slot);
                Ok(self.local(slot))
            }
            _ => self.expr(e),
        }
    }

    pub fn expr(&mut self, e: u32) -> R<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Ok(self.ast.lits[l as usize]),
            Expr::Local(slot) => match self.local(slot) {
                V::Undef => error("Undefined variable."),
                v => Ok(v),
            },
            Expr::Global(slot) => match self.variable(slot)? {
                V::Undef => error("Undefined variable."),
                v => Ok(v),
            },
            Expr::Maybe(slot, global) => match self.local(slot) {
                V::Undef => match self.variable(global)? {
                    V::Undef => error("Undefined variable."),
                    v => Ok(v),
                },
                v => Ok(v),
            },
            Expr::Call(c) => match self.call(c) {
                Ok(v) => Ok(v),
                Err(e) => self.inside_of("function", c, e),
            },
            Expr::Bin(op, a, b) => {
                let a = self.operand(a)?;
                let b = self.operand(b)?;
                self.binary(op, a, b)
            }
            Expr::If(parts) => {
                let at = parts as usize;
                let cond = self.operand(self.ast.extra[at])?;
                let e = self.ast.extra[at + if truthy(cond) { 1 } else { 2 }];
                let v = self.operand(e)?;
                Ok(self.unslash(v))
            }
            Expr::And(a, b) => {
                let v = self.operand(a)?;
                if truthy(v) { self.operand(b) } else { Ok(v) }
            }
            Expr::Or(a, b) => {
                let v = self.operand(a)?;
                if truthy(v) { Ok(v) } else { self.operand(b) }
            }
            Expr::Not(a) => Ok(V::Bool(!truthy(self.operand(a)?))),
            Expr::Text(quoted, t) => Ok(V::Str(quoted, self.template(t, true)?)),
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
                let mut items = [V::Null; 8];
                if l.len <= 8 {
                    for i in 0..l.len {
                        items[i as usize] = self.operand(self.ast.extra[(l.start + i) as usize])?;
                    }
                    return Ok(self.list(&items[..l.len as usize], l.sep, l.brackets));
                }
                let mut items = Vec::with_capacity(l.len as usize);
                for i in 0..l.len {
                    items.push(self.operand(self.ast.extra[(l.start + i) as usize])?);
                }
                Ok(self.list(&items, l.sep, l.brackets))
            }
            Expr::Map(start, pairs) => {
                let mut values = Vec::with_capacity(pairs as usize * 2);
                for i in 0..pairs * 2 {
                    values.push(self.operand(self.ast.extra[(start + i) as usize])?);
                }
                self.map_from_pairs(&values)
            }
            Expr::Slash(a, b) => {
                let left = self.operand(a)?;
                let right = self.operand(b)?;
                let v = self.binary(Op::Div, left, right)?;
                match (v, self.unslash(left), self.unslash(right)) {
                    (V::Num(unit, n), V::Num(..), V::Num(..)) => {
                        self.slashes.push(SlashNum { unit, n, left, right });
                        Ok(V::Slash(self.slashes.len() as u32 - 1))
                    }
                    _ => Ok(v),
                }
            }
            Expr::Paren(a) => self.operand(a),
            Expr::Neg(a) => match self.value_of(a)? {
                V::Num(u, n) => Ok(V::Num(u, -n)),
                v => self.prefixed(b'-', v),
            },
            Expr::Pos(a) => match self.value_of(a)? {
                V::Num(u, n) => Ok(V::Num(u, n)),
                v => self.prefixed(b'+', v),
            },
            Expr::UnaryDiv(a) => {
                let v = self.value_of(a)?;
                self.prefixed(b'/', v)
            }
            Expr::Parent => {
                self.memo.impure += 1;
                // `@at-root` leaves the rule but not its `&`.
                if self.run.outer_rule == NONE {
                    return Ok(V::Null);
                }
                Ok(self.selector_value(self.run.outer_rule))
            }
            Expr::Css(a) => {
                let v = self.operand(a)?;
                let mark = self.scratch.len();
                self.scratch_write(v, true)?;
                Ok(V::Str(false, self.scratch_done(mark)))
            }
            Expr::NsVar(r) => {
                let slot = self.ns_target(r, Member::Var)?;
                self.ast.exprs[e as usize] = Expr::Global(slot);
                Ok(self.read_global(slot))
            }
        }
    }

    fn value_of(&mut self, e: u32) -> R<V> {
        let v = self.expr(e)?;
        Ok(self.unslash(v))
    }

    fn prefixed(&mut self, op: u8, v: V) -> R<V> {
        if matches!(v, V::Calc(_)) {
            return error(format!("Undefined operation \"{}{}\".", op as char, self.inspect(v)));
        }
        let mut out = vec![op];
        self.write(&mut out, v, false, true)?;
        let text = String::from_utf8(out).unwrap();
        Ok(self.str(false, &text))
    }

    /// A map from alternating keys and values.
    pub fn map_from_pairs(&mut self, values: &[V]) -> R<V> {
        let mut entries: Vec<MapEntry> = Vec::with_capacity(values.len() / 2);
        for pair in values.chunks_exact(2) {
            let e = self.entry(self.unslash(pair[0]), pair[1]);
            if entries.iter().any(|o| o.hash == e.hash && self.eq(o.key, e.key)) {
                return error("Duplicate key.");
            }
            entries.push(e);
        }
        Ok(self.map(&entries))
    }

    fn undefined_op(&self, op: &str, a: V, b: V) -> R<V> {
        error(format!("Undefined operation \"{} {op} {}\".", self.inspect(a), self.inspect(b)))
    }

    /// Converts `b` to the unit of `a`. Returns the result's unit and `b`.
    fn coerce(&self, (u1, _): (u32, f64), (u2, b): (u32, f64)) -> R<(u32, f64)> {
        if u1 == u2 || u2 == 0 {
            return Ok((u1, b));
        }
        if u1 == 0 {
            return Ok((u2, b));
        }
        match self.unit_factor(u2, u1) {
            Some(f) => Ok((u1, b * f)),
            None => error(format!("{} and {} have incompatible units.", self.unit_string(u1), self.unit_string(u2))),
        }
    }

    pub fn binary(&mut self, op: Op, a: V, b: V) -> R<V> {
        let written = a;
        let (a, b) = (self.unslash(a), self.unslash(b));
        if let (V::Num(u1, x), V::Num(u2, y)) = (a, b) {
            return Ok(match op {
                Op::Mul => self.num_mul((u1, x), (u2, y), false),
                Op::Div => self.num_mul((u1, x), (u2, y), true),
                Op::Eq => V::Bool(self.eq(a, b)),
                Op::Ne => V::Bool(!self.eq(a, b)),
                _ => {
                    let (unit, y) = self.coerce((u1, x), (u2, y))?;
                    match op {
                        Op::Add => V::Num(unit, x + y),
                        Op::Sub => V::Num(unit, x - y),
                        Op::Mod => V::Num(unit, modulo(x, y)),
                        Op::Lt => V::Bool(fuzzy_lt(x, y)),
                        Op::Le => V::Bool(fuzzy_le(x, y)),
                        Op::Gt => V::Bool(fuzzy_lt(y, x)),
                        _ => V::Bool(fuzzy_le(y, x)),
                    }
                }
            });
        }
        match op {
            Op::Eq => Ok(V::Bool(self.eq(a, b))),
            Op::Ne => Ok(V::Bool(!self.eq(a, b))),
            Op::Add => self.add(a, b),
            Op::Sub | Op::Div => {
                let symbol = if op == Op::Sub { "-" } else { "/" };
                let strict = |v| matches!(v, V::Num(..) | V::Color(_) | V::Calc(_));
                // Colors and numbers only join with other kinds of value.
                if strict(a) && strict(b) && !(op == Op::Div && !matches!(a, V::Color(_)))
                    || op == Op::Sub && matches!(a, V::Calc(_))
                {
                    return self.undefined_op(symbol, a, b);
                }
                let mut out = Vec::new();
                self.write(&mut out, if op == Op::Div { written } else { a }, false, true)?;
                put(&mut out, symbol.as_bytes());
                self.write(&mut out, b, false, true)?;
                let text = String::from_utf8(out).unwrap();
                Ok(self.str(false, &text))
            }
            Op::Mul => self.undefined_op("*", a, b),
            Op::Mod => self.undefined_op("%", a, b),
            Op::Lt => self.undefined_op("<", a, b),
            Op::Le => self.undefined_op("<=", a, b),
            Op::Gt => self.undefined_op(">", a, b),
            Op::Ge => self.undefined_op(">=", a, b),
        }
    }

    fn add(&mut self, a: V, b: V) -> R<V> {
        let strict = |v| matches!(v, V::Num(..) | V::Color(_) | V::Calc(_));
        if strict(a) && strict(b) || matches!((a, b), (V::Calc(_), x) if !matches!(x, V::Str(..))) {
            return self.undefined_op("+", a, b);
        }
        let quoted = match (a, b) {
            (V::Str(q, _), _) => q,
            (_, V::Str(q, _)) => q,
            _ => false,
        };
        let mark = self.scratch.len();
        for v in [a, b] {
            match v {
                V::Str(_, id) => put(&mut self.scratch, self.strs.get(id).as_bytes()),
                v => self.scratch_write(v, true)?,
            }
        }
        Ok(V::Str(quoted, self.scratch_done(mark)))
    }

    /// The unit and value of a number.
    pub fn number(&self, v: V, name: &str) -> R<(u32, f64)> {
        match self.unslash(v) {
            V::Num(u, n) => Ok((u, n)),
            v => error(format!("{name}{} is not a number.", self.inspect(v))),
        }
    }
}

/// `%` takes the sign of the right operand.
pub fn modulo(a: f64, b: f64) -> f64 {
    if a.is_infinite() {
        return f64::NAN;
    }
    if b.is_infinite() {
        return if a.is_sign_negative() == b.is_sign_negative() { a } else { f64::NAN };
    }
    if b > 0.0 {
        return a.rem_euclid(b);
    }
    if b == 0.0 {
        return f64::NAN;
    }
    let r = a.rem_euclid(b);
    if r == 0.0 { 0.0 } else { r + b }
}
