//! Runs statements and expressions. Local variables live in slots of one
//! stack.

use super::call::{check_positional, place, simple_places, wrong_count, ArgList};
use super::loops::Loops;
use crate::files::{FileTree, Sources, Span};
use crate::program::*;
use crate::sheet::Sheet;
use crate::values::builtins::{self, calc_only, name_of, string, Ask, Builtin, Does, BUILTINS};
use crate::values::calc::CalcKind;
use crate::values::sass_modules::{behaves_as, builtin_function, builtin_mixin, builtin_module, builtin_variable};
use crate::values::*;
use crate::vars::{Config, Forward, Member, Used, Vars};

/// A content block with the frame it was written in.
#[derive(Clone, Copy)]
struct Content {
    block: u32,
    base: usize,
    outer: u32,
}

/// The point the program has reached.
struct Run<'a> {
    stack: Vec<V>,
    base: usize,
    ret: V,
    contents: Vec<Content>,
    content: u32,
    /// Of the names of nested declarations.
    prefix: String,
    file: u32,
    depth: u32,
    /// The module that called the built-in function now running.
    caller: u32,
    /// Nested `@import`s now running.
    importing: u32,
    /// Files by path and module: statements and slots.
    parsed: Vec<(u32, u32, Block, u32)>,
    sources: Sources<'a>,
}

pub struct Engine<'a> {
    tree: &'a FileTree,
    load_paths: &'a [String],
    v: Values<'a>,
    vars: Vars,
    ast: Ast,
    sheet: Sheet,
    loops: Loops,
    run: Run<'a>,
}

/// The value of a variable, unless it has none.
#[inline(always)]
fn defined(v: V) -> R<V> {
    if v.is_undef() { error("Undefined variable.") } else { Ok(v) }
}

/// The global built-in function whose name is this text: a tagged id for
/// `V::Func`.
fn global_function(name: u32) -> Option<u32> {
    let at = name.wrapping_sub(FIRST_NAME);
    BUILTINS.get(at as usize).filter(|b| !b.name.contains('.')).map(|_| BUILTIN | at)
}

const MAX_DEPTH: u32 = 400;

impl<'a> Engine<'a> {
    pub fn new(tree: &'a FileTree, load_paths: &'a [String], bump: &'a Bump) -> Self {
        Engine {
            tree,
            load_paths,
            v: Values::new(bump, BUILTINS.iter().map(|b| b.name)),
            vars: Vars::new(),
            ast: Ast::new(),
            sheet: Sheet::new(),
            loops: Loops::default(),
            run: Run {
                stack: Vec::with_capacity(4096),
                base: 0,
                ret: V::Null,
                contents: Vec::with_capacity(64),
                content: NONE,
                prefix: String::new(),
                file: NONE,
                depth: 0,
                caller: 0,
                importing: 0,
                parsed: Vec::new(),
                sources: Sources::default(),
            },
        }
    }

    // ---- files ----------------------------------------------------------

    pub fn compile(&mut self, entry: &str) -> R<String> {
        if !self.tree.has(entry) {
            return error(format!("no such file: {entry}"));
        }
        if !entry.ends_with(".scss") {
            return unsupported(format!("compiling {entry}"));
        }
        let path = self.v.intern(entry);
        self.vars.enter_module(path, Config::default());
        self.run_file(entry, 0)?;
        self.sheet.finish(&mut self.v, &self.run.sources)
    }

    fn run_file(&mut self, path: &str, module: u32) -> R<()> {
        self.run.depth += 1;
        if self.run.depth > MAX_DEPTH {
            return error("This file is already being loaded.");
        }
        let id = self.v.intern(path);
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
                let base = self.run.sources.add(id, src);
                let (block, slots) = Parser::new(
                    &mut self.v,
                    &mut self.ast,
                    &mut self.vars,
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

    fn resolve(&self, url: u32, import: bool) -> R<String> {
        self.tree.resolve(self.v.text(self.run.file), self.load_paths, self.v.text(url), import)
    }

    // ---- modules --------------------------------------------------------

    fn use_module(&mut self, id: u32) -> R<()> {
        let u = self.ast.uses[id as usize];
        if let Some(name) = self.v.text(u.url).strip_prefix("sass:").and_then(builtin_module) {
            return self.vars.use_built_in(&mut self.v, u.name, name, self.run.importing > 0);
        }
        self.not_imported()?;
        let mut config = Config::default();
        if u.with_len > 0 {
            let mut values = Vec::with_capacity(u.with_len as usize);
            for i in 0..u.with_len {
                let at = (u.with + i * 3) as usize;
                let v = self.expr(self.ast.extra[at + 1])?;
                values.push((self.ast.extra[at], self.v.unslash(v)));
            }
            config = self.vars.configure(values);
        }
        let (module, left) = self.load(u.url, config)?;
        if !left.is_empty() {
            return error("This variable was not declared with !default in the @used module.");
        }
        self.sheet.uses(module);
        self.vars.use_module(&self.v, u.name, module)
    }

    fn forward_module(&mut self, id: u32) -> R<()> {
        self.not_imported()?;
        let u = self.ast.uses[id as usize];
        let names = self.ast.extra[u.names as usize..(u.names + u.names_len) as usize].to_vec();
        let rule = Forward { prefix: u.name, names: &names, show: u.show, hide: u.hide };
        let mut passed = self.vars.pass_config(&mut self.v, rule);
        for i in 0..u.with_len {
            let at = (u.with + i * 3) as usize;
            let (sym, e, default) = (self.ast.extra[at], self.ast.extra[at + 1], self.ast.extra[at + 2] != 0);
            if self.vars.needs_value(&mut passed, sym, default) {
                let v = self.expr(e)?;
                passed.set(sym, self.v.unslash(v));
            }
        }
        let (module, left) = self.load(u.url, passed.take_config())?;
        self.vars.forward(&mut self.v, rule, module, &passed, &left)?;
        self.sheet.uses(module);
        Ok(())
    }

    fn not_imported(&self) -> R<()> {
        if self.run.importing > 0 {
            return unsupported("@import of a file that uses modules");
        }
        Ok(())
    }

    /// Runs the module unless it ran before. Returns it and the configuration
    /// that nothing used.
    fn load(&mut self, url: u32, config: Config) -> R<(u32, Config)> {
        let text = self.v.text(url);
        if text.starts_with("pkg:") || text.contains("://") {
            return unsupported("this kind of module URL");
        }
        let path = self.resolve(url, false)?;
        let id = self.v.intern(&path);
        if let Some(module) = self.vars.loaded(id, &config)? {
            self.sheet.repeat_comments(module)?;
            return Ok((module, config));
        }
        self.vars.enter_module(id, config);
        self.sheet.enter_module();
        let module = self.vars.module();
        self.run_file(&path, module)?;
        self.sheet.leave_module();
        Ok((module, self.vars.leave_module()))
    }

    // ---- statements -----------------------------------------------------

    /// Runs statements. True when `@return` ended them.
    fn exec(&mut self, block: Block) -> R<bool> {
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
                    slot = self.vars.assigned(&self.v, slot)?;
                    self.vars.set(slot, v);
                }
                Stmt::DefaultGlobalOver(slot, e, local) => {
                    let slot = self.vars.assigned(&self.v, slot)?;
                    let mut now = self.local(local);
                    if now.is_undef() {
                        now = self.vars.read(slot);
                    }
                    if now.is_unset() {
                        let v = self.operand(e)?;
                        let v = self.v.unslash(v);
                        self.vars.set(slot, v);
                    }
                }
                Stmt::DefaultGlobal(mut slot, e, top) => {
                    if let Some(v) = top.then(|| self.vars.take_configured(slot)).flatten() {
                        let slot = self.vars.assigned(&self.v, slot)?;
                        self.vars.set(slot, v);
                        continue;
                    }
                    slot = self.vars.assigned(&self.v, slot)?;
                    if self.vars.read(slot).is_unset() {
                        let v = self.operand(e)?;
                        let v = self.v.unslash(v);
                        self.vars.set(slot, v);
                    }
                }
                Stmt::SetMaybe(id) => self.set_maybe(id)?,
                Stmt::Clear(slot) => self.set_local(slot, V::Undef),
                Stmt::Rule(sel, body, span) => self.style_rule(sel, body, span)?,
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
                    if self.loops.run(&self.ast, &mut self.run.stack[self.run.base..], cond, body) {
                        continue;
                    }
                    while truthy(self.expr(cond)?) {
                        if self.exec(body)? {
                            return Ok(true);
                        }
                    }
                }
                Stmt::Content(call) => self.content(call)?,
                Stmt::Media(query, body, span) => self.media_rule(query, body, span)?,
                Stmt::Supports(cond, body, span) => {
                    let text = self.text_of(cond)?;
                    self.not_in_declaration("At-rules")?;
                    self.sheet.open_supports(text, span)?;
                    self.inside(body)?;
                }
                Stmt::At(id) => self.at_rule(id)?,
                Stmt::AtRoot(sel, body, span) => {
                    let opened = self.sheet.open_root(&self.v, None)?;
                    if sel.len == 0 {
                        self.exec(body)?;
                    } else {
                        self.style_rule(sel, body, span)?;
                    }
                    if opened {
                        self.sheet.close();
                    }
                }
                Stmt::AtRootQuery(query, body) => {
                    let query = self.text_of(query)?;
                    if self.sheet.open_root(&self.v, Some(query))? {
                        self.inside(body)?;
                    } else {
                        self.exec(body)?;
                    }
                }
                Stmt::Import(url) => {
                    let path = self.resolve(url, true)?;
                    self.run.importing += 1;
                    self.run_file(&path, self.vars.module())?;
                    self.run.importing -= 1;
                }
                Stmt::CssImport(text, span) => {
                    let text = self.text_of(text)?;
                    let text = format!("@import {}", self.v.text(text));
                    let text = self.v.intern(&text);
                    self.sheet.import(text, span);
                }
                Stmt::CustomDecl(d) => self.custom_declaration(d)?,
                Stmt::NestedDecl(d, body) => {
                    if self.ast.decls[d as usize].value != NONE {
                        self.declaration(d)?;
                    }
                    self.check_declaration()?;
                    let name = self.text_of(self.ast.decls[d as usize].name)?;
                    let old = self.run.prefix.clone();
                    self.run.prefix = format!("{old}{}-", self.v.text(name));
                    self.exec(body)?;
                    self.run.prefix = old;
                }
                Stmt::Comment(id) => self.comment(id)?,
                Stmt::Extend(text, optional) => {
                    let text = self.text_of(text)?;
                    self.sheet.extend(&mut self.v, text, optional)?;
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
                Stmt::DefineMixin(slot, id) => self.vars.define(Member::Mixin, slot, id),
                Stmt::DefineFunction(slot, id) => self.vars.define(Member::Function, slot, id),
                Stmt::SetNs(r, e, default) => {
                    let slot = self.vars.named_assigned(&self.v, self.ast.ns_refs[r as usize])?;
                    if !default || matches!(self.vars.read(slot).k(), K::Null) {
                        let v = self.operand(e)?;
                        let v = self.v.unslash(v);
                        self.vars.set(slot, v);
                    }
                }
                Stmt::SetBuiltIn(e, default) => {
                    if !default {
                        self.operand(e)?;
                        return error("Cannot modify built-in variable.");
                    }
                }
                Stmt::Use(id) => self.use_module(id)?,
                Stmt::Forward(id) => self.forward_module(id)?,
            }
        }
        Ok(false)
    }

    #[inline]
    fn local(&self, slot: u32) -> V {
        self.run.stack[self.run.base + slot as usize]
    }
    #[inline]
    fn set_local(&mut self, slot: u32, v: V) {
        self.run.stack[self.run.base + slot as usize] = v;
    }

    fn set_maybe(&mut self, id: u32) -> R<()> {
        let m = self.ast.maybes[id as usize];
        let local = self.local(m.slot);
        // Flow control at the top level sets globals that exist already.
        let existed = m.flow && !self.vars.read(m.global).is_undef();
        if m.flow && !existed && !self.vars.variable(&self.v, m.global)?.is_undef() {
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
            self.vars.set(m.global, v);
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
            for entry in self.v.map_at(m).entries() {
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
    fn text_of(&mut self, t: Tpl) -> R<u32> {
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
        let mark = self.v.draft();
        self.append_template(t, raw)?;
        Ok(self.v.intern_draft(mark))
    }

    fn append_template(&mut self, t: Tpl, raw: bool) -> R<()> {
        for i in t.start..t.start + t.len {
            let part = self.ast.extra[i as usize];
            if part & EXPR == 0 {
                self.v.draft_text(part);
            } else {
                let v = self.operand(part & !EXPR)?;
                match v.k() {
                    K::Str(_, id) if raw => self.v.draft_text(id),
                    _ => self.v.draft_value(v, false)?,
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
        let mark = self.v.draft();
        match self.ast.exprs[e as usize] {
            Expr::Text(false, t) => {
                self.append_template(t, true)?;
                self.v.draft_as_unquoted(mark);
                Ok(Some(self.v.draft() == mark))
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
                    let at = self.v.draft();
                    if !blank {
                        self.v.draft_bytes(sep);
                    }
                    let item = self.ast.extra[(l.start + i) as usize];
                    let empty = match self.append_direct(item)? {
                        Some(empty) => empty,
                        None => {
                            let v = self.operand(item)?;
                            let empty = self.v.is_blank(v);
                            if !empty {
                                self.v.draft_value(v, true)?;
                            }
                            empty
                        }
                    };
                    if empty {
                        self.v.cut_draft(at);
                    }
                    blank &= empty;
                }
                Ok(Some(blank))
            }
            Expr::Call(c) => {
                let call = self.ast.calls[c as usize];
                let plain = !call.namespaced
                    && call.slot != NONE
                    && self.function_of(&call)? == NONE
                    && call.sym.wrapping_sub(FIRST_NAME) as usize >= BUILTINS.len()
                    && !self.v.text(call.name).bytes().any(|b| b.is_ascii_uppercase());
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
        if !self.sheet.takes_declarations() {
            return error("Declarations may only be used within style rules.");
        }
        Ok(())
    }

    /// Fails inside the braces of `font: { ... }`.
    fn not_in_declaration(&self, what: &str) -> R<()> {
        if !self.run.prefix.is_empty() {
            return error(format!("{what} may not be used within nested declarations."));
        }
        Ok(())
    }

    fn declaration(&mut self, id: u32) -> R<()> {
        self.check_declaration()?;
        let d = self.ast.decls[id as usize];
        let mark = self.v.draft();
        self.append_template(d.name, false)?;
        let name_end = self.v.draft();
        if let Some(blank) = self.append_direct(d.value)? {
            if blank {
                let custom = self.run.prefix.is_empty() && self.v.drafted(mark..).starts_with(b"--");
                self.v.cut_draft(mark);
                return if custom { unsupported("an empty custom property") } else { Ok(()) };
            }
            self.print_declaration(mark, name_end, b": ", d.span);
            return Ok(());
        }
        let v = self.expr(d.value)?;
        if self.v.is_blank(v) && self.v.as_map(v).is_none_or(|m| m.len != 0) {
            let custom = self.run.prefix.is_empty() && self.v.drafted(mark..).starts_with(b"--");
            self.v.cut_draft(mark);
            return if custom { unsupported("an empty custom property") } else { Ok(()) };
        }
        self.v.draft_value(v, true)?;
        self.print_declaration(mark, name_end, b": ", d.span);
        Ok(())
    }

    /// Prints the name and value that sit in the scratch text after `mark`.
    fn print_declaration(&mut self, mark: usize, name_end: usize, colon: &[u8], span: Span) {
        let text = self.v.drafted(mark..);
        let (name, value) = text.split_at(name_end - mark);
        self.sheet.declaration([self.run.prefix.as_bytes(), name], colon, value, span);
        self.v.cut_draft(mark);
    }

    fn custom_declaration(&mut self, id: u32) -> R<()> {
        self.check_declaration()?;
        if !self.run.prefix.is_empty() {
            return error("Declarations whose names begin with \"--\" may not be nested.");
        }
        let d = self.ast.decls[id as usize];
        let Expr::Text(_, value) = self.ast.exprs[d.value as usize] else { unreachable!() };
        let mark = self.v.draft();
        self.append_template(d.name, false)?;
        let name_end = self.v.draft();
        self.append_template(value, true)?;
        let text = self.v.drafted(name_end..);
        if text.is_empty() {
            return unsupported("an empty custom property");
        }
        if text.contains(&b'\n') {
            return unsupported("a custom property over several lines");
        }
        self.print_declaration(mark, name_end, b":", d.span);
        Ok(())
    }

    fn comment(&mut self, id: u32) -> R<()> {
        if self.vars.in_function() {
            return Ok(());
        }
        let c = self.ast.comments[id as usize];
        let text = self.text_of(c.text)?;
        let s = self.v.text(text);
        if s.starts_with("/*# sourceMappingURL=") || s.starts_with("/*# sourceURL=") {
            return unsupported("source map comments");
        }
        self.sheet.comment(s, c.column as usize, c.span);
        Ok(())
    }

    fn style_rule(&mut self, sel: Tpl, body: Block, span: Span) -> R<()> {
        self.not_in_declaration("Style rules")?;
        let text = self.text_of(sel)?;
        if self.sheet.in_keyframes() {
            self.sheet.open_keyframe(&mut self.v, text, span)?;
            return self.inside(body);
        }
        self.sheet.open_rule(&mut self.v, text, span)?;
        self.exec(body)?;
        self.sheet.close_rule();
        Ok(())
    }

    /// Runs `body` in the block that was just opened, then closes it.
    fn inside(&mut self, body: Block) -> R<()> {
        self.exec(body)?;
        self.sheet.close();
        Ok(())
    }

    fn media_rule(&mut self, query: Tpl, body: Block, span: Span) -> R<()> {
        self.not_in_declaration("Media rules")?;
        let text = self.text_of(query)?;
        if self.sheet.open_media(&mut self.v, text, span)? {
            self.inside(body)?;
        }
        Ok(())
    }

    fn at_text(&mut self, name: Tpl, value: Tpl) -> R<u32> {
        let name = self.text_of(name)?;
        let value = self.text_of(value)?;
        let value = self.v.text(value).trim();
        if value.is_empty() {
            return Ok(name);
        }
        let text = format!("{} {value}", self.v.text(name));
        Ok(self.v.intern(&text))
    }

    fn at_rule(&mut self, id: u32) -> R<()> {
        let AtRule { name, value, body, span } = self.ast.at_rules[id as usize];
        let text = self.at_text(name, value)?;
        let Some(body) = body else {
            self.sheet.statement(text, span);
            return Ok(());
        };
        let name = self.text_of(name)?;
        self.not_in_declaration("At-rules")?;
        self.sheet.open_at_rule(&self.v.text(name)[1..], text, span)?;
        self.inside(body)
    }

    // ---- calls ----------------------------------------------------------

    /// Adds the name of a call to an error that came out of it.
    #[cold]
    #[inline(never)]
    fn inside_of<T>(&self, what: &str, call: u32, mut e: Box<Error>) -> R<T> {
        if e.message.len() < 2000 {
            e.message.push_str(&format!("\n  in {what} {}", self.v.text(self.ast.calls[call as usize].sym)));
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

    fn arg_list_of(&mut self, args: &Args) -> R<ArgList> {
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
            list.spread(&mut self.v, rest)?;
            if args.keyword_rest != NONE {
                let map = self.expr(args.keyword_rest)?;
                match self.v.as_map(map) {
                    Some(m) => list.spread_map(&mut self.v, m)?,
                    None => return error("Variable keyword arguments must be a map."),
                }
            }
        }
        Ok(list)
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
                        self.v.text(sym)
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
                return error(format!("No parameter named ${}.", self.v.text(n.0)));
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
                    return error(format!("Missing argument ${}.", self.v.text(p.sym)));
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
        self.vars.price_of_a_name(call.sym);
        if call.namespaced {
            // Only looked up once: a defined member stays where it is.
            call.slot = self.named(call.slot, Member::Mixin)?;
            self.ast.calls[at].slot = call.slot;
            self.ast.calls[at].namespaced = false;
        }
        let id = self.vars.callable(&self.v, Member::Mixin, call.module, call.sym, call.slot)?;
        if id == NONE {
            return error(format!("Undefined mixin {}.", self.v.text(call.sym)));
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
                    return error(format!("Missing argument ${}.", self.v.text(p.sym)));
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
        self.vars.price_of_a_name(call.sym);
        let quick = call.quick;
        if quick != Quick::No
            && self.vars.callable(&self.v, Member::Function, call.module, call.sym, call.slot)? == NONE
        {
            let at = call.args.start as usize;
            let v = self.operand(self.ast.extra[at])?;
            if quick == Quick::TypeOf {
                return Ok(V::Str(false, self.v.type_name(v)));
            }
            let key = self.ast.extra[at + 1];
            if let (K::Map(m), Expr::Lit(key)) = (v.k(), self.ast.exprs[key as usize]) {
                let map = self.v.map_at(m);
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
            call.slot = self.named(call.slot, Member::Function)?;
            self.ast.calls[id as usize].slot = call.slot;
            self.ast.calls[id as usize].namespaced = false;
        }
        if call.slot == NONE {
            let name = self.text_of(call.dynamic_name)?;
            return self.plain_call(name, &call.args);
        }
        let f = self.function_of(&call)?;
        if f & (BUILTIN | PLAIN) == 0 {
            let (base, args) = self.bind(f, &call.args)?;
            return self.run_function(f, base, args);
        }
        // Calculations and built-in functions, unless the name was defined.
        let builtin = call.sym.wrapping_sub(FIRST_NAME);
        if let Some(b) = BUILTINS.get(builtin as usize) {
            if let Some(kind) = b.calc {
                if let Some(v) = self.calculation(kind, call.name, &call.args)? {
                    return Ok(v);
                }
            }
            let v = self.call_builtin(builtin, &call.args, call.module)?;
            return Ok(self.v.unslash(v));
        }
        let name = self.v.text(call.name);
        if name.bytes().any(|b| b.is_ascii_uppercase()) {
            let lower = name.to_ascii_lowercase();
            let known = BUILTINS.iter().any(|b| b.calc.is_some() && b.name == lower);
            if known {
                return unsupported("calculations written in capitals");
            }
        }
        self.plain_call(call.name, &call.args)
    }

    /// The user function a call names, or NONE.
    #[inline(always)]
    fn function_of(&mut self, call: &Call) -> R<u32> {
        self.vars.callable(&self.v, Member::Function, call.module, call.sym, call.slot)
    }

    /// The slot of `ns.name`.
    fn named(&self, r: u32, member: Member) -> R<u32> {
        self.vars.named(&self.v, self.ast.ns_refs[r as usize], member)
    }

    // ---- built-in functions ---------------------------------------------

    #[inline(always)]
    fn run_builtin(&mut self, b: &Builtin, values: &[V]) -> R<V> {
        match b.does {
            Does::Compute(f) => f(&mut self.v, values),
            Does::Ask(ask) => self.answer(ask, values),
            Does::Nothing => unsupported(format!("{}()", b.name)),
        }
    }

    #[cold]
    #[inline(never)]
    fn answer(&mut self, ask: Ask, a: &[V]) -> R<V> {
        let sym = name_of(&mut self.v, a[0])?;
        let (_, name) = string(&self.v, a[0], "name")?;
        let module = a.get(if ask == Ask::GetFunction { 2 } else { 1 }).filter(|v| !v.is_unset());
        let module = module.map(|&v| string(&self.v, v, "module")).transpose()?.map(|s| s.1);
        if ask == Ask::GetFunction {
            if !a[1].is_undef() && truthy(a[1]) {
                if module.is_some() {
                    return error("$css and $module may not both be passed at once.");
                }
                return Ok(V::Func(PLAIN | name));
            }
            return match self.find_function(sym, module)?.or_else(|| global_function(sym).filter(|_| module.is_none())) {
                Some(f) if calc_only(f) => unsupported("a reference to a calculation function"),
                Some(f) => Ok(V::Func(f)),
                None => error(format!("Function not found: {}", self.v.text(name))),
            };
        }
        self.vars.impure();
        Ok(V::Bool(match ask {
            Ask::Variable => self.variable_exists(sym, module)?,
            // The global functions count whatever `$module` is, but only under
            // their exact name.
            Ask::Function => {
                self.find_function(sym, module)?.is_some() || global_function(name).is_some_and(|f| !calc_only(f))
            }
            _ => self.mixin_exists(sym, module)?,
        }))
    }

    /// Calls a built-in function. The call is in `module`.
    fn call_builtin(&mut self, index: u32, args: &Args, module: u32) -> R<V> {
        let b = &BUILTINS[index as usize];
        let count = args.len as usize;
        if args.named_len > 0 && args.rest == NONE && count >= 1 && count >= b.min {
            if let Some(v) = self.call_named(b, args, module)? {
                return Ok(v);
            }
        }
        if args.named_len > 0 || args.rest != NONE || count > 8 || b.params.len() > 8 || matches!(b.does, Does::Nothing) {
            let list = self.arg_list_of(args)?;
            self.run.caller = module;
            return self.call_builtin_list(index, list);
        }
        let mut values = [V::Undef; 8];
        for i in 0..count {
            let v = self.operand(self.ast.extra[args.start as usize + i])?;
            values[i] = self.v.unslash(v);
        }
        if count > b.params.len() && !b.rest || count < b.min {
            return wrong_count(b, count);
        }
        self.run.caller = module;
        self.run_builtin(b, &values[..b.params.len().max(count)])
    }

    /// Every required argument by position and others by name. None, before it
    /// evaluates anything, if it is not this simple.
    fn call_named(&mut self, b: &Builtin, args: &Args, module: u32) -> R<Option<V>> {
        let named = args.named as usize;
        let count = args.len as usize;
        let names = (0..args.named_len as usize).map(|i| self.v.text(self.ast.extra[named + i * 2]));
        let Some(places) = simple_places(b, count, names) else { return Ok(None) };
        let mut values = [V::Undef; 12];
        for i in 0..count {
            let v = self.operand(self.ast.extra[args.start as usize + i])?;
            values[i] = self.v.unslash(v);
        }
        for i in 0..args.named_len as usize {
            let v = self.operand(self.ast.extra[named + i * 2 + 1])?;
            values[places[i]] = self.v.unslash(v);
        }
        check_positional(b, count)?;
        self.run.caller = module;
        self.run_builtin(b, &values[..b.params.len()]).map(Some)
    }

    fn call_builtin_list(&mut self, index: u32, mut list: ArgList) -> R<V> {
        let b = &BUILTINS[index as usize];
        if b.name == "call" {
            if list.pos.is_empty() {
                return unsupported("call() with a named function argument");
            }
            let f = list.pos.remove(0);
            return match f.k() {
                K::Func(f) => self.call_value(f, list),
                _ => unsupported(format!("call() with {}", self.v.inspect(f))),
            };
        }
        let values = place(&self.v, b, list)?;
        self.run_builtin(b, &values)
    }

    /// A function Sass does not know, passed through as CSS.
    fn plain_call(&mut self, name: u32, args: &Args) -> R<V> {
        let mark = self.v.draft();
        self.append_plain_call(name, args)?;
        Ok(V::Str(false, self.v.intern_draft(mark)))
    }

    fn append_plain_call(&mut self, name: u32, args: &Args) -> R<()> {
        if args.named_len > 0 || args.keyword_rest != NONE {
            return error("Plain CSS functions don't support keyword arguments.");
        }
        self.v.draft_text(name);
        self.v.draft_bytes(b"(");
        for i in 0..args.len {
            if i > 0 {
                self.v.draft_bytes(b", ");
            }
            let arg = self.ast.extra[(args.start + i) as usize];
            if self.append_direct(arg)?.is_none() {
                let v = self.operand(arg)?;
                self.v.draft_value(v, true)?;
            }
        }
        if args.rest != NONE {
            let rest = self.operand(args.rest)?;
            if args.len > 0 {
                self.v.draft_bytes(b", ");
            }
            self.v.draft_value(rest, true)?;
        }
        self.v.draft_bytes(b")");
        Ok(())
    }

    /// Calls a function value with collected arguments.
    fn call_value(&mut self, f: u32, list: ArgList) -> R<V> {
        if f & BUILTIN != 0 {
            let v = self.call_builtin_list(f & !BUILTIN, list)?;
            return Ok(self.v.unslash(v));
        }
        if f & (PLAIN | MEMBER) == MEMBER {
            let name = self.v.intern_static(behaves_as(f & !MEMBER)?);
            return self.call_value(BUILTIN | (name - FIRST_NAME), list);
        }
        if f & PLAIN != 0 {
            if !list.named.is_empty() {
                return error("Plain CSS functions don't support keyword arguments.");
            }
            let mut buf = self.v.text(f & !PLAIN).as_bytes().to_vec();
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

    // The next three look for a member the way the built-in function that is
    // running does: through a namespace of the module that called it, or among
    // what is in sight there.

    /// The function of that name: a tagged id for `V::Func`. It is not one of
    /// the global built-in functions.
    fn find_function(&mut self, sym: u32, ns: Option<u32>) -> R<Option<u32>> {
        let own = self.find(Member::Function, sym, ns)?;
        let name = self.v.text(sym);
        match (own, self.find_built_in(ns, |m| builtin_function(m, name))?) {
            // The only one that is the same function as the global one.
            (NONE, Some(_)) if name == "ie-hex-str" => Ok(global_function(sym)),
            (NONE, built_in) => Ok(built_in.map(|f| MEMBER | f)),
            (own, None) => Ok(Some(own)),
            _ => unsupported("a function that a built-in module used with `as *` has too"),
        }
    }

    fn mixin_exists(&mut self, sym: u32, ns: Option<u32>) -> R<bool> {
        let own = self.find(Member::Mixin, sym, ns)?;
        let name = self.v.text(sym);
        Ok(own != NONE || self.find_built_in(ns, |m| builtin_mixin(m, name).then_some(()))?.is_some())
    }

    fn variable_exists(&mut self, sym: u32, ns: Option<u32>) -> R<bool> {
        let own = match self.module_named(ns)? {
            Some(module) => self.vars.has_variable(&self.v, module, sym),
            None if ns.is_some() => false,
            None => {
                let slot = self.vars.slot(self.run.caller, Member::Var, sym);
                !self.vars.variable(&self.v, slot)?.is_undef()
            }
        };
        let name = self.v.text(sym);
        Ok(own || self.find_built_in(ns, |m| builtin_variable(m, name))?.is_some())
    }

    /// The user function or mixin, or NONE.
    fn find(&mut self, member: Member, sym: u32, ns: Option<u32>) -> R<u32> {
        match self.module_named(ns)? {
            Some(module) => Ok(self.vars.callable_of(&self.v, module, member, sym)),
            None if ns.is_some() => Ok(NONE),
            None => {
                let module = self.run.caller;
                let slot = self.vars.slot(module, member, sym);
                self.vars.callable(&self.v, member, module, sym, slot)
            }
        }
    }

    /// The module a namespace stands for, unless it is a built-in one.
    fn module_named(&self, ns: Option<u32>) -> R<Option<u32>> {
        let Some(ns) = ns else { return Ok(None) };
        Ok(match self.vars.used_as(&self.v, self.run.caller, ns)? {
            Used::Module(module) => Some(module),
            Used::BuiltIn(_) => None,
        })
    }

    /// What `has` finds in the built-in module of that namespace, or in those
    /// used with `as *`.
    fn find_built_in<T>(&self, ns: Option<u32>, has: impl Fn(&'static str) -> Option<T>) -> R<Option<T>> {
        let caller = self.run.caller;
        let Some(ns) = ns else {
            return self.vars.star_built_in(caller, has);
        };
        Ok(match self.vars.used_as(&self.v, caller, ns)? {
            Used::BuiltIn(name) => has(name),
            Used::Module(_) => None,
        })
    }

    /// The value of a global, which `as *` may supply. Undef if none does.
    #[inline]
    fn variable(&mut self, slot: u32) -> R<V> {
        self.vars.price_of_a_name(slot);
        self.vars.variable(&self.v, slot)
    }

    // ---- calculations ---------------------------------------------------

    /// Evaluates a calculation, or returns `None` if the Sass function of
    /// the same name applies instead.
    fn calculation(&mut self, kind: CalcKind, name: u32, args: &Args) -> R<Option<V>> {
        let simple = args.named_len == 0 && args.rest == NONE;
        if kind == CalcKind::Abs && simple && args.len == 1 {
            // A number in a variable, by far the commonest argument.
            if let Expr::Local(slot) = self.ast.exprs[self.ast.extra[args.start as usize] as usize] {
                if let K::Num(u, n) = self.local(slot).k() {
                    return Ok(Some(V::Num(u, n.abs())));
                }
            }
        }
        if kind.legacy() {
            let safe = simple
                && (args.start..args.start + args.len).all(|i| self.calc_safe(self.ast.extra[i as usize]));
            if !safe {
                return Ok(None);
            }
        } else if !simple {
            return error("Keyword and rest arguments can't be used with calculations.");
        }
        if kind == CalcKind::Other {
            return unsupported(format!("{}()", self.v.text(name)));
        }
        if args.len == 0 {
            return error("Missing argument.");
        }
        let legacy = kind.legacy();
        let mut values = Vec::with_capacity(args.len as usize);
        for i in 0..args.len {
            let v = self.calc_operand(self.ast.extra[(args.start + i) as usize], legacy)?;
            values.push(self.v.calc_simplify(v)?);
        }
        self.v.calculate(kind, name, &values).map(Some)
    }

    /// Whether an expression could be part of a calculation.
    fn calc_safe(&self, e: u32) -> bool {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Num(..) => true,
                K::Str(false, id) => !self.v.text(id).starts_with(['!', '#']),
                _ => false,
            },
            Expr::Local(_)
            | Expr::Maybe(..)
            | Expr::Global(_)
            | Expr::NsVar(_)
            | Expr::Call(_)
            | Expr::If(_)
            | Expr::Text(false, _) => true,
            Expr::Paren(a) => self.calc_safe(a),
            Expr::Bin(Op::Add | Op::Sub | Op::Mul | Op::Div, a, b) | Expr::Slash(a, b) => {
                self.calc_safe(a) && self.calc_safe(b)
            }
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
                l.sep == Sep::Space
                    && !l.brackets
                    && (l.start..l.start + l.len).all(|i| self.calc_safe(self.ast.extra[i as usize]))
            }
            _ => false,
        }
    }

    fn calc_operand(&mut self, e: u32, legacy: bool) -> R<V> {
        let v = match self.ast.exprs[e as usize] {
            Expr::Paren(inner) => {
                let v = self.calc_operand(inner, legacy)?;
                if let K::Str(false, id) = v.k() {
                    let text = format!("({})", self.v.text(id));
                    self.v.str(false, &text)
                } else {
                    v
                }
            }
            Expr::Bin(op @ (Op::Add | Op::Sub | Op::Mul | Op::Div), a, b) => {
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                return self.v.calc_operate(op, a, b, legacy);
            }
            Expr::Slash(a, b) => {
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                return self.v.calc_operate(Op::Div, a, b, legacy);
            }
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Str(false, id) => match self.v.text(id).to_ascii_lowercase().as_str() {
                    "pi" => V::Num(0, std::f64::consts::PI),
                    "e" => V::Num(0, std::f64::consts::E),
                    "infinity" => V::Num(0, f64::INFINITY),
                    "-infinity" => V::Num(0, f64::NEG_INFINITY),
                    "nan" => V::Num(0, f64::NAN),
                    _ => V::Str(false, id),
                },
                K::List(_) => return unsupported("a list in a calculation"),
                _ => self.ast.lits[l as usize],
            },
            Expr::Local(_)
            | Expr::Maybe(..)
            | Expr::Global(_)
            | Expr::NsVar(_)
            | Expr::Call(_)
            | Expr::If(_)
            | Expr::Text(false, _) => self.expr(e)?,
            Expr::List(_) => return unsupported("a list in a calculation"),
            _ => return error("This expression can't be used in a calculation."),
        };
        let v = self.v.unslash(v);
        match v.k() {
            K::Num(..) | K::Calc(_) | K::Str(false, _) | K::CalcOp(_) => Ok(v),
            _ => error(format!("Value {} can't be used in a calculation.", self.v.inspect(v))),
        }
    }

    // ---- expressions ----------------------------------------------------

    /// `expr`, without a call for a literal or a local variable.
    #[inline(always)]
    fn operand(&mut self, e: u32) -> R<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Ok(self.ast.lits[l as usize]),
            Expr::Local(slot) if !self.local(slot).is_undef() => {
                self.vars.price_of_a_name(slot);
                Ok(self.local(slot))
            }
            _ => self.expr(e),
        }
    }

    fn expr(&mut self, e: u32) -> R<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Ok(self.ast.lits[l as usize]),
            Expr::Local(slot) => {
                self.vars.price_of_a_name(slot);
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
                    self.vars.price_of_a_name(slot);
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
                Ok(self.sheet.parent_selector(&mut self.v))
            }
            Expr::Css(a) => {
                let v = self.operand(a)?;
                let mark = self.v.draft();
                self.v.draft_value(v, true)?;
                Ok(V::Str(false, self.v.intern_draft(mark)))
            }
            Expr::NsVar(r) => {
                let slot = self.named(r, Member::Var)?;
                self.ast.exprs[e as usize] = Expr::Global(slot);
                Ok(self.vars.read(slot))
            }
        }
    }

    fn value_of(&mut self, e: u32) -> R<V> {
        let v = self.expr(e)?;
        Ok(self.v.unslash(v))
    }
}
