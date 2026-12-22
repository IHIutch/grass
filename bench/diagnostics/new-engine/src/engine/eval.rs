//! Runs statements and expressions. Local variables live in slots of one
//! stack. Function results are remembered by function and argument ids, with
//! the versions of the globals each run read.

use super::Engine;
use crate::program::*;
use crate::sheet::{Kind, ROOT};
use crate::values::{builtins, names, *};
use crate::vars::Member;

/// A content block with the frame it was written in.
#[derive(Clone, Copy)]
struct Content {
    block: u32,
    base: usize,
    outer: u32,
}

/// Everything about the point the program has reached.
pub struct Run<'a> {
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
    sources: Vec<(u32, &'a str)>,
}

impl Run<'_> {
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

/// The value of a variable, unless it has none.
#[inline(always)]
fn defined(v: V) -> R<V> {
    if v.is_undef() { error("Undefined variable.") } else { Ok(v) }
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
    // ---- files ----------------------------------------------------------

    pub fn compile(&mut self, entry: &str) -> R<String> {
        if !self.tree.has(entry) {
            return error(format!("no such file: {entry}"));
        }
        if !entry.ends_with(".scss") {
            return unsupported(format!("compiling {entry}"));
        }
        self.enter_root(entry);
        self.run_file(entry, 0)?;
        let modules = &self.modules;
        self.sheet.finish(&mut self.v.strs, || modules.graph())
    }

    pub fn run_file(&mut self, path: &str, module: u32) -> R<()> {
        self.run.depth += 1;
        if self.run.depth > MAX_DEPTH {
            return error("This file is already being loaded.");
        }
        let id = self.v.strs.intern(path);
        let known = self.run.parsed.iter().find(|p| p.0 == id && p.1 == module);
        let (block, slots) = match known {
            Some(p) => (p.2, p.3),
            None => {
                let bytes: &'a [u8] = self.tree.get(path);
                let Ok(src) = std::str::from_utf8(bytes) else {
                    return if bytes.starts_with(&[0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe]) {
                        unsupported("UTF-16")
                    } else {
                        error(format!("{path}: Invalid UTF-8."))
                    };
                };
                let base = self.run.sources.last().map_or(0, |s| s.0 + s.1.len() as u32 + 1);
                self.run.sources.push((base, src));
                let (block, slots) = Parser::new(
                    &mut self.v,
                    &mut self.ast,
                    &mut self.vars.slots,
                    &mut self.modules.all[module as usize].configurable,
                    src,
                    module,
                    base,
                )
                .file().map_err(|mut e| {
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
        let from = self.v.strs.get(self.run.file);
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
        if import && self.tree.import_only() {
            let stem = name.rsplit_once('.').filter(|p| matches!(p.1, "scss" | "sass" | "css")).map_or(name, |p| p.0);
            for ext in ["scss", "sass", "css"] {
                let at = |prefix| self.tree.has(&format!("{dir}{prefix}{stem}.import.{ext}"));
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
                if self.tree.has(&buf) {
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
                    let v = self.v.unslash(v);
                    self.set_local(slot, v);
                }
                Stmt::DefaultLocal(slot, e) => {
                    if self.local(slot).is_unset() {
                        let v = self.operand(e)?;
                        let v = self.v.unslash(v);
                        self.set_local(slot, v);
                    }
                }
                Stmt::SetGlobal(mut slot, e) => {
                    let v = self.operand(e)?;
                    let v = self.v.unslash(v);
                    slot = self.assigned_slot(slot)?;
                    self.vars.set_global(slot, v);
                }
                Stmt::DefaultGlobalOver(slot, e, local) => {
                    let slot = self.assigned_slot(slot)?;
                    let mut now = self.local(local);
                    if now.is_undef() {
                        now = self.vars.read_global(slot);
                    }
                    if now.is_unset() {
                        let v = self.operand(e)?;
                        let v = self.v.unslash(v);
                        self.vars.set_global(slot, v);
                    }
                }
                Stmt::DefaultGlobal(mut slot, e, top) => {
                    if top && !self.modules.config.is_empty() {
                        if let Some(v) = self.take_configured(slot) {
                            let slot = self.assigned_slot(slot)?;
                            self.vars.set_global(slot, v);
                            continue;
                        }
                    }
                    slot = self.assigned_slot(slot)?;
                    if self.vars.read_global(slot).is_unset() {
                        let v = self.operand(e)?;
                        let v = self.v.unslash(v);
                        self.vars.set_global(slot, v);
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
                    self.run.ret = self.v.unslash(v);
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
                    let parent = self.sheet.leaf_parent(self.run.parent);
                    self.run.parent = parent;
                    self.sheet.out.add(parent, Kind::AtLeaf, text, 0);
                    self.ends_at(NONE);
                }
                Stmt::AtRoot(sel, body) => self.at_root(sel, body)?,
                Stmt::Import(url) => {
                    let path = self.resolve(self.v.strs.get(url), true)?;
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
                    self.run.prefix = format!("{old}{}-", self.v.strs.get(name));
                    self.exec(body)?;
                    self.run.prefix = old;
                }
                Stmt::Comment(id) => self.comment(id)?,
                Stmt::Extend(text, optional) => {
                    let text = self.text_of(text)?;
                    let node = self.run.rule_node;
                    if node == NONE || self.rule == NONE {
                        return error("@extend may only be used within style rules.");
                    }
                    let (media, module) = (self.run.media, self.modules.now);
                    self.sheet.add_extend(&mut self.v.strs, text, optional, node, media, module)?;
                }
                Stmt::Warn(e) | Stmt::Debug(e) => {
                    let v = self.operand(e)?;
                    if !matches!(v.k(), K::Str(..)) && matches!(self.ast.stmts[i as usize], Stmt::Warn(_)) {
                        let mut text = Vec::new();
                        self.v.write(&mut text, v, false, true)?;
                    }
                    self.vars.impure();
                }
                Stmt::Error(e) => {
                    let v = self.operand(e)?;
                    return error(self.v.inspect(v));
                }
                Stmt::DefineMixin(slot, id) => self.vars.slots.define_mixin(slot, id),
                Stmt::DefineFunction(slot, id) => {
                    self.vars.slots.define_function(slot, id);
                    self.vars.forget();
                }
                Stmt::SetNs(r, e, default) => {
                    let slot = self.ns_target(r, Member::Var)?;
                    let slot = self.ns_assigned(r, slot);
                    if !default || matches!(self.vars.read_global(slot).k(), K::Null) {
                        let v = self.operand(e)?;
                        let v = self.v.unslash(v);
                        self.vars.set_global(slot, v);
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
        if self.modules.any_stars && self.vars.read_global(slot).is_undef() {
            return self.star_assigned(slot);
        }
        Ok(slot)
    }

    /// The local variables of the current frame.
    pub fn locals(&self) -> &[V] {
        &self.run.stack[self.run.base..]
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
        // Flow control at the top level sets globals that exist already.
        let existed = m.flow && !self.vars.read_global(m.global).is_undef();
        if m.flow && !existed && self.modules.any_stars && self.star_variable(m.global)?.is_some() {
            // Dart Sass makes a local or a global one, depending on what ran.
            return unsupported("assigning a variable of a module used with `as *` in a block");
        }
        if m.default {
            let now = if local.is_undef() { self.variable(m.global)? } else { local };
            if !now.is_unset() {
                return Ok(());
            }
        }
        let v = self.expr(m.value)?;
        let v = self.v.unslash(v);
        if existed && local.is_undef() {
            self.vars.set_global(m.global, v);
        } else {
            self.set_local(m.slot, v);
        }
        Ok(())
    }

    fn each(&mut self, id: u32) -> R<bool> {
        let each = self.ast.eaches[id as usize];
        let v = self.expr(each.list)?;
        let slot = |e: &Self, i: u32| e.ast.extra[(each.vars + i) as usize];
        if let (K::Map(m), 2) = (v.k(), each.vars_len) {
            for entry in self.v.maps[m as usize].entries() {
                let (a, b) = (slot(self, 0), slot(self, 1));
                self.set_local(a, self.v.unslash(entry.key));
                self.set_local(b, self.v.unslash(entry.value));
                if self.exec(each.body)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        let list = self.v.as_list(v);
        for &item in list.items() {
            if each.vars_len == 1 {
                let s = slot(self, 0);
                self.set_local(s, self.v.unslash(item));
            } else {
                let parts = self.v.as_list(item);
                for i in 0..each.vars_len {
                    let v = parts.items().get(i as usize).copied().unwrap_or(V::Null);
                    let s = slot(self, i);
                    self.set_local(s, self.v.unslash(v));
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
        let (unit, from) = self.v.number(from, "")?;
        let to = self.expr(f.to)?;
        let (to_unit, mut to) = self.v.number(to, "")?;
        if to_unit != unit && unit != 0 && to_unit != 0 {
            let Some(factor) = self.v.unit_factor(to_unit, unit) else {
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
        let mark = self.v.scratch.len();
        self.append_template(t, raw)?;
        Ok(self.v.scratch_done(mark))
    }

    fn append_template(&mut self, t: Tpl, raw: bool) -> R<()> {
        for i in t.start..t.start + t.len {
            let part = self.ast.extra[i as usize];
            if part & EXPR == 0 {
                put(&mut self.v.scratch, self.v.strs.get(part).as_bytes());
            } else {
                let v = self.operand(part & !EXPR)?;
                match v.k() {
                    K::Str(_, id) if raw => put(&mut self.v.scratch, self.v.strs.get(id).as_bytes()),
                    _ => self.v.scratch_write(v, false)?,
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
        let mark = self.v.scratch.len();
        match self.ast.exprs[e as usize] {
            Expr::Text(false, t) => {
                self.append_template(t, true)?;
                let text = &self.v.scratch[mark..];
                if !plain_text(text) {
                    // SAFETY: only `str`s and ASCII are ever written.
                    let text = unsafe { String::from_utf8_unchecked(text.to_vec()) };
                    self.v.scratch.truncate(mark);
                    write_unquoted(&mut self.v.scratch, &text);
                }
                Ok(Some(self.v.scratch.len() == mark))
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
                    let at = self.v.scratch.len();
                    if !blank {
                        put(&mut self.v.scratch, sep);
                    }
                    let item = self.ast.extra[(l.start + i) as usize];
                    let empty = match self.append_direct(item)? {
                        Some(empty) => empty,
                        None => {
                            let v = self.operand(item)?;
                            let empty = self.v.is_blank(v);
                            if !empty {
                                self.v.scratch_write(v, true)?;
                            }
                            empty
                        }
                    };
                    if empty {
                        self.v.scratch.truncate(at);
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
                    && self.vars.slots.function(call.slot) == NONE
                    && call.sym.wrapping_sub(names::FIRST_BUILTIN) as usize >= builtins::BUILTINS.len()
                    && !self.v.strs.get(call.name).bytes().any(|b| b.is_ascii_uppercase());
                if !plain {
                    return Ok(None);
                }
                self.append_plain_call(call.name, &call.args)?;
                Ok(Some(false))
            }
            _ => Ok(None),
        }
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
        let mark = self.v.scratch.len();
        self.append_template(d.name, false)?;
        let name_end = self.v.scratch.len();
        if let Some(blank) = self.append_direct(d.value)? {
            if blank {
                let custom = self.run.prefix.is_empty() && self.v.scratch[mark..name_end].starts_with(b"--");
                self.v.scratch.truncate(mark);
                return if custom { unsupported("an empty custom property") } else { Ok(()) };
            }
            self.print_declaration(mark, name_end, b": ", d.end);
            return Ok(());
        }
        let v = self.expr(d.value)?;
        if self.v.is_blank(v) && self.v.as_map(v).is_none_or(|m| m.len != 0) {
            let custom = self.run.prefix.is_empty() && self.v.scratch[mark..name_end].starts_with(b"--");
            self.v.scratch.truncate(mark);
            return if custom { unsupported("an empty custom property") } else { Ok(()) };
        }
        self.v.scratch_write(v, true)?;
        self.print_declaration(mark, name_end, b": ", d.end);
        Ok(())
    }

    /// Prints the name and value that sit in the scratch text after `mark`.
    fn print_declaration(&mut self, mark: usize, name_end: usize, colon: &[u8], end: u32) {
        let node = self.text_node();
        let depth = self.sheet.out.nodes[node as usize].depth as usize;
        let n = &mut self.sheet.out.nodes[node as usize];
        let out = &mut self.sheet.out.text;
        if n.a != n.b {
            out.push(b'\n');
        }
        crate::sheet::indent(out, depth);
        put(out, self.run.prefix.as_bytes());
        put(out, &self.v.scratch[mark..name_end]);
        out.extend_from_slice(colon);
        put(out, &self.v.scratch[name_end..]);
        out.push(b';');
        n.b = out.len() as u32;
        self.v.scratch.truncate(mark);
        self.ends_at(end);
    }

    fn custom_declaration(&mut self, id: u32) -> R<()> {
        self.check_declaration()?;
        if !self.run.prefix.is_empty() {
            return error("Declarations whose names begin with \"--\" may not be nested.");
        }
        let d = self.ast.decls[id as usize];
        let Expr::Text(_, value) = self.ast.exprs[d.value as usize] else { unreachable!() };
        let mark = self.v.scratch.len();
        self.append_template(d.name, false)?;
        let name_end = self.v.scratch.len();
        self.append_template(value, true)?;
        let text = &self.v.scratch[name_end..];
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
        let parent = self.sheet.leaf_parent(self.run.parent);
        self.run.parent = parent;
        let last = self.sheet.out.nodes[parent as usize].last;
        let here = self.sheet.out.text.len() as u32;
        if last != NONE {
            let l = &self.sheet.out.nodes[last as usize];
            if l.kind == Kind::Text && l.b == here {
                return last;
            }
        }
        self.sheet.out.add(parent, Kind::Text, here, here)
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
        if self.vars.in_function() {
            return Ok(());
        }
        let c = self.ast.comments[id as usize];
        let text = self.text_of(c.text)?;
        let s = self.v.strs.get(text);
        let parent = self.sheet.leaf_parent(self.run.parent);
        self.run.parent = parent;
        let trailing = if self.sheet.out.nodes[parent as usize].last == NONE && !self.run.at_open && c.same_line {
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
        let start = self.sheet.out.text.len() as u32;
        let node = self.sheet.out.add(parent, Kind::Comment, start, start);
        let depth = self.sheet.out.nodes[node as usize].depth as usize;
        self.sheet.out.nodes[node as usize].trailing = trailing;
        if parent == ROOT {
            self.modules.pending.push(node);
        }
        let out = &mut self.sheet.out.text;
        crate::sheet::indent(out, depth);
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
                crate::sheet::indent(out, depth);
                out.extend_from_slice(&line.as_bytes()[min..]);
            }
        }
        self.sheet.out.nodes[node as usize].b = self.sheet.out.text.len() as u32;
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
        let parsed = self.sheet.sels.parse_selector(&mut self.v.strs, text)?;
        let implicit = self.rule != NONE || self.run.outer_rule == NONE;
        let sel = self.sheet.sels.resolve_selector(&mut self.v.strs, parsed, self.run.outer_rule, implicit)?;
        self.rule_with(sel, body, open, end)
    }

    fn rule_with(&mut self, sel: u32, body: Block, open: u32, end: u32) -> R<()> {
        let node = self.sheet.add_block(self.run.parent, Kind::Rule, sel, NONE, |e, n| e.is_rule_node(n))?;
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
            let last = self.sheet.out.nodes[parent as usize].last;
            if last != NONE {
                self.sheet.out.nodes[last as usize].group_end = true;
            }
        }
        Ok(())
    }

    fn keyframe(&mut self, text: u32, body: Block) -> R<()> {
        if self.sheet.out.nodes[self.run.parent as usize].kind == Kind::Keyframe {
            return error("Style rules may not be used within keyframe blocks.");
        }
        let mut names = Vec::new();
        for part in self.v.strs.get(text).split(',') {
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
        let text = self.v.strs.intern(&names.join(", "));
        let node = self.sheet.add_block(self.run.parent, Kind::Keyframe, text, 0, |e, n| e.is_rule_node(n))?;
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
        let mut list = self.sheet.media.parse_media(&mut self.v.strs, text)?;
        let mut sources = Vec::new();
        let outer = self.run.media;
        if outer != NONE {
            if let Some((merged, all)) = self.sheet.media.merge_media(&mut self.v.strs, outer, list, self.run.media_sources.clone()) {
                if merged == NONE {
                    return Ok(());
                }
                list = merged;
                sources = all;
            }
        }
        let text = self.sheet.media.texts[list as usize];
        let through = sources.clone();
        let node = self.sheet.add_block(self.run.parent, Kind::Media, text, list, |e, n| {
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
            inner = self.sheet.out.add(node, Kind::Rule, self.rule, self.run.rule_node);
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
        let node = self.sheet.add_block(self.run.parent, kind, text, 0, |e, n| e.is_rule_node(n))?;
        self.inside(node, body, !bare)
    }

    fn at_text(&mut self, name: Tpl, value: Tpl) -> R<u32> {
        let name = self.text_of(name)?;
        let value = self.text_of(value)?;
        let value = self.v.strs.get(value).trim();
        if value.is_empty() {
            return Ok(name);
        }
        let text = format!("{} {value}", self.v.strs.get(name));
        Ok(self.v.strs.intern(&text))
    }

    fn at_rule(&mut self, name: Tpl, value: Tpl, body: Block) -> R<()> {
        let text = self.at_text(name, value)?;
        let name = self.text_of(name)?;
        let name = &self.v.strs.get(name)[1..];
        let keyframes = unvendor(name) == "keyframes";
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
            let n = self.sheet.out.nodes[at as usize];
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
            let parsed = self.sheet.sels.parse_selector(&mut self.v.strs, text)?;
            let sel = self.sheet.sels.resolve_selector(&mut self.v.strs, parsed, self.run.outer_rule, self.run.outer_rule == NONE)?;
            self.rule_with(sel, body, NONE, NONE)?;
        }
        self.run.parent = parent;
        self.rule = rule;
        self.run.rule_node = rule_node;
        self.ends_at(NONE);
        Ok(())
    }

    // ---- calls ----------------------------------------------------------

    /// Adds the name of a call to an error that came out of it.
    #[cold]
    #[inline(never)]
    fn inside_of<T>(&self, what: &str, call: u32, mut e: Box<Error>) -> R<T> {
        if e.message.len() < 2000 {
            e.message.push_str(&format!("\n  in {what} {}", self.v.strs.get(self.ast.calls[call as usize].sym)));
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
            let v = self.v.unslash(v);
            self.run.stack.push(v);
        }
        self.run.stack.resize(base + params, V::Undef);
        if decl.rest {
            let v = self.v.arg_list(&[], Sep::Comma, false, NO_KEYWORDS);
            self.run.stack.push(v);
        }
        Ok((base, params + usize::from(decl.rest)))
    }

    pub fn arg_list_of(&mut self, args: &Args) -> R<ArgList> {
        let mut list = ArgList::default();
        for i in args.start..args.start + args.len {
            let v = self.expr(self.ast.extra[i as usize])?;
            list.pos.push(self.v.unslash(v));
        }
        for i in 0..args.named_len {
            let at = (args.named + i * 2) as usize;
            let v = self.expr(self.ast.extra[at + 1])?;
            list.named.push((self.ast.extra[at], self.v.unslash(v)));
        }
        if args.rest != NONE {
            let rest = self.expr(args.rest)?;
            self.spread(&mut list, rest)?;
            if args.keyword_rest != NONE {
                let map = self.expr(args.keyword_rest)?;
                match self.v.as_map(map) {
                    Some(m) => self.spread_map(&mut list, m)?,
                    None => return error("Variable keyword arguments must be a map."),
                }
            }
        }
        Ok(list)
    }

    fn spread(&mut self, list: &mut ArgList, rest: V) -> R<()> {
        match rest.k() {
            K::Map(m) => self.spread_map(list, self.v.maps[m as usize]),
            K::List(l) => {
                let l = self.v.lists[l as usize];
                list.sep = (l.sep != Sep::Undecided).then_some(l.sep);
                list.pos.extend(l.items().iter().map(|&v| self.v.unslash(v)));
                if l.is_args() && l.keywords != NO_KEYWORDS {
                    self.spread_map(list, self.v.maps[l.keywords as usize])?;
                }
                Ok(())
            }
            _ => {
                list.pos.push(self.v.unslash(rest));
                Ok(())
            }
        }
    }

    fn spread_map(&mut self, list: &mut ArgList, map: Map) -> R<()> {
        for e in map.entries() {
            let K::Str(_, key) = e.key.k() else {
                return error(format!("Variable keyword argument map must have string keys: {}", self.v.inspect(e.key)));
            };
            let name = self.v.strs.get(key);
            let sym = if name.contains('_') { self.v.strs.intern(&name.replace('_', "-")) } else { key };
            if list.named.iter().any(|n| n.0 == sym) {
                return error("Duplicate argument.");
            }
            list.named.push((sym, self.v.unslash(e.value)));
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
                        self.v.strs.get(sym)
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
                return error(format!("No parameter named ${}.", self.v.strs.get(n.0)));
            }
            return Ok((base, params));
        }
        let keywords = if list.named.is_empty() {
            NO_KEYWORDS
        } else {
            let entries: Vec<MapEntry> =
                list.named.iter().map(|&(k, v)| self.v.entry(V::Str(false, k), v)).collect();
            let K::Map(m) = self.v.map(&entries).k() else { unreachable!() };
            m
        };
        let v = self.v.arg_list(&list.pos[direct..], list.sep.unwrap_or(Sep::Comma), false, keywords);
        self.run.stack.push(v);
        Ok((base, params + 1))
    }

    /// Fills in defaults for the frame at `base`, which becomes current.
    fn defaults(&mut self, id: u32, base: usize) -> R<()> {
        let decl = self.ast.callables[id as usize];
        self.run.stack.resize(base + decl.slots as usize, V::Undef);
        for i in 0..decl.params_len {
            if self.run.stack[base + i as usize].is_undef() {
                let p = self.ast.params[(decl.params + i) as usize];
                if p.default == NONE {
                    return error(format!("Missing argument ${}.", self.v.strs.get(p.sym)));
                }
                let v = self.operand(p.default)?;
                self.run.stack[base + i as usize] = self.v.unslash(v);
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
        let mut id = self.vars.slots.mixin(call.slot);
        if id == NONE && self.modules.any_stars {
            if let Some(slot) = self.star_slot(call.module, Member::Mixin, call.sym, call.slot)? {
                id = self.vars.slots.mixin(slot);
            }
        }
        if id == NONE {
            return error(format!("Undefined mixin {}.", self.v.strs.get(call.sym)));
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
            if self.local(slot).is_undef() {
                let p = self.ast.params[(decl.params + i) as usize];
                if p.default == NONE {
                    return error(format!("Missing argument ${}.", self.v.strs.get(p.sym)));
                }
                let v = self.expr(p.default)?;
                self.set_local(slot, self.v.unslash(v));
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
        let given = &self.run.stack[base..base + args];
        let call = match self.vars.enter_function(id, given) {
            Ok(result) => {
                self.run.stack.truncate(base);
                return Ok(result);
            }
            Err(call) => call,
        };
        self.enter()?;
        let old_base = std::mem::replace(&mut self.run.base, base);
        self.defaults(id, base)?;
        let returned = self.exec(self.ast.callables[id as usize].body)?;
        if !returned {
            return error("Function finished without @return.");
        }
        self.run.base = old_base;
        self.run.stack.truncate(base);
        self.run.depth -= 1;
        self.vars.leave_function(call, self.run.ret);
        Ok(self.run.ret)
    }

    fn call(&mut self, id: u32) -> R<V> {
        let call = &self.ast.calls[id as usize];
        self.price_of_a_name(call.sym);
        let quick = call.quick;
        if quick != Quick::No
            && self.vars.slots.function(call.slot) == NONE
            && !(self.modules.any_stars && self.star_function(id)?)
        {
            let call = &self.ast.calls[id as usize];
            let at = call.args.start as usize;
            let v = self.operand(self.ast.extra[at])?;
            if quick == Quick::TypeOf {
                return Ok(V::Str(false, self.v.type_ids[builtins::type_index(&self.v, v)]));
            }
            let key = self.ast.extra[at + 1];
            if let (K::Map(m), Expr::Lit(key)) = (v.k(), self.ast.exprs[key as usize]) {
                let map = self.v.maps[m as usize];
                let call = &self.ast.calls[id as usize];
                let mut at = call.last_at;
                if call.last_map != m {
                    let found = self.v.map_find(map, self.ast.lits[key as usize]);
                    at = found.map_or(NONE, |i| i as u32);
                    let call = &mut self.ast.calls[id as usize];
                    (call.last_map, call.last_at) = (m, at);
                }
                return Ok(match quick {
                    Quick::MapHasKey => V::Bool(at != NONE),
                    _ if at == NONE => V::Null,
                    _ => self.v.unslash(map.entries()[at as usize].value),
                });
            }
            let key = self.operand(key)?;
            let map = builtins::the_map(&self.v, v, "map")?;
            let found = self.v.map_find(map, key);
            return Ok(match quick {
                Quick::MapHasKey => V::Bool(found.is_some()),
                _ => found.map_or(V::Null, |i| self.v.unslash(map.entries()[i].value)),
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
        let mut f = self.vars.slots.function(call.slot);
        if f == NONE && self.modules.any_stars {
            if let Some(slot) = self.star_slot(call.module, Member::Function, call.sym, call.slot)? {
                f = self.vars.slots.function(slot);
            }
        }
        if f & (BUILTIN | PLAIN) == 0 {
            let (base, args) = self.bind(f, &call.args)?;
            return self.run_function(f, base, args);
        }
        // Calculations and built-in functions, unless the name was defined.
        let builtin = call.sym.wrapping_sub(names::FIRST_BUILTIN);
        if let Some(b) = builtins::BUILTINS.get(builtin as usize) {
            if let Some(kind) = b.calc {
                if let Some(v) = self.calculation(kind, call.name, &call.args)? {
                    return Ok(v);
                }
            }
            self.modules.caller = call.module;
            let v = self.call_builtin(builtin, &call.args)?;
            return Ok(self.v.unslash(v));
        }
        let name = self.v.strs.get(call.name);
        if name.bytes().any(|b| b.is_ascii_uppercase()) {
            let lower = name.to_ascii_lowercase();
            let known = builtins::BUILTINS.iter().any(|b| b.calc.is_some() && b.name == lower);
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
        let mark = self.v.scratch.len();
        self.append_plain_call(name, args)?;
        Ok(V::Str(false, self.v.scratch_done(mark)))
    }

    fn append_plain_call(&mut self, name: u32, args: &Args) -> R<()> {
        if args.named_len > 0 || args.keyword_rest != NONE {
            return error("Plain CSS functions don't support keyword arguments.");
        }
        put(&mut self.v.scratch, self.v.strs.get(name).as_bytes());
        self.v.scratch.push(b'(');
        for i in 0..args.len {
            if i > 0 {
                put(&mut self.v.scratch, b", ");
            }
            let arg = self.ast.extra[(args.start + i) as usize];
            if self.append_direct(arg)?.is_none() {
                let v = self.operand(arg)?;
                self.v.scratch_write(v, true)?;
            }
        }
        if args.rest != NONE {
            let rest = self.operand(args.rest)?;
            if args.len > 0 {
                put(&mut self.v.scratch, b", ");
            }
            self.v.scratch_write(rest, true)?;
        }
        self.v.scratch.push(b')');
        Ok(())
    }

    /// Calls a function value with collected arguments.
    pub fn call_value(&mut self, f: u32, list: ArgList) -> R<V> {
        if f & BUILTIN != 0 {
            let v = self.call_builtin_list(f & !BUILTIN, list)?;
            return Ok(self.v.unslash(v));
        }
        if f & PLAIN != 0 {
            if !list.named.is_empty() {
                return error("Plain CSS functions don't support keyword arguments.");
            }
            let mut buf = self.v.strs.get(f & !PLAIN).as_bytes().to_vec();
            buf.push(b'(');
            for (i, &v) in list.pos.iter().enumerate() {
                if i > 0 {
                    put(&mut buf, b", ");
                }
                self.v.write(&mut buf, v, false, true)?;
            }
            buf.push(b')');
            let text = String::from_utf8(buf).unwrap();
            return Ok(self.v.str(false, &text));
        }
        let base = self.run.stack.len();
        let (base, args) = self.bind_list(f, base, list)?;
        self.run_function(f, base, args)
    }

    /// The function a name refers to now: a tagged id for `V::Func`.
    pub fn find_function(&mut self, sym: u32) -> R<Option<u32>> {
        let module = self.modules.caller;
        let mut slot = self.vars.slots.of(module, Member::Function, sym);
        if self.vars.slots.function(slot) == NONE && self.modules.any_stars {
            slot = self.star_slot(module, Member::Function, sym, slot)?.unwrap_or(slot);
        }
        let f = self.vars.slots.function(slot);
        if f != NONE {
            return Ok(Some(f));
        }
        let b = sym.wrapping_sub(names::FIRST_BUILTIN);
        let named = builtins::BUILTINS.get(b as usize).is_some_and(|b| !b.name.contains('.'));
        Ok(named.then_some(BUILTIN | b))
    }

    pub fn global_exists(&mut self, sym: u32) -> R<bool> {
        let slot = self.vars.slots.of(self.modules.caller, Member::Var, sym);
        Ok(!self.variable(slot)?.is_undef())
    }

    pub fn mixin_exists(&mut self, sym: u32) -> R<bool> {
        let module = self.modules.caller;
        let mut slot = self.vars.slots.of(module, Member::Mixin, sym);
        if self.vars.slots.mixin(slot) == NONE && self.modules.any_stars {
            slot = self.star_slot(module, Member::Mixin, sym, slot)?.unwrap_or(slot);
        }
        Ok(self.vars.slots.mixin(slot) != NONE)
    }

    /// The value of a global, which `as *` may supply. Undef if none does.
    #[inline]
    fn variable(&mut self, slot: u32) -> R<V> {
        self.price_of_a_name(slot);
        let v = self.vars.read_global(slot);
        if v.is_undef() && self.modules.any_stars {
            if let Some(slot) = self.star_variable(slot)? {
                return Ok(self.vars.read_global(slot));
            }
        }
        Ok(v)
    }

    // ---- expressions ----------------------------------------------------

    /// One hash lookup, if the build asks for what names would cost.
    #[inline(always)]
    fn price_of_a_name(&self, name: u32) {
        if cfg!(feature = "name-lookups") {
            std::hint::black_box(self.vars.slots.known(std::hint::black_box(0), Member::Var, name));
        }
    }

    /// `expr`, without a call for a literal or a local variable.
    #[inline(always)]
    pub fn operand(&mut self, e: u32) -> R<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Ok(self.ast.lits[l as usize]),
            Expr::Local(slot) if !self.local(slot).is_undef() => {
                self.price_of_a_name(slot);
                Ok(self.local(slot))
            }
            _ => self.expr(e),
        }
    }

    pub fn expr(&mut self, e: u32) -> R<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Ok(self.ast.lits[l as usize]),
            Expr::Local(slot) => {
                self.price_of_a_name(slot);
                defined(self.local(slot))
            }
            Expr::Global(slot) => {
                let v = self.variable(slot)?;
                defined(v)
            }
            Expr::Maybe(slot, global) => {
                let mut v = self.local(slot);
                if v.is_undef() {
                    v = self.variable(global)?;
                } else {
                    self.price_of_a_name(slot);
                }
                defined(v)
            }
            Expr::Call(c) => match self.call(c) {
                Ok(v) => Ok(v),
                Err(e) => self.inside_of("function", c, e),
            },
            Expr::Bin(op, a, b) => {
                let a = self.operand(a)?;
                let b = self.operand(b)?;
                self.v.binary(op, a, b)
            }
            Expr::If(parts) => {
                let at = parts as usize;
                let cond = self.operand(self.ast.extra[at])?;
                let e = self.ast.extra[at + if truthy(cond) { 1 } else { 2 }];
                let v = self.operand(e)?;
                Ok(self.v.unslash(v))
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
                    return Ok(self.v.list(&items[..l.len as usize], l.sep, l.brackets));
                }
                let mut items = Vec::with_capacity(l.len as usize);
                for i in 0..l.len {
                    items.push(self.operand(self.ast.extra[(l.start + i) as usize])?);
                }
                Ok(self.v.list(&items, l.sep, l.brackets))
            }
            Expr::Map(start, pairs) => {
                let mut values = Vec::with_capacity(pairs as usize * 2);
                for i in 0..pairs * 2 {
                    values.push(self.operand(self.ast.extra[(start + i) as usize])?);
                }
                self.v.map_from_pairs(&values)
            }
            Expr::Slash(a, b) => {
                let left = self.operand(a)?;
                let right = self.operand(b)?;
                let v = self.v.binary(Op::Div, left, right)?;
                match (v.k(), self.v.unslash(left).k(), self.v.unslash(right).k()) {
                    (K::Num(unit, n), K::Num(..), K::Num(..)) => {
                        Ok(self.v.slash(SlashNum { unit, n, left, right }))
                    }
                    _ => Ok(v),
                }
            }
            Expr::Paren(a) => self.operand(a),
            Expr::Neg(a) => {
                let v = self.value_of(a)?;
                match v.k() {
                    K::Num(u, n) => Ok(V::Num(u, -n)),
                    _ => self.v.prefixed(b'-', v),
                }
            }
            Expr::Pos(a) => {
                let v = self.value_of(a)?;
                match v.k() {
                    K::Num(..) => Ok(v),
                    _ => self.v.prefixed(b'+', v),
                }
            }
            Expr::UnaryDiv(a) => {
                let v = self.value_of(a)?;
                self.v.prefixed(b'/', v)
            }
            Expr::Parent => {
                self.vars.impure();
                // `@at-root` leaves the rule but not its `&`.
                if self.run.outer_rule == NONE {
                    return Ok(V::Null);
                }
                Ok(self.sheet.sels.selector_value(&mut self.v, self.run.outer_rule))
            }
            Expr::Css(a) => {
                let v = self.operand(a)?;
                let mark = self.v.scratch.len();
                self.v.scratch_write(v, true)?;
                Ok(V::Str(false, self.v.scratch_done(mark)))
            }
            Expr::NsVar(r) => {
                let slot = self.ns_target(r, Member::Var)?;
                self.ast.exprs[e as usize] = Expr::Global(slot);
                Ok(self.vars.read_global(slot))
            }
        }
    }

    fn value_of(&mut self, e: u32) -> R<V> {
        let v = self.expr(e)?;
        Ok(self.v.unslash(v))
    }

}

