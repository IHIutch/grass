//! SCSS parser. A whole file is parsed before any of it runs. Variables are
//! resolved to slots here, following Sass's scope rules.

use super::ast::*;
use crate::values::builtins::BUILTINS;
use crate::values::names::*;
use crate::values::sass_modules::{builtin_function, builtin_module, builtin_variable};
use crate::values::*;
use crate::vars::{Member, Slots};

struct Local {
    sym: u32,
    slot: u32,
    /// Global slot to fall back on, if the variable may not exist.
    global: u32,
    scope: u32,
}

/// Slots of one callable, or of a file's top-level blocks.
#[derive(Default)]
struct Frame {
    locals: Vec<Local>,
    next: u32,
    max: u32,
    scope: u32,
    /// Slots that each open scope must clear when it starts.
    clears: Vec<Vec<u32>>,
    /// Open loops, outermost first.
    loops: Vec<OpenLoop>,
    /// Variables read or set inside loops while no local of that name was sure
    /// to exist.
    reads: Vec<u32>,
    /// Locals that hid another until their scope ended.
    hid: Vec<u32>,
    /// Variables that `!global` set in sight of a local of that name.
    passed: Vec<u32>,
    /// How many locals existed where the innermost content block starts.
    outside: usize,
}

/// A loop has one scope for all its rounds, so a variable set in the body can
/// be read earlier in the next round.
struct OpenLoop {
    scope: u32,
    /// Where its part of `reads` starts.
    reads: usize,
    carried: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum In {
    File,
    Mixin,
    Function,
}

pub struct Parser<'e, 'a> {
    v: &'e mut Values<'a>,
    ast: &'e mut Ast,
    slots: &'e mut Slots,
    /// Variables of this module that `with` can set.
    configurable: &'e mut Vec<u32>,
    s: &'a [u8],
    src: &'a str,
    pub at: usize,
    module: u32,
    /// Offset of this file in the text of the whole program.
    base: u32,
    frame: Frame,
    kind: In,
    /// Inside a style rule, mixin, content block or unknown at-rule, where
    /// declarations may be written.
    declares: bool,
    /// Inside a style rule, mixin or content block.
    extends: bool,
    /// Only `@if` and loops enclose this point.
    flow_only: bool,
    /// `/` divides here.
    in_parens: bool,
    /// How many times it did although it could have separated numbers.
    paren_slashes: u32,
    /// In a function that is always a calculation.
    strict_calc: bool,
    in_calc: bool,
    has_content: bool,
    tmp: Vec<Stmt>,
    pool: Vec<Vec<u32>>,
    depth: u32,
    seen_non_use: bool,
    /// Inside the braces of `font: { ... }`.
    in_declaration: bool,
    /// Namespaces so far, with the name of the module if it is built in.
    namespaces: Vec<(u32, Option<&'static str>)>,
    /// Modules used with `as *`: the built-in ones, and whether there are others.
    star_builtins: Vec<&'static str>,
    stars: bool,
    /// Globals that `!global` sets below the top level.
    deep_globals: Vec<u32>,
}

impl<'e, 'a> Parser<'e, 'a> {
    pub fn new(
        v: &'e mut Values<'a>,
        ast: &'e mut Ast,
        slots: &'e mut Slots,
        configurable: &'e mut Vec<u32>,
        src: &'a str,
        module: u32,
        base: u32,
    ) -> Self {
        Parser {
            v,
            ast,
            slots,
            configurable,
            s: src.as_bytes(),
            src,
            at: usize::from(src.starts_with('\u{feff}')) * 3,
            module,
            base,
            frame: Frame::default(),
            kind: In::File,
            declares: false,
            extends: false,
            flow_only: true,
            in_parens: false,
            paren_slashes: 0,
            strict_calc: false,
            in_calc: false,
            has_content: false,
            tmp: Vec::with_capacity(64),
            pool: Vec::new(),
            depth: 0,
            seen_non_use: false,
            in_declaration: false,
            namespaces: Vec::new(),
            star_builtins: Vec::new(),
            stars: false,
            deep_globals: Vec::new(),
        }
    }

    /// Parses the file. Returns its statements and the slots they need.
    pub fn file(mut self) -> R<(Block, u32)> {
        if self.s[self.at..].starts_with(b"@charset") {
            while self.at < self.s.len() && self.peek() != b';' {
                self.at += 1;
            }
            self.at += 1;
        }
        let block = self.statements(true)?;
        Ok((block, self.frame.max))
    }

    // ---- characters -----------------------------------------------------

    #[inline]
    fn peek(&self) -> u8 {
        if self.at < self.s.len() {
            self.s[self.at]
        } else {
            0
        }
    }
    #[inline]
    fn peek_at(&self, n: usize) -> u8 {
        self.s.get(self.at + n).copied().unwrap_or(0)
    }
    fn err<T>(&self, message: &str) -> R<T> {
        let line = 1 + self.s[..self.at.min(self.s.len())].iter().filter(|&&b| b == b'\n').count();
        error(format!("{message} (line {line})"))
    }
    fn todo<T>(&self, message: &str) -> R<T> {
        let line = 1 + self.s[..self.at.min(self.s.len())].iter().filter(|&&b| b == b'\n').count();
        unsupported(format!("{message} (line {line})"))
    }
    /// Dart Sass reports this only when the code runs, and accepts it otherwise.
    fn err_if_run<T>(&self, message: &str) -> R<T> {
        self.todo(message)
    }
    fn expect(&mut self, c: u8) -> R<()> {
        if self.peek() != c {
            return self.err(&format!("expected \"{}\".", c as char));
        }
        self.at += 1;
        Ok(())
    }

    /// Skips whitespace and comments.
    #[inline]
    fn ws(&mut self) -> R<()> {
        loop {
            let c = self.peek();
            if is_space(c) {
                self.at += 1 + spaces(&self.s[self.at + 1..]);
            } else if c == b'/' && matches!(self.peek_at(1), b'/' | b'*') {
                self.comment()?;
            } else {
                return Ok(());
            }
        }
    }

    fn comment(&mut self) -> R<()> {
        if self.peek_at(1) == b'/' {
            self.at += memchr(b'\n', &self.s[self.at..]);
            return Ok(());
        }
        self.at += 2;
        loop {
            self.at += memchr(b'*', &self.s[self.at..]);
            if self.at >= self.s.len() {
                return self.err("expected more input.");
            }
            self.at += 1;
            if self.peek() == b'/' {
                self.at += 1;
                return Ok(());
            }
        }
    }

    fn starts_ident(&self) -> bool {
        self.starts_ident_at(0)
    }
    fn starts_ident_at(&self, n: usize) -> bool {
        let c = self.peek_at(n);
        is_name_start(c)
            || c == b'\\'
            || c == b'-' && (is_name_start(self.peek_at(n + 1)) || matches!(self.peek_at(n + 1), b'-' | b'\\'))
    }
    /// Whether an identifier starts here, counting `#{`.
    fn starts_interp_ident(&self) -> bool {
        let n = usize::from(self.peek() == b'-');
        self.starts_ident() || self.peek_at(n) == b'#' && self.peek_at(n + 1) == b'{'
    }

    #[inline]
    fn ident(&mut self) -> R<&'a str> {
        if !is_name_start(self.peek()) && !self.starts_ident() {
            return self.err("Expected identifier.");
        }
        let start = self.at;
        self.name_rest()?;
        Ok(&self.src[start..self.at])
    }

    #[inline]
    fn name_rest(&mut self) -> R<()> {
        loop {
            self.at += name_len(&self.s[self.at..]);
            if self.peek() != b'\\' {
                return Ok(());
            }
            let next = self.peek_at(1);
            // An escape a name does not need is dropped from it.
            if is_name(next) || is_space(next) || next == 0 {
                return self.todo("this escape in an identifier");
            }
            self.at += 2;
        }
    }

    /// The id variables, functions and mixins go by: `_` and `-` are equal.
    #[inline]
    fn symbol(&mut self, name: &'a str) -> u32 {
        let id = self.v.strs.intern_static(name);
        let known = self.v.symbols.get(id);
        if known != NONE {
            return known;
        }
        let sym = if name.contains('_') { self.v.strs.intern(&name.replace('_', "-")) } else { id };
        self.v.symbols.set(id, sym);
        sym
    }

    // ---- templates ------------------------------------------------------

    fn tpl(&mut self, parts: &[u32]) -> Tpl {
        let start = self.ast.extra.len() as u32;
        put_ids(&mut self.ast.extra, parts);
        Tpl { start, len: parts.len() as u32 }
    }

    /// An empty list from the pool.
    fn vec(&mut self) -> Vec<u32> {
        self.pool.pop().unwrap_or_else(|| Vec::with_capacity(16))
    }

    /// Stores a list from the pool as a template and gives it back.
    fn tpl_of(&mut self, mut parts: Vec<u32>) -> Tpl {
        let t = self.tpl(&parts);
        parts.clear();
        self.pool.push(parts);
        t
    }

    fn part(&mut self, parts: &mut Vec<u32>, from: usize, to: usize) {
        if to > from {
            let id = self.v.strs.intern_static(&self.src[from..to]);
            parts.push(id);
        }
    }

    /// At `#{`: parses to the matching brace.
    fn interpolation(&mut self) -> R<u32> {
        self.at += 2;
        let (parens, calc) = (self.in_parens, self.in_calc);
        self.in_parens = false;
        self.in_calc = false;
        self.ws()?;
        let e = self.expression()?;
        self.in_parens = parens;
        self.in_calc = calc;
        self.ws()?;
        self.expect(b'}')?;
        Ok(e | EXPR)
    }

    fn interp_ident(&mut self) -> R<Tpl> {
        let mut parts = self.vec();
        let mut from = self.at;
        loop {
            self.name_rest()?;
            if self.peek() == b'#' && self.peek_at(1) == b'{' {
                self.part(&mut parts, from, self.at);
                let e = self.interpolation()?;
                parts.push(e);
                from = self.at;
            } else {
                break;
            }
        }
        self.part(&mut parts, from, self.at);
        if parts.is_empty() {
            return self.err("Expected identifier.");
        }
        Ok(self.tpl_of(parts))
    }

    /// Text up to `{`, `;` or `}`, with interpolation. Trims the end.
    fn raw_until_block(&mut self) -> R<Tpl> {
        let mut parts = self.vec();
        let mut from = self.at;
        let mut brackets = 0;
        // One bit per open bracket: 1 for `[`.
        let mut kinds = 0u64;
        loop {
            match self.peek() {
                0 if self.at >= self.s.len() => break,
                b'{' | b'}' | b';' if brackets == 0 => break,
                c @ (b'(' | b'[') => {
                    brackets += 1;
                    kinds = kinds << 1 | u64::from(c == b'[');
                    self.at += 1;
                }
                c @ (b')' | b']') => {
                    if brackets == 0 || brackets > 64 || kinds & 1 != u64::from(c == b']') {
                        return self.todo("unbalanced brackets");
                    }
                    brackets -= 1;
                    kinds >>= 1;
                    self.at += 1;
                }
                b'#' if self.peek_at(1) == b'{' => {
                    self.part(&mut parts, from, self.at);
                    let e = self.interpolation()?;
                    parts.push(e);
                    from = self.at;
                }
                b'/' if self.peek_at(1) == b'/' => {
                    if brackets > 0 {
                        return self.todo("// inside brackets");
                    }
                    self.part(&mut parts, from, self.at);
                    self.comment()?;
                    from = self.at;
                }
                b'/' if self.peek_at(1) == b'*' => self.comment()?,
                b'"' | b'\'' => {
                    self.part(&mut parts, from, self.at);
                    self.raw_string(&mut parts)?;
                    from = self.at;
                }
                b'\\' => self.at += 2,
                _ => {
                    self.at += 1;
                    while self.at < self.s.len() && !stops_raw(self.s[self.at]) {
                        self.at += 1;
                    }
                }
            }
        }
        if brackets > 0 {
            return self.todo("unbalanced brackets");
        }
        let mut to = self.at;
        while to > from && is_space(self.s[to - 1]) {
            to -= 1;
        }
        self.part(&mut parts, from, to);
        // The last part may be nothing but the space before a comment.
        while parts.last().is_some_and(|&p| p & EXPR == 0 && self.v.strs.get(p).trim_end().is_empty()) {
            parts.pop();
        }
        Ok(self.tpl_of(parts))
    }

    /// A string copied as written, quotes and escapes included.
    fn raw_string(&mut self, parts: &mut Vec<u32>) -> R<()> {
        let quote = self.peek();
        let mut from = self.at;
        self.at += 1;
        loop {
            match self.peek() {
                c if c == quote => {
                    self.at += 1;
                    self.part(parts, from, self.at);
                    return Ok(());
                }
                0 | b'\n' => return self.err("Expected quote."),
                b'\\' => self.at += 2,
                b'#' if self.peek_at(1) == b'{' => {
                    self.part(parts, from, self.at);
                    let e = self.interpolation()?;
                    parts.push(e);
                    from = self.at;
                }
                _ => self.at += 1,
            }
        }
    }

    // ---- scopes ---------------------------------------------------------

    fn new_slot(&mut self) -> u32 {
        let slot = self.frame.next;
        self.frame.next += 1;
        self.frame.max = self.frame.max.max(self.frame.next);
        slot
    }

    fn declare(&mut self, sym: u32, global: u32) -> u32 {
        let slot = self.new_slot();
        let scope = self.frame.scope;
        self.frame.locals.push(Local { sym, slot, global, scope });
        slot
    }

    /// Declares a variable that may not exist when it is read, so its scope
    /// clears it on entry. No inner block that ran since may have used its slot.
    fn declare_maybe(&mut self, sym: u32) -> (u32, u32) {
        let global = self.slots.of(self.module, Member::Var, sym);
        self.frame.next = self.frame.max;
        let slot = self.declare(sym, global);
        self.frame.clears.last_mut().unwrap().push(slot);
        (slot, global)
    }

    fn local(&self, sym: u32) -> Option<&Local> {
        self.frame.locals.iter().rev().find(|l| l.sym == sym)
    }

    /// Parses `{ ... }` in a new scope.
    fn block(&mut self, flow: bool) -> R<Block> {
        self.ws()?;
        self.expect(b'{')?;
        self.scoped(flow, |p| {
            let block = p.statements(false)?;
            p.expect(b'}')?;
            Ok(block)
        })
    }

    /// Parses a block that may hold declarations, and `@extend` if asked.
    fn declaring(&mut self, extends: bool, f: impl FnOnce(&mut Self) -> R<Block>) -> R<Block> {
        let was = (self.declares, self.extends);
        self.declares = true;
        self.extends |= extends;
        let block = f(self)?;
        (self.declares, self.extends) = was;
        Ok(block)
    }

    fn scoped(&mut self, flow: bool, f: impl FnOnce(&mut Self) -> R<Block>) -> R<Block> {
        let (block, clears) = self.scope(flow, f)?;
        if clears.is_empty() {
            return Ok(block);
        }
        let start = self.ast.stmts.len() as u32;
        self.ast.stmts.extend(clears.iter().map(|&s| Stmt::Clear(s)));
        self.ast.stmts.extend_from_within(block.start as usize..(block.start + block.len) as usize);
        Ok(Block { start, len: block.len + clears.len() as u32 })
    }

    /// The rest of a loop: the condition of `@while`, then the body. `vars`
    /// are set by the loop itself. Returns the condition, their slots and the
    /// body.
    fn loop_scope(&mut self, vars: &[u32], has_condition: bool) -> R<(u32, Vec<u32>, Block)> {
        let start = self.at;
        let mut carried: Vec<u32> = Vec::new();
        loop {
            let (mut cond, mut slots) = (NONE, Vec::new());
            let mut more = Vec::new();
            let (body, clears) = self.scope(true, |p| {
                let (scope, reads) = (p.frame.scope, p.frame.reads.len());
                for &sym in &carried {
                    p.declare_maybe(sym);
                }
                slots.extend(vars.iter().map(|&s| p.declare(s, NONE)));
                p.frame.loops.push(OpenLoop { scope, reads, carried: Vec::new() });
                if has_condition {
                    cond = p.expression()?;
                    p.ws()?;
                }
                p.expect(b'{')?;
                let block = p.statements(false)?;
                p.expect(b'}')?;
                more = p.frame.loops.pop().unwrap().carried;
                if p.frame.loops.is_empty() || !more.is_empty() {
                    p.frame.reads.truncate(reads);
                }
                Ok(block)
            })?;
            if more.is_empty() {
                // The variables live through all rounds: clear them once.
                self.tmp.extend(clears.iter().map(|&s| Stmt::Clear(s)));
                return Ok((cond, slots, body));
            }
            carried.extend(more);
            self.at = start;
        }
    }

    /// Runs `f` in a new scope. Also returns the slots to clear on entry.
    fn scope(&mut self, flow: bool, f: impl FnOnce(&mut Self) -> R<Block>) -> R<(Block, Vec<u32>)> {
        let was_flow = self.flow_only;
        self.flow_only &= flow;
        self.depth += 1;
        if self.depth > 200 {
            return self.todo("nesting this deep");
        }
        self.frame.scope += 1;
        let mark = self.frame.locals.len();
        let next = self.frame.next;
        self.frame.clears.push(Vec::new());
        let block = f(self)?;
        let clears = self.frame.clears.pop().unwrap();
        for i in mark..self.frame.locals.len() {
            let sym = self.frame.locals[i].sym;
            if self.frame.locals[..mark].iter().any(|l| l.sym == sym) {
                self.frame.hid.push(sym);
                self.check_hidden(sym)?;
            }
        }
        self.frame.locals.truncate(mark);
        self.frame.next = next;
        self.frame.scope -= 1;
        self.depth -= 1;
        self.flow_only = was_flow;
        Ok((block, clears))
    }

    fn at_top(&self) -> bool {
        self.depth == 0 && self.kind == In::File
    }

    // ---- statements -----------------------------------------------------

    fn statements(&mut self, top: bool) -> R<Block> {
        let mark = self.tmp.len();
        loop {
            // Whitespace, `;` and silent comments.
            loop {
                let c = self.peek();
                if is_space(c) || c == b';' {
                    self.at += 1 + spaces(&self.s[self.at + 1..]);
                } else if c == b'/' && self.peek_at(1) == b'/' {
                    self.comment()?;
                } else {
                    break;
                }
            }
            match self.peek() {
                0 if self.at >= self.s.len() => {
                    if !top {
                        return self.err("expected \"}\".");
                    }
                    // They exist once the file has run, reached or not.
                    for slot in std::mem::take(&mut self.deep_globals) {
                        let null = self.lit(V::Null);
                        self.tmp.push(Stmt::DefaultGlobal(slot, null, true));
                    }
                    break;
                }
                b'}' => {
                    if top {
                        return self.err("unmatched \"}\".");
                    }
                    break;
                }
                b'/' if self.peek_at(1) == b'*' => {
                    let s = self.loud_comment()?;
                    self.tmp.push(s);
                }
                b'$' => {
                    self.at += 1;
                    let name = self.ident()?;
                    let sym = self.symbol(name);
                    let s = self.variable(sym, NONE)?;
                    self.tmp.push(s);
                }
                b'@' => self.at_rule()?,
                _ if self.kind == In::Function && !self.at_module_variable() => {
                    return self.err("@function rules may not contain style rules.");
                }
                b'.' | b'&' | b'>' | b'+' | b'~' | b'[' | b'*' | b':' | b'%' => {
                    let s = self.style_rule()?;
                    self.tmp.push(s);
                }
                b'#' if self.peek_at(1) != b'{' => {
                    let s = self.style_rule()?;
                    self.tmp.push(s);
                }
                _ => {
                    let s = self.declaration_or_rule()?;
                    self.tmp.push(s);
                }
            }
        }
        let start = self.ast.stmts.len() as u32;
        let len = (self.tmp.len() - mark) as u32;
        self.ast.stmts.extend(self.tmp.drain(mark..));
        Ok(Block { start, len })
    }

    /// At `name.$variable`.
    fn at_module_variable(&self) -> bool {
        let n = self.s[self.at..].iter().take_while(|&&c| is_name(c)).count();
        self.starts_ident() && self.peek_at(n) == b'.' && self.peek_at(n + 1) == b'$'
    }

    fn end_statement(&mut self) -> R<()> {
        self.ws()?;
        match self.peek() {
            b';' => self.at += 1,
            b'}' => {}
            0 if self.at >= self.s.len() => {}
            b':' | b'%' => return self.todo("this value"),
            _ => return self.err("expected \";\"."),
        }
        Ok(())
    }

    fn loud_comment(&mut self) -> R<Stmt> {
        let start = self.at;
        let line = self.s[..start].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let same_line = self.s[line..start].iter().any(|&b| !is_space(b));
        let mut parts = self.vec();
        let mut from = start;
        self.at += 2;
        loop {
            match self.peek() {
                b'*' if self.peek_at(1) == b'/' => {
                    self.at += 2;
                    break;
                }
                b'#' if self.peek_at(1) == b'{' => {
                    self.part(&mut parts, from, self.at);
                    let e = self.interpolation()?;
                    parts.push(e);
                    from = self.at;
                }
                0 if self.at >= self.s.len() => return self.err("expected more input."),
                b'\r' | 0x0c => return self.todo("carriage returns in comments"),
                _ => self.at += 1,
            }
        }
        self.part(&mut parts, from, self.at);
        let text = self.tpl_of(parts);
        let c = Comment { text, column: (start - line) as u32, start: self.base + start as u32, same_line };
        self.ast.comments.push(c);
        Ok(Stmt::Comment(self.ast.comments.len() as u32 - 1))
    }

    fn style_rule(&mut self) -> R<Stmt> {
        self.seen_non_use = true;
        let start = self.at;
        let sel = self.raw_until_block()?;
        if self.peek() != b'{' {
            // Old property hacks such as `*width: 1px` also come here.
            if self.declares && self.src[start..self.at].contains(':') {
                return self.todo("this statement");
            }
            return self.err("expected \"{\".");
        }
        if sel.len == 0 {
            return self.err("expected \"}\".");
        }
        let open = self.at;
        let body = self.declaring(true, |p| p.block(false))?;
        Ok(Stmt::Rule(sel, body, self.base + open as u32, self.base + self.at as u32))
    }

    fn declaration_or_rule(&mut self) -> R<Stmt> {
        let start = self.at;
        let interpolated = self.peek() == b'#' || self.peek_at(1) == b'#';
        if !self.starts_interp_ident() {
            return self.style_rule();
        }
        // `ns.$name: value`, or a name without interpolation.
        let mut plain = None;
        if !interpolated {
            let name = self.ident()?;
            if self.peek() == b'.' && self.peek_at(1) == b'$' {
                self.at += 2;
                let ns = self.v.strs.intern_static(name);
                let var = self.ident()?;
                self.public(var)?;
                let sym = self.symbol(var);
                return self.variable(sym, ns);
            }
            if self.peek() == b'#' {
                self.at = start;
            } else {
                plain = Some(name);
            }
        }
        if !self.declares {
            self.at = start;
            return self.style_rule();
        }
        let name = match plain {
            Some(name) => {
                let id = self.v.strs.intern_static(name);
                self.tpl(&[id])
            }
            None => self.interp_ident()?,
        };
        let name_end = self.at;
        while is_space(self.peek()) {
            self.at += 1;
        }
        if self.peek() != b':' || self.peek_at(1) == b':' {
            if self.peek() == b'/' && matches!(self.peek_at(1), b'/' | b'*') {
                return self.todo("a comment after a property name or in a selector");
            }
            self.at = start;
            return self.style_rule();
        }
        self.at += 1;
        if self.s[start..].starts_with(b"--") {
            let parts = self.raw_value()?;
            let value = self.tpl_of(parts);
            self.ast.exprs.push(Expr::Text(false, value));
            let value = self.ast.exprs.len() as u32 - 1;
            let end = self.base + self.at as u32;
            self.end_statement()?;
            self.ast.decls.push(Decl { name, value, end });
            return Ok(Stmt::CustomDecl(self.ast.decls.len() as u32 - 1));
        }
        if start_dashes(&self.s[start..]) && self.kind == In::Function {
            return self.todo("CSS functions");
        }
        // `a:hover {` against `color:red;`: look for what ends the statement.
        let clear = is_space(self.peek()) && name_end == self.at - 1;
        if !clear && self.peek() != b'{' && self.ends_with_block() {
            self.at = start;
            return self.style_rule();
        }
        self.ws()?;
        let mut value = NONE;
        if self.peek() != b'{' {
            value = self.expression()?;
        }
        let end = self.base + self.at as u32;
        self.ast.decls.push(Decl { name, value, end });
        let decl = self.ast.decls.len() as u32 - 1;
        self.ws()?;
        if self.peek() == b'{' {
            let was = std::mem::replace(&mut self.in_declaration, true);
            let body = self.block(false)?;
            self.in_declaration = was;
            return Ok(Stmt::NestedDecl(decl, body));
        }
        self.end_statement()?;
        Ok(Stmt::Decl(decl))
    }

    fn ends_with_block(&self) -> bool {
        let mut i = self.at;
        let mut depth = 0;
        while i < self.s.len() {
            match self.s[i] {
                b'\\' => i += 1,
                b'"' | b'\'' => {
                    let q = self.s[i];
                    i += 1;
                    while i < self.s.len() && self.s[i] != q {
                        i += 1 + usize::from(self.s[i] == b'\\');
                    }
                }
                b'#' if self.s.get(i + 1) == Some(&b'{') => {
                    depth += 1;
                    i += 1;
                }
                b'(' => depth += 1,
                b')' => depth -= 1,
                b'}' if depth > 0 => depth -= 1,
                b'{' => return true,
                b';' | b'}' if depth <= 0 => return false,
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// The value of a custom property: tokens as written.
    fn raw_value(&mut self) -> R<Vec<u32>> {
        let mut parts = self.vec();
        let mut from = self.at;
        let mut brackets: Vec<u8> = Vec::new();
        loop {
            match self.peek() {
                0 if self.at >= self.s.len() => break,
                b';' if brackets.is_empty() => break,
                c @ (b'(' | b'[' | b'{') => {
                    brackets.push(match c {
                        b'(' => b')',
                        b'[' => b']',
                        _ => b'}',
                    });
                    self.at += 1;
                }
                c @ (b')' | b']' | b'}') => {
                    if brackets.is_empty() {
                        break;
                    }
                    if brackets.pop() != Some(c) {
                        return self.err("unbalanced brackets.");
                    }
                    self.at += 1;
                }
                b'#' if self.peek_at(1) == b'{' => {
                    self.part(&mut parts, from, self.at);
                    let e = self.interpolation()?;
                    parts.push(e);
                    from = self.at;
                }
                b'"' | b'\'' => {
                    self.part(&mut parts, from, self.at);
                    self.raw_string(&mut parts)?;
                    from = self.at;
                }
                b' ' | b'\t' if is_space(self.peek_at(1)) => {
                    // Runs of spaces shrink to the last one.
                    self.part(&mut parts, from, self.at);
                    self.at += 1;
                    from = self.at;
                }
                b'\n' | b'\r' => return self.todo("a custom property over several lines"),
                b'/' if self.peek_at(1) == b'*' => self.comment()?,
                b'\\' => self.at += 2,
                _ => self.at += 1,
            }
        }
        if !brackets.is_empty() {
            return self.err("expected a closing bracket.");
        }
        self.part(&mut parts, from, self.at);
        Ok(parts)
    }

    /// After a variable's name.
    fn variable(&mut self, sym: u32, ns: u32) -> R<Stmt> {
        self.ws()?;
        self.expect(b':')?;
        self.ws()?;
        let value = self.expression()?;
        let (mut default, mut global) = (false, false);
        loop {
            self.ws()?;
            if self.peek() != b'!' {
                break;
            }
            self.at += 1;
            self.ws()?;
            match self.ident()? {
                "default" => default = true,
                "global" => global = true,
                _ => return self.err("Invalid flag name."),
            }
        }
        self.end_statement()?;
        if ns != NONE {
            if global {
                return self.err("!global isn't allowed for variables in other modules.");
            }
            let r = self.ns_ref(ns, sym);
            return Ok(Stmt::SetNs(r, value, default));
        }
        let module = self.module;
        if global || self.at_top() {
            let g = self.slots.of(module, Member::Var, sym);
            if let Some(at) = self.frame.locals.iter().rposition(|l| l.sym == sym) {
                if at < self.frame.outside {
                    return self.todo("!global in a content block for a variable that is local outside it");
                }
                self.frame.passed.push(sym);
                self.check_hidden(sym)?;
            }
            if !self.at_top() {
                self.deep_globals.push(g);
            } else if default && module != 0 {
                self.configurable.push(sym);
            }
            if !default {
                return Ok(Stmt::SetGlobal(g, value));
            }
            // It looks at the variable in sight, which may be a local one.
            self.note_read(sym);
            if let Some(l) = self.local(sym) {
                return Ok(Stmt::DefaultGlobalOver(g, value, l.slot));
            }
            return Ok(Stmt::DefaultGlobal(g, value, self.at_top()));
        }
        let scope = self.frame.scope;
        if let Some(l) = self.local(sym) {
            let (slot, global, declared_in) = (l.slot, l.global, l.scope);
            if global == NONE {
                return Ok(if default { Stmt::DefaultLocal(slot, value) } else { Stmt::SetLocal(slot, value) });
            }
            if !self.flow_only && scope != declared_in {
                return self.todo("assigning a variable that may not exist from an inner block");
            }
            self.note_read(sym);
            return Ok(self.set_maybe(slot, global, value, default));
        }
        // An earlier round's value may have been read further up in this loop.
        if let Some(l) = self.frame.loops.last_mut() {
            if l.scope == scope && self.frame.reads[l.reads..].contains(&sym) && !l.carried.contains(&sym) {
                l.carried.push(sym);
            }
        }
        self.note_read(sym);
        if !default && !self.flow_only {
            let slot = self.declare(sym, NONE);
            return Ok(Stmt::SetLocal(slot, value));
        }
        let (slot, global) = self.declare_maybe(sym);
        Ok(self.set_maybe(slot, global, value, default))
    }

    fn set_maybe(&mut self, slot: u32, global: u32, value: u32, default: bool) -> Stmt {
        let flow = self.flow_only;
        self.ast.maybes.push(SetMaybe { slot, global, value, default, flow });
        Stmt::SetMaybe(self.ast.maybes.len() as u32 - 1)
    }

    fn ns_ref(&mut self, ns: u32, sym: u32) -> u32 {
        self.ast.ns_refs.push(NsRef { module: self.module, ns, sym });
        self.ast.ns_refs.len() as u32 - 1
    }

    // ---- at-rules -------------------------------------------------------

    fn at_rule(&mut self) -> R<()> {
        self.at += 1;
        if self.peek() == b'#' {
            return self.todo("interpolation in an at-rule name");
        }
        let start = self.at;
        let name = self.ident()?;
        if self.peek() == b'#' {
            return self.todo("interpolation in an at-rule name");
        }
        if self.kind == In::Function
            && !matches!(
                name,
                "return" | "if" | "else" | "each" | "for" | "while" | "warn" | "error" | "debug"
            )
        {
            return self.err("This at-rule is not allowed here.");
        }
        if !matches!(name, "use" | "forward" | "charset") {
            self.seen_non_use = true;
        }
        if self.in_declaration
            && !matches!(
                name,
                "if" | "else" | "each" | "for" | "while" | "warn" | "error" | "debug" | "include" | "content"
            )
        {
            return self.err("This at-rule is not allowed here.");
        }
        self.ws()?;
        let stmt = match name {
            "include" => self.include()?,
            "if" => self.if_rule()?,
            "each" => self.each()?,
            "for" => self.for_rule()?,
            "while" => {
                let (cond, _, body) = self.loop_scope(&[], true)?;
                Stmt::While(cond, body)
            }
            "return" => {
                if self.kind != In::Function {
                    return self.err("This at-rule is not allowed here.");
                }
                let e = self.expression()?;
                self.end_statement()?;
                Stmt::Return(e)
            }
            "warn" | "error" | "debug" => {
                let e = self.expression()?;
                self.end_statement()?;
                match name {
                    "warn" => Stmt::Warn(e),
                    "error" => Stmt::Error(e),
                    _ => Stmt::Debug(e),
                }
            }
            "mixin" | "function" => self.define(name == "mixin")?,
            "content" => {
                if self.kind != In::Mixin {
                    return self.err("@content is only allowed within mixin declarations.");
                }
                self.has_content = true;
                let args = if self.peek() == b'(' { self.arguments()? } else { NO_ARGS };
                self.end_statement()?;
                let call = self.call_to(0, 0, 0, args);
                Stmt::Content(self.push_call(call))
            }
            "media" => {
                let query = self.media_queries()?;
                Stmt::Media(query, self.block(false)?)
            }
            "extend" => {
                if !self.extends {
                    return self.err("@extend may only be used within style rules.");
                }
                let mut text = self.raw_until_block()?;
                let mut optional = false;
                let last = (text.start + text.len) as usize - 1;
                if text.len > 0 && self.ast.extra[last] & EXPR == 0 {
                    let s = self.v.strs.get(self.ast.extra[last]);
                    if let Some(rest) = s.strip_suffix("optional").and_then(|r| r.trim_end().strip_suffix('!')) {
                        optional = true;
                        self.ast.extra[last] = self.v.strs.intern_static(rest.trim_end());
                        if rest.trim_end().is_empty() {
                            text.len -= 1;
                        }
                    }
                }
                let odd = |&p: &u32| p & EXPR == 0 && self.v.strs.get(p).contains(['!', '/']);
                if self.ast.extra[text.start as usize..(text.start + text.len) as usize].iter().any(odd) {
                    return self.todo("comments in @extend");
                }
                self.end_statement()?;
                Stmt::Extend(text, optional)
            }
            "import" => return self.import(),
            "use" => match self.use_rule()? {
                Some(stmt) => stmt,
                None => return Ok(()),
            },
            "forward" => self.forward_rule()?,
            "at-root" => {
                if self.peek() == b'(' {
                    return self.todo("@at-root queries");
                }
                if self.peek() == b'{' {
                    Stmt::AtRoot(NO_TPL, self.block(false)?)
                } else {
                    let sel = self.raw_until_block()?;
                    Stmt::AtRoot(sel, self.declaring(true, |p| p.block(false))?)
                }
            }
            "supports" => {
                let cond = self.supports_condition()?;
                Stmt::Supports(cond, self.block(false)?)
            }
            "else" | "elseif" => return self.todo("@else here"),
            "charset" => {
                self.raw_until_block()?;
                return self.end_statement();
            }
            _ => {
                let lower = name.to_ascii_lowercase();
                let known = "if else elseif each for while warn error debug mixin function return content include media
                    extend import use forward at-root supports charset";
                if name != lower && known.split_whitespace().any(|k| k == lower) {
                    return self.todo("at-rule names in capitals");
                }
                if unvendor(&lower) == "document" {
                    return self.todo("@document");
                }
                let text = self.v.strs.intern_static(&self.src[start - 1..start + name.len()]);
                let name = self.tpl(&[text]);
                let value = self.raw_until_block()?;
                if self.peek() == b'{' {
                    Stmt::At(name, value, self.declaring(false, |p| p.block(false))?)
                } else {
                    self.end_statement()?;
                    Stmt::AtLeaf(name, value)
                }
            }
        };
        self.tmp.push(stmt);
        Ok(())
    }

    fn call_to(&self, name: u32, sym: u32, slot: u32, args: Args) -> Call {
        Call {
            name,
            sym,
            module: self.module,
            slot,
            namespaced: false,
            args,
            content: NONE,
            dynamic_name: NO_TPL,
            quick: Quick::No,
            last_map: NONE,
            last_at: NONE,
        }
    }

    fn push_call(&mut self, call: Call) -> u32 {
        self.ast.calls.push(call);
        self.ast.calls.len() as u32 - 1
    }

    fn include(&mut self) -> R<Stmt> {
        let name = self.ident()?;
        self.not_dashed(name)?;
        let (mut ns, mut sym) = (NONE, self.symbol(name));
        if self.peek() == b'.' {
            self.at += 1;
            let member = self.ident()?;
            self.public(member)?;
            ns = self.v.strs.intern_static(name);
            sym = self.symbol(member);
            if let Some(Some(module)) = self.namespace(ns) {
                return self.todo(&format!("the mixin {module}.{member}"));
            }
        } else if self.star_builtins.contains(&"meta") && matches!(name, "load-css" | "apply") {
            return self.todo("this mixin of sass:meta");
        }
        self.ws()?;
        let args = if self.peek() == b'(' { self.arguments()? } else { NO_ARGS };
        self.ws()?;
        let mut params = None;
        if self.s[self.at..].starts_with(b"using") && !is_name(self.peek_at(5)) {
            self.at += 5;
            self.ws()?;
            params = Some(());
        }
        let mut content = NONE;
        if params.is_some() || self.peek() == b'{' {
            // The block runs in this frame, so its slots come from it too.
            let mut decl = Callable {
                name: 0,
                params: 0,
                params_len: 0,
                rest: false,
                body: Block { start: 0, len: 0 },
                slots: 0,
                module: self.module,
                has_content: false,
            };
            let mut first = 0;
            let outside = std::mem::replace(&mut self.frame.outside, self.frame.locals.len());
            let body = self.declaring(true, |p| {
                p.scoped(false, |p| {
                    first = p.frame.next;
                    if params.is_some() {
                        p.parameters(&mut decl)?;
                        p.ws()?;
                    }
                    p.expect(b'{')?;
                    let block = p.statements(false)?;
                    p.expect(b'}')?;
                    Ok(block)
                })
            })?;
            self.frame.outside = outside;
            decl.body = body;
            decl.slots = first;
            self.v.callable_names.push(decl.name);
            self.ast.callables.push(decl);
            content = self.ast.callables.len() as u32 - 1;
        } else {
            self.end_statement()?;
        }
        let module = self.module;
        let slot = if ns == NONE { self.slots.of(module, Member::Mixin, sym) } else { self.ns_ref(ns, sym) };
        let call = Call { namespaced: ns != NONE, content, ..self.call_to(sym, sym, slot, args) };
        Ok(Stmt::Include(self.push_call(call)))
    }

    fn not_dashed(&self, name: &str) -> R<()> {
        if name.starts_with("--") {
            return self.err(
                "Sass @mixin names beginning with -- are forbidden for forward-compatibility with plain CSS mixins.",
            );
        }
        Ok(())
    }

    fn if_rule(&mut self) -> R<Stmt> {
        let mut clauses = Vec::new();
        let cond = self.expression()?;
        let body = self.block(true)?;
        clauses.extend([cond, body.start, body.len]);
        loop {
            let back = self.at;
            self.ws()?;
            if !self.s[self.at..].starts_with(b"@else") || is_name(self.peek_at(5)) {
                self.at = back;
                break;
            }
            self.at += 5;
            self.ws()?;
            let mut cond = NONE;
            if self.s[self.at..].starts_with(b"if") && !is_name(self.peek_at(2)) {
                self.at += 2;
                self.ws()?;
                cond = self.expression()?;
            }
            let body = self.block(true)?;
            clauses.extend([cond, body.start, body.len]);
            if cond == NONE {
                break;
            }
        }
        let t = self.tpl(&clauses);
        Ok(Stmt::If(t.start, t.len / 3))
    }

    fn each(&mut self) -> R<Stmt> {
        let mut syms = Vec::new();
        loop {
            self.ws()?;
            self.expect(b'$')?;
            let name = self.ident()?;
            syms.push(self.symbol(name));
            self.ws()?;
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
        }
        if self.ident()? != "in" {
            return self.err("Expected \"in\".");
        }
        self.ws()?;
        let list = self.expression()?;
        self.ws()?;
        let (_, slots, body) = self.loop_scope(&syms, false)?;
        let vars = self.tpl(&slots);
        self.ast.eaches.push(Each { vars: vars.start, vars_len: vars.len, list, body });
        Ok(Stmt::Each(self.ast.eaches.len() as u32 - 1))
    }

    fn for_rule(&mut self) -> R<Stmt> {
        self.expect(b'$')?;
        let name = self.ident()?;
        let sym = self.symbol(name);
        self.ws()?;
        if self.ident()? != "from" {
            return self.err("Expected \"from\".");
        }
        self.ws()?;
        let from = self.expression_until(true)?;
        self.ws()?;
        let inclusive = match self.ident()? {
            "through" => true,
            "to" => false,
            _ => return self.err("Expected \"to\" or \"through\"."),
        };
        self.ws()?;
        let to = self.expression()?;
        self.ws()?;
        let (_, slots, body) = self.loop_scope(&[sym], false)?;
        self.ast.fors.push(For { slot: slots[0], from, to, inclusive, body });
        Ok(Stmt::For(self.ast.fors.len() as u32 - 1))
    }

    /// `($a, $b: 1, $rest...)`, declaring each parameter in this scope.
    fn parameters(&mut self, decl: &mut Callable) -> R<()> {
        self.expect(b'(')?;
        let mut params: Vec<Param> = Vec::new();
        loop {
            self.ws()?;
            if self.peek() != b'$' {
                break;
            }
            self.at += 1;
            let name = self.ident()?;
            let sym = self.symbol(name);
            if params.iter().any(|p| p.sym == sym) {
                return self.err("Duplicate parameter.");
            }
            self.ws()?;
            let mut default = NONE;
            if self.peek() == b':' {
                self.at += 1;
                self.ws()?;
                default = self.space_expression()?;
                self.ws()?;
            } else if self.s[self.at..].starts_with(b"...") {
                self.at += 3;
                self.ws()?;
                self.declare(sym, NONE);
                decl.rest = true;
                if self.peek() == b',' {
                    self.at += 1;
                    self.ws()?;
                }
                break;
            } else if params.last().is_some_and(|p| p.default != NONE) {
                return self.err("Required parameters must come before optional ones.");
            }
            self.declare(sym, NONE);
            params.push(Param { sym, default });
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
        }
        self.expect(b')')?;
        decl.params = self.ast.params.len() as u32;
        decl.params_len = params.len() as u32;
        self.ast.params.extend(params);
        Ok(())
    }

    fn define(&mut self, mixin: bool) -> R<Stmt> {
        if self.depth > 0 || self.kind != In::File {
            return self.todo("a mixin or function defined inside a block");
        }
        let name = self.ident()?;
        if mixin {
            self.not_dashed(name)?;
        } else if is_special_function(name) || name.starts_with("--") {
            return self.todo(&format!("a function named {name}"));
        }
        let sym = self.symbol(name);
        self.ws()?;
        let mut decl = Callable {
            name: self.v.strs.intern_static(name),
            params: 0,
            params_len: 0,
            rest: false,
            body: Block { start: 0, len: 0 },
            slots: 0,
            module: self.module,
            has_content: false,
        };
        let outer = std::mem::take(&mut self.frame);
        let outer_kind = std::mem::replace(&mut self.kind, if mixin { In::Mixin } else { In::Function });
        self.has_content = false;
        let parse = |p: &mut Self| {
            if p.peek() == b'(' {
                p.parameters(&mut decl)?;
            } else if !mixin {
                return p.err("expected \"(\".");
            }
            p.ws()?;
            p.expect(b'{')?;
            let block = p.statements(false)?;
            p.expect(b'}')?;
            Ok(block)
        };
        decl.body = if mixin { self.declaring(true, |p| p.scoped(false, parse))? } else { self.scoped(false, parse)? };
        decl.has_content = self.has_content;
        self.kind = outer_kind;
        decl.slots = std::mem::replace(&mut self.frame, outer).max;
        self.v.callable_names.push(decl.name);
            self.ast.callables.push(decl);
        let id = self.ast.callables.len() as u32 - 1;
        let module = self.module;
        Ok(if mixin {
            Stmt::DefineMixin(self.slots.of(module, Member::Mixin, sym), id)
        } else {
            Stmt::DefineFunction(self.slots.of(module, Member::Function, sym), id)
        })
    }

    fn import(&mut self) -> R<()> {
        loop {
            self.ws()?;
            if !matches!(self.peek(), b'"' | b'\'') {
                return self.todo("a plain CSS @import");
            }
            let url = self.static_string()?;
            let text = self.v.strs.get(url);
            if text.ends_with(".css") || text.starts_with("http:") || text.starts_with("https:") || text.starts_with("//") {
                return self.todo("a plain CSS @import");
            }
            self.ws()?;
            if !matches!(self.peek(), b',' | b';' | b'}') && self.at < self.s.len() {
                return self.todo("a plain CSS @import");
            }
            if self.depth > 0 || self.kind != In::File {
                return self.todo("@import inside a block");
            }
            self.tmp.push(Stmt::Import(url));
            if self.peek() != b',' {
                return self.end_statement();
            }
            self.at += 1;
        }
    }

    /// A quoted string without interpolation.
    fn static_string(&mut self) -> R<u32> {
        let quote = self.peek();
        let start = self.at + 1;
        self.at = start;
        while self.peek() != quote {
            if matches!(self.peek(), 0 | b'\n' | b'\\') || self.peek() == b'#' && self.peek_at(1) == b'{' {
                return self.todo("this kind of URL string");
            }
            self.at += 1;
        }
        self.at += 1;
        Ok(self.v.strs.intern_static(&self.src[start..self.at - 1]))
    }

    /// What a namespace stands for: a built-in module, or another one (None).
    fn namespace(&self, ns: u32) -> Option<Option<&'static str>> {
        self.namespaces.iter().find(|n| n.0 == ns).map(|n| n.1)
    }

    /// Checks the name of a member that belongs to another module.
    fn public(&self, name: &str) -> R<()> {
        if name.starts_with(['-', '_']) {
            return self.err("Private members can't be accessed from outside their modules.");
        }
        Ok(())
    }

    /// None if it only names a built-in module.
    fn use_rule(&mut self) -> R<Option<Stmt>> {
        if self.seen_non_use || !self.at_top() {
            return self.err("@use rules must be written before any other rules.");
        }
        let url = self.static_string()?;
        let text = self.v.strs.get(url);
        let base = text.rsplit(['/', ':']).next().unwrap();
        let base = base.strip_prefix('_').unwrap_or(base).split('.').next().unwrap();
        let mut name = self.v.strs.intern_static(base);
        let mut named = false;
        self.ws()?;
        if self.s[self.at..].starts_with(b"as") && !is_name(self.peek_at(2)) {
            self.at += 2;
            self.ws()?;
            if self.peek() == b'*' {
                self.at += 1;
                name = NONE;
            } else {
                let n = self.ident()?;
                name = self.v.strs.intern_static(n);
            }
            named = true;
            self.ws()?;
        }
        if !named {
            let s = base.as_bytes();
            let letter = s.iter().find(|&&c| c != b'-').copied().unwrap_or(0);
            if !s.iter().all(|&c| is_name(c)) || !is_name(letter) || letter.is_ascii_digit() {
                return self.err(&format!("The default namespace \"{base}\" is not a valid Sass identifier."));
            }
        }
        let (with, with_len) = self.with_clause(false)?;
        self.end_statement()?;
        let builtin = match text.strip_prefix("sass:") {
            Some(module) => match builtin_module(module) {
                Some(m) if with_len == 0 => Some(m),
                Some(_) => return self.err("Built-in modules can't be configured."),
                None => return self.err("Can't find stylesheet to import."),
            },
            None => None,
        };
        if name == NONE {
            match builtin {
                Some(m) => self.star_builtins.push(m),
                None => self.stars = true,
            }
        } else {
            if self.namespace(name).is_some() {
                return self.err(&format!("There's already a module with namespace \"{}\".", self.v.strs.get(name)));
            }
            self.namespaces.push((name, builtin));
        }
        if builtin.is_some() {
            return Ok(None);
        }
        let (names, names_len) = (0, 0);
        self.ast.uses.push(Use { url, name, with, with_len, names, names_len, show: false, hide: false });
        Ok(Some(Stmt::Use(self.ast.uses.len() as u32 - 1)))
    }

    fn with_clause(&mut self, allow_default: bool) -> R<(u32, u32)> {
        let mut items = Vec::new();
        if self.s[self.at..].starts_with(b"with") && !is_name(self.peek_at(4)) {
            self.at += 4;
            self.ws()?;
            self.expect(b'(')?;
            loop {
                self.ws()?;
                if self.peek() == b')' {
                    break;
                }
                self.expect(b'$')?;
                let name = self.ident()?;
                let sym = self.symbol(name);
                self.ws()?;
                self.expect(b':')?;
                self.ws()?;
                let e = self.space_expression()?;
                self.ws()?;
                let mut default = false;
                if self.peek() == b'!' && allow_default {
                    self.at += 1;
                    if self.ident()? != "default" {
                        return self.err("Invalid flag name.");
                    }
                    default = true;
                    self.ws()?;
                }
                if items.chunks(3).any(|i: &[u32]| i[0] == sym) {
                    return self.err("The same variable may only be configured once.");
                }
                items.extend([sym, e, u32::from(default)]);
                if self.peek() != b',' {
                    break;
                }
                self.at += 1;
            }
            self.expect(b')')?;
        }
        let t = self.tpl(&items);
        Ok((t.start, t.len / 3))
    }

    fn forward_rule(&mut self) -> R<Stmt> {
        if self.seen_non_use || !self.at_top() {
            return self.err("@forward rules must be written before any other rules.");
        }
        let url = self.static_string()?;
        if self.v.strs.get(url).starts_with("sass:") {
            return self.todo("@forward of a built-in module");
        }
        self.ws()?;
        let mut prefix = NONE;
        if self.s[self.at..].starts_with(b"as") && !is_name(self.peek_at(2)) {
            self.at += 2;
            self.ws()?;
            let n = self.ident()?;
            prefix = self.symbol(n);
            self.expect(b'*')?;
            self.ws()?;
        }
        let (mut show, mut hide) = (false, false);
        let mut names = Vec::new();
        for (word, flag) in [("show", &mut show), ("hide", &mut hide)] {
            if self.s[self.at..].starts_with(word.as_bytes()) && !is_name(self.peek_at(4)) {
                self.at += 4;
                *flag = true;
                loop {
                    self.ws()?;
                    let variable = self.peek() == b'$';
                    self.at += usize::from(variable);
                    let n = self.ident()?;
                    let sym = self.symbol(n);
                    names.push(if variable { sym | EXPR } else { sym });
                    self.ws()?;
                    if self.peek() != b',' {
                        break;
                    }
                    self.at += 1;
                }
            }
        }
        let names = self.tpl(&names);
        let (with, with_len) = self.with_clause(true)?;
        self.end_statement()?;
        self.ast.uses.push(Use {
            url,
            name: prefix,
            with,
            with_len,
            names: names.start,
            names_len: names.len,
            show,
            hide,
        });
        Ok(Stmt::Forward(self.ast.uses.len() as u32 - 1))
    }

    /// Media queries as text whose parenthesised features are expressions.
    fn media_queries(&mut self) -> R<Tpl> {
        let mut parts = self.vec();
        loop {
            self.ws()?;
            self.media_query(&mut parts)?;
            self.ws()?;
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
            parts.push(self.v.strs.intern_static(", "));
        }
        Ok(self.tpl_of(parts))
    }

    fn media_query(&mut self, parts: &mut Vec<u32>) -> R<()> {
        if self.peek() == b'(' {
            self.media_feature(parts)?;
            self.ws()?;
            for (word, text) in [("and", " and "), ("or", " or ")] {
                if self.scan_word(word) {
                    parts.push(self.v.strs.intern_static(text));
                    return self.media_logic(parts, word);
                }
            }
            return Ok(());
        }
        if !self.starts_interp_ident() {
            return self.err("Expected media query.");
        }
        if self.scan_word("not") {
            parts.push(self.v.strs.intern_static("not"));
            self.ws()?;
            if !self.starts_interp_ident() {
                return self.todo("this media query");
            }
        } else {
            let t = self.interp_ident()?;
            parts.extend_from_within_ast(self.ast, t);
        }
        self.ws()?;
        if !self.starts_interp_ident() {
            if self.peek() == b'(' {
                return self.todo("this media query");
            }
            return Ok(());
        }
        parts.push(self.v.strs.intern_static(" "));
        if !self.at_and() {
            let t = self.interp_ident()?;
            parts.extend_from_within_ast(self.ast, t);
            self.ws()?;
            if !self.at_and() {
                return Ok(());
            }
            parts.push(self.v.strs.intern_static(" "));
        }
        self.scan_word("and");
        parts.push(self.v.strs.intern_static("and "));
        self.media_logic(parts, "and")
    }

    fn at_and(&self) -> bool {
        self.s[self.at..].get(..3).is_some_and(|w| w.eq_ignore_ascii_case(b"and")) && !is_name(self.peek_at(3))
    }

    /// Scans a word in any case.
    fn scan_word(&mut self, word: &str) -> bool {
        let found = self.s[self.at..].get(..word.len()).is_some_and(|w| w.eq_ignore_ascii_case(word.as_bytes()))
            && !is_name(self.peek_at(word.len()))
            && self.peek_at(word.len()) != b'#';
        if found {
            self.at += word.len();
        }
        found
    }

    /// Conditions joined with `word`, after the first `word`.
    fn media_logic(&mut self, parts: &mut Vec<u32>, word: &'static str) -> R<()> {
        loop {
            if self.peek() == b'/' {
                return self.todo("this media query");
            }
            if !is_space(self.peek()) {
                return self.err("Expected whitespace.");
            }
            self.ws()?;
            if self.peek() == b'(' {
                self.media_feature(parts)?;
            } else if self.peek() == b'#' && self.peek_at(1) == b'{' {
                let e = self.interpolation()?;
                parts.push(e);
            } else {
                return self.todo("this media query");
            }
            self.ws()?;
            if !self.scan_word(word) {
                return Ok(());
            }
            for text in [" ", word, " "] {
                parts.push(self.v.strs.intern_static(text));
            }
        }
    }

    fn media_feature(&mut self, parts: &mut Vec<u32>) -> R<()> {
        self.expect(b'(')?;
        parts.push(self.v.strs.intern_static("("));
        self.ws()?;
        if self.peek() == b'(' || self.at_word("not") || self.scan_word("not") {
            return self.todo("nested media conditions");
        }
        let e = self.media_expression()?;
        parts.push(e | EXPR);
        self.ws()?;
        if self.peek() == b':' {
            self.at += 1;
            self.ws()?;
            parts.push(self.v.strs.intern_static(": "));
            let e = self.expression()?;
            parts.push(e | EXPR);
        } else {
            let first = self.peek();
            for round in 0..2 {
                let c = self.peek();
                let more = if round == 0 { matches!(c, b'<' | b'>' | b'=') } else { first != b'=' && c == first };
                if !more {
                    break;
                }
                let from = self.at;
                self.at += 1;
                if c != b'=' && self.peek() == b'=' {
                    self.at += 1;
                }
                let op = format!(" {} ", &self.src[from..self.at]);
                parts.push(self.v.strs.intern(&op));
                self.ws()?;
                let e = self.media_expression()?;
                parts.push(e | EXPR);
                self.ws()?;
            }
        }
        self.ws()?;
        self.expect(b')')?;
        parts.push(self.v.strs.intern_static(")"));
        Ok(())
    }

    /// `[not] (name: value) [and (name: value)]...`; no other forms.
    fn supports_condition(&mut self) -> R<Tpl> {
        let mut parts = self.vec();
        if self.at_word("not") {
            self.at += 3;
            parts.push(self.v.strs.intern_static("not "));
            self.supports_declaration(&mut parts)?;
        } else {
            let mut word = "";
            loop {
                self.supports_declaration(&mut parts)?;
                if self.peek() == b'{' {
                    break;
                }
                match self.ident() {
                    Ok(w @ ("and" | "or")) if word.is_empty() || word == w => word = w,
                    _ => return self.todo("this @supports condition"),
                }
                for text in [" ", word, " "] {
                    parts.push(self.v.strs.intern_static(text));
                }
            }
        }
        if self.peek() != b'{' {
            return self.todo("this @supports condition");
        }
        Ok(self.tpl_of(parts))
    }

    fn supports_declaration(&mut self, parts: &mut Vec<u32>) -> R<()> {
        self.ws()?;
        if self.peek() != b'(' {
            return self.todo("this @supports condition");
        }
        self.at += 1;
        self.ws()?;
        if !self.starts_interp_ident() || self.scan_word("not") {
            return self.todo("this @supports condition");
        }
        parts.push(self.v.strs.intern_static("("));
        let custom = self.s[self.at..].starts_with(b"--");
        let t = self.interp_ident()?;
        parts.extend_from_within_ast(self.ast, t);
        if self.peek() != b':' {
            return self.todo("this @supports condition");
        }
        self.at += 1;
        if custom {
            parts.push(self.v.strs.intern_static(":"));
            let raw = self.raw_value()?;
            if raw.is_empty() {
                return self.todo("this @supports condition");
            }
            parts.extend(raw);
        } else {
            self.ws()?;
            parts.push(self.v.strs.intern_static(": "));
            let calls = self.ast.calls.len();
            let e = self.expression()?;
            // Calculations must keep their form.
            if self.ast.calls[calls..].iter().any(|c| {
                BUILTINS.get(c.sym.wrapping_sub(FIRST_BUILTIN) as usize).is_some_and(|b| b.calc.is_some())
            }) {
                return self.todo("this @supports condition");
            }
            parts.push(self.push(Expr::Css(e)) | EXPR);
        }
        self.ws()?;
        if self.peek() != b')' {
            return self.todo("this @supports condition");
        }
        self.at += 1;
        parts.push(self.v.strs.intern_static(")"));
        self.ws()
    }

    // ---- expressions ----------------------------------------------------

    #[inline]
    fn push(&mut self, e: Expr) -> u32 {
        self.ast.exprs.push(e);
        self.ast.exprs.len() as u32 - 1
    }

    fn lit(&mut self, v: V) -> u32 {
        self.ast.lits.push(v);
        let id = self.ast.lits.len() as u32 - 1;
        self.push(Expr::Lit(id))
    }

    fn literal(&self, e: u32) -> Option<V> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => Some(self.ast.lits[l as usize]),
            _ => None,
        }
    }

    fn literals(&self, items: &[u32]) -> Option<Vec<V>> {
        if !items.iter().all(|&e| matches!(self.ast.exprs[e as usize], Expr::Lit(_))) {
            return None;
        }
        items.iter().map(|&e| self.literal(e)).collect()
    }

    fn list_of(&mut self, mut items: Vec<u32>, sep: Sep) -> u32 {
        let e = self.list(&items, sep, false);
        items.clear();
        self.pool.push(items);
        e
    }

    /// A comma list, space list or single expression.
    fn expression(&mut self) -> R<u32> {
        self.expression_until(false)
    }

    fn expression_until(&mut self, stop_at_to: bool) -> R<u32> {
        let first = self.space_list(stop_at_to, false)?;
        if self.peek() == b';' {
            return Ok(first);
        }
        self.ws()?;
        if self.peek() != b',' {
            return Ok(first);
        }
        let mut items = self.vec();
        items.push(first);
        while self.peek() == b',' {
            self.at += 1;
            self.ws()?;
            if self.ends_expression() {
                break;
            }
            items.push(self.space_list(stop_at_to, false)?);
            self.ws()?;
        }
        Ok(self.list_of(items, Sep::Comma))
    }

    /// One argument: everything up to a comma.
    fn space_expression(&mut self) -> R<u32> {
        self.space_list(false, false)
    }

    /// One side of a comparison in a media feature.
    fn media_expression(&mut self) -> R<u32> {
        self.space_list(false, true)
    }

    fn list(&mut self, items: &[u32], sep: Sep, brackets: bool) -> u32 {
        if let Some(values) = self.literals(items) {
            let v = self.v.list(&values, sep, brackets);
            return self.lit(v);
        }
        let t = self.tpl(items);
        self.ast.lists.push(ListExpr { start: t.start, len: t.len, sep, brackets });
        self.push(Expr::List(self.ast.lists.len() as u32 - 1))
    }

    fn ends_expression(&self) -> bool {
        let c = self.peek();
        ends_value(c)
            || self.at >= self.s.len()
            || c == b'!' && matches!(self.word_after_bang(), "default" | "global")
            || c == b'.' && self.s[self.at..].starts_with(b"...")
    }

    fn word_after_bang(&self) -> &'a str {
        let mut i = self.at + 1;
        while i < self.s.len() && is_space(self.s[i]) {
            i += 1;
        }
        let from = i;
        while i < self.s.len() && self.s[i].is_ascii_alphabetic() {
            i += 1;
        }
        &self.src[from..i]
    }

    fn space_list(&mut self, stop_at_to: bool, media: bool) -> R<u32> {
        self.depth += 1;
        if self.depth > 200 {
            return self.todo("nesting this deep");
        }
        let (start, slashes) = (self.at, self.paren_slashes);
        let mut first = self.binary(0, media)?;
        if ends_value(self.peek()) {
            self.depth -= 1;
            return Ok(first);
        }
        let mut items = Vec::new();
        loop {
            self.ws()?;
            if self.ends_expression()
                || media && matches!(self.peek(), b'<' | b'>' | b'=')
                || stop_at_to && (self.at_word("to") || self.at_word("through"))
            {
                break;
            }
            if items.is_empty() {
                if self.in_parens {
                    // In a list, `/` separates even inside parentheses.
                    self.in_parens = false;
                    if self.paren_slashes != slashes {
                        self.at = start;
                        first = self.binary(0, media)?;
                        self.ws()?;
                    }
                }
                items = self.vec();
                items.push(first);
            }
            let next = self.binary(0, media)?;
            items.push(next);
        }
        self.depth -= 1;
        if items.is_empty() {
            Ok(first)
        } else {
            Ok(self.list_of(items, Sep::Space))
        }
    }

    fn at_word(&self, word: &str) -> bool {
        self.s[self.at..].starts_with(word.as_bytes()) && !is_name(self.peek_at(word.len()))
    }

    /// Binary operators by precedence climbing.
    fn binary(&mut self, min: u8, media: bool) -> R<u32> {
        let mut left = self.unary()?;
        if ends_value(self.peek()) {
            return Ok(left);
        }
        let mut left_slash = self.slash_operand(left);
        loop {
            let after = self.at;
            self.ws()?;
            if !is_operator(self.peek()) {
                return Ok(left);
            }
            let spaced = self.at > after;
            let (level, len) = match self.peek() {
                b'=' if self.peek_at(1) == b'=' => (3, 2),
                b'!' if self.peek_at(1) == b'=' => (3, 2),
                b'<' | b'>' if !media => (4, 1 + usize::from(self.peek_at(1) == b'=')),
                b'+' => (5, 1),
                b'-' => {
                    let next = self.peek_at(1);
                    let number = next.is_ascii_digit() || next == b'.' && self.peek_at(2).is_ascii_digit();
                    if number && spaced || self.starts_interp_ident() {
                        (0, 0)
                    } else {
                        (5, 1)
                    }
                }
                b'*' => (6, 1),
                b'/' => (6, 1),
                b'%' => (6, 1),
                b'a' if self.at_word("and") => (2, 3),
                b'o' if self.at_word("or") => (1, 2),
                b'=' if !media => return self.todo("the = operator"),
                _ => (0, 0),
            };
            if level == 0 || level <= min {
                // The space before `-` matters to whoever looks at it next.
                self.at = if len == 0 && self.peek() != b'-' { self.at } else { after };
                return Ok(left);
            }
            let op = self.peek();
            self.at += len;
            if level == 5 && self.strict_calc && !(spaced && is_space(self.peek())) {
                return self.err_if_run("\"+\" and \"-\" must be surrounded by whitespace in calculations.");
            }
            self.ws()?;
            if op == b'%' && (self.ends_expression() || self.peek() == b'!') {
                return self.todo("% as a value");
            }
            let right = self.binary(level, media)?;
            let right_slash = self.slash_operand(right);
            left = match level {
                1 => {
                    self.no_slash(left);
                    self.no_slash(right);
                    self.push(Expr::Or(left, right))
                }
                2 => {
                    self.no_slash(left);
                    self.no_slash(right);
                    self.push(Expr::And(left, right))
                }
                _ => {
                    let op = match (op, len) {
                        (b'=', _) => Op::Eq,
                        (b'!', _) => Op::Ne,
                        (b'<', 1) => Op::Lt,
                        (b'<', _) => Op::Le,
                        (b'>', 1) => Op::Gt,
                        (b'>', _) => Op::Ge,
                        (b'+', _) => Op::Add,
                        (b'-', _) => Op::Sub,
                        (b'*', _) => Op::Mul,
                        (b'%', _) => Op::Mod,
                        _ => Op::Div,
                    };
                    if op == Op::Div && !self.in_parens && left_slash && right_slash {
                        self.push(Expr::Slash(left, right))
                    } else {
                        if op != Op::Div {
                            self.no_slash(left);
                        } else if self.in_parens && left_slash && right_slash {
                            self.paren_slashes += 1;
                        }
                        self.no_slash(right);
                        self.push(Expr::Bin(op, left, right))
                    }
                }
            };
            left_slash = matches!(self.ast.exprs[left as usize], Expr::Slash(..))
                || self.in_parens && op == b'/' && left_slash && right_slash;
        }
    }

    /// Whether the expression that ends here may be a side of `1/2`.
    fn slash_operand(&self, e: u32) -> bool {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => {
                matches!(self.ast.lits[l as usize].k(), K::Num(..)) && self.s.get(self.at.wrapping_sub(1)) != Some(&b')')
            }
            Expr::Slash(..) => true,
            Expr::Call(c) => is_calc_name(self.v.strs.get(self.ast.calls[c as usize].sym)),
            _ => false,
        }
    }

    /// Any other operator turns `/` in its operands into plain division.
    fn no_slash(&mut self, e: u32) {
        if let Expr::Slash(l, r) = self.ast.exprs[e as usize] {
            self.ast.exprs[e as usize] = Expr::Bin(Op::Div, l, r);
            self.no_slash(l);
            self.no_slash(r);
        }
    }

    fn unary(&mut self) -> R<u32> {
        match self.peek() {
            b'$' => {
                self.at += 1;
                let name = self.ident()?;
                let sym = self.symbol(name);
                self.variable_ref(sym)
            }
            b'"' | b'\'' => self.string(),
            b'0'..=b'9' => self.number(),
            b'.' if self.peek_at(1).is_ascii_digit() => self.number(),
            b'(' => self.parenthesized(),
            b'#' if self.peek_at(1) == b'{' => self.identifier_like(),
            b'#' => self.hex_color(),
            b'+' | b'-' if self.peek_at(1).is_ascii_digit()
                || self.peek_at(1) == b'.' && self.peek_at(2).is_ascii_digit() => self.number(),
            b'-' if self.starts_interp_ident() => self.identifier_like(),
            c @ (b'-' | b'+' | b'/') => {
                self.at += 1;
                self.ws()?;
                let e = self.unary()?;
                Ok(self.push(match c {
                    b'-' => Expr::Neg(e),
                    b'+' => Expr::Pos(e),
                    _ => Expr::UnaryDiv(e),
                }))
            }
            b'&' => {
                self.at += 1;
                Ok(self.push(Expr::Parent))
            }
            b'!' => {
                self.at += 1;
                self.ws()?;
                if !self.ident()?.eq_ignore_ascii_case("important") {
                    return self.err("Expected \"important\".");
                }
                let v = self.v.str(false, "!important");
                Ok(self.lit(v))
            }
            b'[' => {
                self.at += 1;
                let was = std::mem::replace(&mut self.in_parens, false);
                self.ws()?;
                if self.peek() == b']' {
                    self.at += 1;
                    self.in_parens = was;
                    return Ok(self.list(&[], Sep::Undecided, true));
                }
                let mark = self.ast.lists.len();
                let inner = self.expression()?;
                self.ws()?;
                self.expect(b']')?;
                self.in_parens = was;
                // An unparenthesised list becomes the bracketed list itself.
                match self.ast.exprs[inner as usize] {
                    Expr::List(l) if l as usize >= mark && !self.ast.lists[l as usize].brackets => {
                        self.ast.lists[l as usize].brackets = true;
                        Ok(inner)
                    }
                    Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                        K::List(v) if self.s[..self.at - 1].last() != Some(&b')') && !self.v.lists[v as usize].brackets => {
                            let list = self.v.lists[v as usize];
                            let v = self.v.list(list.items(), list.sep, true);
                            Ok(self.lit(v))
                        }
                        K::List(_) => self.todo("a list nested in a bracketed list"),
                        _ => Ok(self.list(&[inner], Sep::Undecided, true)),
                    },
                    _ => Ok(self.list(&[inner], Sep::Undecided, true)),
                }
            }
            b'%' => self.todo("% as a value"),
            _ if self.starts_ident() => self.identifier_like(),
            _ => self.err("Expected expression."),
        }
    }

    /// After `!global`, Dart Sass may read the global where a local is in
    /// sight, if an inner block had one of the same name.
    fn check_hidden(&self, sym: u32) -> R<()> {
        if self.frame.hid.contains(&sym) && self.frame.passed.contains(&sym) {
            return self.todo("!global for a variable that is local twice here");
        }
        Ok(())
    }

    /// Notes the use of a variable that a later round of a loop may find in an
    /// outer block.
    fn note_read(&mut self, sym: u32) {
        if !self.frame.loops.is_empty() && self.local(sym).is_none_or(|l| l.global != NONE) {
            self.frame.reads.push(sym);
        }
    }

    fn variable_ref(&mut self, sym: u32) -> R<u32> {
        let found = self.local(sym).map(|l| (l.slot, l.global));
        if found.is_none_or(|f| f.1 != NONE)
            && self.star_builtins.iter().any(|m| builtin_variable(m, self.v.strs.get(sym)).is_some())
        {
            return self.todo("a variable of sass:math used with `as *`");
        }
        self.note_read(sym);
        let e = match found {
            Some((slot, NONE)) => Expr::Local(slot),
            Some((slot, global)) => Expr::Maybe(slot, global),
            None => {
                let module = self.module;
                Expr::Global(self.slots.of(module, Member::Var, sym))
            }
        };
        Ok(self.push(e))
    }

    fn number(&mut self) -> R<u32> {
        let start = self.at;
        let negative = self.peek() == b'-';
        if matches!(self.peek(), b'-' | b'+') {
            self.at += 1;
        }
        let (mut mantissa, mut digits, mut scale) = (0u64, 0, 0usize);
        while self.peek().is_ascii_digit() {
            mantissa = mantissa.wrapping_mul(10).wrapping_add(u64::from(self.peek() - b'0'));
            digits += 1;
            self.at += 1;
        }
        if self.peek() == b'.' && self.peek_at(1).is_ascii_digit() {
            self.at += 1;
            while self.peek().is_ascii_digit() {
                mantissa = mantissa.wrapping_mul(10).wrapping_add(u64::from(self.peek() - b'0'));
                digits += 1;
                scale += 1;
                self.at += 1;
            }
        }
        let mut exact = digits <= 15 && scale <= 22;
        if matches!(self.peek(), b'e' | b'E') {
            let sign = usize::from(matches!(self.peek_at(1), b'+' | b'-'));
            if self.peek_at(1 + sign).is_ascii_digit() {
                self.at += 1 + sign;
                while self.peek().is_ascii_digit() {
                    self.at += 1;
                }
                exact = false;
            }
        }
        const POWERS: [f64; 23] = [
            1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17,
            1e18, 1e19, 1e20, 1e21, 1e22,
        ];
        let n = if exact {
            let n = mantissa as f64 / POWERS[scale];
            if negative { -n } else { n }
        } else {
            self.src[start..self.at].trim_start_matches('+').parse().unwrap()
        };
        let mut unit = 0;
        if self.peek() == b'%' {
            self.at += 1;
            unit = PERCENT;
        } else if self.starts_ident() && !(self.peek() == b'-' && self.peek_at(1) == b'-') {
            // A unit stops before `-` and a digit, as in `1px-2px`.
            let from = self.at;
            while is_name(self.peek()) && !(self.peek() == b'-' && (self.peek_at(1).is_ascii_digit() || self.peek_at(1) == b'.')) {
                self.at += 1;
            }
            if self.peek() == b'\\' {
                return self.todo("escapes in units");
            }
            unit = self.v.strs.intern_static(&self.src[from..self.at]);
        }
        Ok(self.lit(V::Num(unit, n)))
    }

    fn hex_color(&mut self) -> R<u32> {
        let start = self.at;
        self.at += 1;
        if !self.peek().is_ascii_hexdigit() {
            // `#foo` is an unquoted string.
            if !self.starts_ident() {
                return self.err("Expected identifier.");
            }
            let t = self.interp_ident()?;
            let hash = self.v.strs.intern_static("#");
            let mut parts = self.vec();
            parts.push(hash);
            parts.extend_from_within_ast(self.ast, t);
            let t = self.tpl_of(parts);
            return Ok(self.push(Expr::Text(false, t)));
        }
        while self.peek().is_ascii_hexdigit() {
            self.at += 1;
        }
        if is_name(self.peek()) || self.peek() == b'#' && self.peek_at(1) == b'{' {
            // Letters after the digits make it a name, as in `#fade-in`.
            self.at = start + 1;
            if self.peek().is_ascii_digit() {
                return self.todo("this name after #");
            }
            let t = self.interp_ident()?;
            let hash = self.v.strs.intern_static("#");
            let mut parts = self.vec();
            parts.push(hash);
            parts.extend_from_within_ast(self.ast, t);
            let t = self.tpl_of(parts);
            return Ok(self.push(Expr::Text(false, t)));
        }
        let text = &self.src[start..self.at];
        let n = u32::from_str_radix(&text[1..], 16).or_else(|_| self.err("Expected hex digit."))?;
        let wide = |n: u32, count: u32| (0..count).fold(0, |v, i| v | ((n >> (4 * i) & 15) * 17) << (8 * i));
        let format = self.v.strs.intern_static(text);
        let mut c = match text.len() {
            4 => Color::from_hex(wide(n, 3), 1.0),
            7 => Color::from_hex(n, 1.0),
            5 => Color::from_hex(wide(n, 4) >> 8, f64::from(wide(n, 4) & 255) / 255.0),
            9 => Color::from_hex(n >> 8, f64::from(n & 255) / 255.0),
            _ => return self.todo("this name after #"),
        };
        if text.len() == 4 || text.len() == 7 {
            c.format = format;
        }
        let v = self.v.color(c);
        Ok(self.lit(v))
    }

    fn string(&mut self) -> R<u32> {
        let t = self.quoted_template()?;
        if t.len <= 1 {
            let id = if t.len == 0 { 0 } else { self.ast.extra[t.start as usize] };
            if id & EXPR == 0 {
                return Ok(self.lit(V::Str(true, id)));
            }
        }
        Ok(self.push(Expr::Text(true, t)))
    }

    /// The contents of a quoted string, with escapes decoded.
    fn quoted_template(&mut self) -> R<Tpl> {
        let quote = self.peek();
        self.at += 1;
        let mut parts = self.vec();
        let mut from = self.at;
        let mut decoded: Option<String> = None;
        loop {
            let c = self.peek();
            if c == quote || c == b'#' && self.peek_at(1) == b'{' {
                match decoded.take() {
                    Some(mut d) => {
                        d.push_str(&self.src[from..self.at]);
                        if !d.is_empty() {
                            parts.push(self.v.strs.intern(&d));
                        }
                    }
                    None => self.part(&mut parts, from, self.at),
                }
                if c == quote {
                    self.at += 1;
                    return Ok(self.tpl_of(parts));
                }
                let e = self.interpolation()?;
                parts.push(e);
                from = self.at;
                continue;
            }
            match c {
                0 if self.at >= self.s.len() => return self.err("Expected quote."),
                b'\n' => return self.err("Expected quote."),
                b'\\' => {
                    let d = decoded.get_or_insert_with(String::new);
                    d.push_str(&self.src[from..self.at]);
                    self.at += 1;
                    let next = self.peek();
                    if next == b'\n' {
                        self.at += 1;
                    } else if next.is_ascii_hexdigit() {
                        let start = self.at;
                        while self.at - start < 6 && self.peek().is_ascii_hexdigit() {
                            self.at += 1;
                        }
                        let n = u32::from_str_radix(&self.src[start..self.at], 16).unwrap();
                        if is_space(self.peek()) {
                            self.at += 1;
                        }
                        d.push(char::from_u32(n).filter(|&c| c != '\0').unwrap_or('\u{fffd}'));
                    } else {
                        let c = self.src[self.at..].chars().next();
                        let Some(c) = c else { return self.err("Expected quote.") };
                        d.push(c);
                        self.at += c.len_utf8();
                    }
                    from = self.at;
                }
                _ => self.at += 1,
            }
        }
    }

    fn parenthesized(&mut self) -> R<u32> {
        self.expect(b'(')?;
        let was = std::mem::replace(&mut self.in_parens, true);
        self.ws()?;
        if self.peek() == b')' {
            self.at += 1;
            self.in_parens = was;
            return Ok(self.list(&[], Sep::Undecided, false));
        }
        let first = self.space_expression()?;
        self.ws()?;
        let e = if self.peek() == b':' {
            self.map(first)?
        } else if self.peek() == b',' {
            let mut items = self.vec();
        items.push(first);
            while self.peek() == b',' {
                self.at += 1;
                self.ws()?;
                if self.peek() == b')' {
                    break;
                }
                items.push(self.space_expression()?);
                self.ws()?;
            }
            self.list_of(items, Sep::Comma)
        } else if self.in_calc {
            self.push(Expr::Paren(first))
        } else {
            first
        };
        self.expect(b')')?;
        self.in_parens = was;
        Ok(e)
    }

    fn map(&mut self, first: u32) -> R<u32> {
        let mut pairs = self.vec();
        let mut key = first;
        loop {
            self.expect(b':')?;
            self.ws()?;
            let value = self.space_expression()?;
            pairs.extend([key, value]);
            self.ws()?;
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
            self.ws()?;
            if self.peek() == b')' {
                break;
            }
            key = self.space_expression()?;
            self.ws()?;
        }
        if let Some(values) = self.literals(&pairs) {
            if let Ok(v) = self.v.map_from_pairs(&values) {
                pairs.clear();
                self.pool.push(pairs);
                return Ok(self.lit(v));
            }
        }
        let t = self.tpl_of(pairs);
        Ok(self.push(Expr::Map(t.start, t.len / 2)))
    }

    fn identifier_like(&mut self) -> R<u32> {
        let start = self.at;
        if self.peek() != b'#' {
            // The common case: a plain word.
            self.at += name_len(&self.s[start..]);
            if self.peek() == b'\\' {
                self.at = start;
                return self.escaped_word();
            }
            let c = self.peek();
            if c != b'#' || self.peek_at(1) != b'{' {
                let text = &self.src[start..self.at];
                if c == b'(' && text != "not" {
                    return self.function(text);
                }
                if c == b'.' && self.peek_at(1) != b'.' {
                    return self.namespaced(text);
                }
                match text {
                    "u" | "U" if c == b'+' => return self.todo("unicode ranges"),
                    "not" => {
                        self.ws()?;
                        let e = self.unary()?;
                        return Ok(self.push(Expr::Not(e)));
                    }
                    "null" => return Ok(self.lit(V::Null)),
                    "true" => return Ok(self.lit(V::Bool(true))),
                    "false" => return Ok(self.lit(V::Bool(false))),
                    _ => {}
                }
                let id = self.v.strs.intern_static(text);
                let v = self.v.named_color(id).unwrap_or(V::Str(false, id));
                return Ok(self.lit(v));
            }
            self.at = start;
        }
        let name = self.interp_ident()?;
        if self.peek() == b'(' {
            let was_calc = std::mem::replace(&mut self.in_calc, false);
            let args = self.arguments()?;
            self.in_calc = was_calc;
            let call = Call { dynamic_name: name, ..self.call_to(0, 0, NONE, args) };
            let call = self.push_call(call);
            return Ok(self.push(Expr::Call(call)));
        }
        Ok(self.push(Expr::Text(false, name)))
    }

    fn namespaced(&mut self, ns: &'a str) -> R<u32> {
        let ns = self.v.strs.intern_static(ns);
        let builtin = self.namespace(ns).flatten();
        self.at += 1;
        if self.peek() == b'$' {
            self.at += 1;
            let name = self.ident()?;
            self.public(name)?;
            let sym = self.symbol(name);
            if let Some(n) = builtin.and_then(|m| builtin_variable(m, self.v.strs.get(sym))) {
                return Ok(self.lit(V::Num(0, n)));
            }
            let r = self.ns_ref(ns, sym);
            return Ok(self.push(Expr::NsVar(r)));
        }
        let name = self.ident()?;
        self.public(name)?;
        let sym = self.symbol(name);
        if self.peek() != b'(' {
            return self.err("expected \"(\".");
        }
        let was_calc = std::mem::replace(&mut self.in_calc, false);
        let args = self.arguments()?;
        self.in_calc = was_calc;
        if let Some(module) = builtin {
            let Some(target) = builtin_function(module, self.v.strs.get(sym)) else {
                return self.todo(&format!("{module}.{name}()"));
            };
            self.check_exists_call(target, &args)?;
            let sym = self.v.strs.intern_static(target);
            // No stylesheet can replace it, so its slot is one that stays empty.
            let slot = self.slots.of(0, Member::Function, PERCENT);
            let call = Call { quick: quick_for(target, &args), ..self.call_to(sym, sym, slot, args) };
            let call = self.push_call(call);
            return Ok(self.push(Expr::Call(call)));
        }
        let slot = self.ns_ref(ns, sym);
        let call = Call { namespaced: true, ..self.call_to(sym, sym, slot, args) };
        let call = self.push_call(call);
        Ok(self.push(Expr::Call(call)))
    }

    /// A word with escapes. A character that a name may hold is written as
    /// itself, others keep a backslash.
    fn escaped_word(&mut self) -> R<u32> {
        let mut text = String::new();
        loop {
            let n = name_len(&self.s[self.at..]);
            text.push_str(&self.src[self.at..self.at + n]);
            self.at += n;
            if self.peek() != b'\\' {
                break;
            }
            self.at += 1;
            let digits = self.s[self.at..].iter().take(6).take_while(|c| c.is_ascii_hexdigit()).count();
            let c = if digits > 0 {
                let value = u32::from_str_radix(&self.src[self.at..self.at + digits], 16).unwrap();
                self.at += digits;
                if self.s[self.at..].starts_with(b"\r\n") {
                    return self.todo("this line break after an escape");
                }
                self.at += usize::from(is_space(self.peek()));
                match char::from_u32(value) {
                    Some(c) => c,
                    None => return self.err("Invalid Unicode code point."),
                }
            } else {
                match self.src[self.at..].chars().next() {
                    None | Some('\n' | '\r' | '\x0c') => return self.err("Expected escape sequence."),
                    Some(c) => {
                        self.at += c.len_utf8();
                        c
                    }
                }
            };
            // A digit cannot start a name.
            let start = text.is_empty() || text == "-";
            if c == '_' || c == '-' || c.is_ascii_alphabetic() || !c.is_ascii() || c.is_ascii_digit() && !start {
                text.push(c);
            } else if c.is_ascii_control() || c.is_ascii_digit() {
                text.push_str(&format!("\\{:x} ", c as u32));
            } else {
                text.push('\\');
                text.push(c);
            }
        }
        if matches!(self.peek(), b'(' | b'.' | b'#') || self.peek() == b'+' || matches!(&text[..], "not" | "null" | "true" | "false") {
            return self.todo("this escape in an identifier");
        }
        let id = self.v.strs.intern(&text);
        let v = self.v.named_color(id).unwrap_or(V::Str(false, id));
        Ok(self.lit(v))
    }

    fn check_exists_call(&self, name: &str, args: &Args) -> R<()> {
        if name != "variable-exists" || self.frame.locals.is_empty() {
            return Ok(());
        }
        // Locals have no names when the program runs.
        let name = (args.len == 1).then(|| self.literal(self.ast.extra[args.start as usize])).flatten();
        match name.map(V::k) {
            Some(K::Str(_, id)) if self.local(id).is_none() && !self.v.strs.get(id).contains('_') => Ok(()),
            _ => self.todo("variable-exists() where a local variable may match"),
        }
    }

    fn function(&mut self, text: &'a str) -> R<u32> {
        let owned;
        let lower = if text.bytes().any(|b| b.is_ascii_uppercase()) {
            owned = text.to_ascii_lowercase();
            &owned
        } else {
            text
        };
        if text.starts_with("--") {
            return self.todo("CSS functions");
        }
        match unvendor(lower) {
            "url" if text != "url" => return self.todo("this spelling of url()"),
            "url" => {
                if let Some(e) = self.plain_url(text)? {
                    return Ok(e);
                }
            }
            "element" | "expression" => return self.todo("element() and expression()"),
            "calc" if lower != "calc" => return self.todo("vendor-prefixed calc()"),
            _ => {}
        }
        if text == "if" {
            return self.if_function();
        }
        if matches!(lower, "progid" | "type") {
            return self.todo("this special function");
        }
        let calc = is_calc_name(lower) || matches!(lower, "min" | "max" | "round" | "abs");
        let was_calc = std::mem::replace(&mut self.in_calc, calc);
        let was_strict = std::mem::replace(&mut self.strict_calc, is_calc_name(lower));
        let args = self.arguments()?;
        self.in_calc = was_calc;
        self.strict_calc = was_strict;
        if lower == "var" && self.src[..self.at - 1].trim_end().ends_with(',') {
            return self.todo("var() with an empty fallback");
        }
        let name = self.v.strs.intern_static(text);
        let sym = self.symbol(text);
        self.check_exists_call(text, &args)?;
        let module = self.module;
        let slot = self.slots.of(module, Member::Function, sym);
        let mut target = (text, sym);
        let star = |m: &&'static str| builtin_function(m, self.v.strs.get(sym));
        if let Some(name) = self.star_builtins.iter().find_map(star) {
            if self.stars {
                return self.todo("a function of a built-in module used with `as *` next to others");
            }
            self.check_exists_call(name, &args)?;
            target = (name, self.v.strs.intern_static(name));
        }
        let call = Call { quick: quick_for(target.0, &args), ..self.call_to(name, target.1, slot, args) };
        let call = self.push_call(call);
        Ok(self.push(Expr::Call(call)))
    }

    /// Sass's `if()`. It evaluates only the branch it needs.
    fn if_function(&mut self) -> R<u32> {
        let back = self.at;
        if self.s[self.at + 1..].trim_ascii_start().starts_with(b"sass(") {
            self.at += 1;
            return self.if_clauses();
        }
        let args = self.arguments();
        if args.is_err() || self.peek() == b':' {
            self.at = back;
            return self.todo("the CSS form of if()");
        }
        let args = args?;
        if args.rest != NONE {
            return self.todo("if() with a rest argument");
        }
        let mut parts = [NONE; 3];
        for i in 0..args.len as usize {
            if i > 2 {
                return self.err_if_run("Only 3 arguments allowed.");
            }
            parts[i] = self.ast.extra[args.start as usize + i];
        }
        for i in 0..args.named_len as usize {
            let at = args.named as usize + i * 2;
            let slot = match self.v.strs.get(self.ast.extra[at]) {
                "condition" => 0,
                "if-true" => 1,
                "if-false" => 2,
                _ => return self.err_if_run("No such parameter."),
            };
            if parts[slot] != NONE {
                return self.err_if_run("An argument was passed both by position and by name.");
            }
            parts[slot] = self.ast.extra[at + 1];
        }
        if parts.contains(&NONE) {
            return self.err_if_run("Missing argument in if().");
        }
        let t = self.tpl(&parts);
        Ok(self.push(Expr::If(t.start)))
    }

    /// `sass(condition): value; else: value)`. Other conditions are for the
    /// browser and are not supported.
    fn if_clauses(&mut self) -> R<u32> {
        self.ws()?;
        if !self.s[self.at..].starts_with(b"sass(") {
            return self.todo("this form of if()");
        }
        self.at += 5;
        self.ws()?;
        let was_parens = std::mem::replace(&mut self.in_parens, true);
        let cond = self.expression()?;
        self.in_parens = was_parens;
        self.ws()?;
        self.expect(b')')?;
        self.ws()?;
        if self.peek() != b':' {
            return self.todo("this form of if()");
        }
        let was_calc = std::mem::replace(&mut self.in_calc, false);
        self.at += 1;
        self.ws()?;
        let yes = self.expression()?;
        self.ws()?;
        if self.peek() != b';' {
            return self.todo("if() without an else");
        }
        self.at += 1;
        self.ws()?;
        let no = if self.scan_word("else") {
            self.ws()?;
            self.expect(b':')?;
            self.ws()?;
            let no = self.expression()?;
            self.ws()?;
            if self.peek() != b')' {
                return self.todo("this form of if()");
            }
            self.at += 1;
            no
        } else {
            self.if_clauses()?
        };
        self.in_calc = was_calc;
        let t = self.tpl(&[cond, yes, no]);
        Ok(self.push(Expr::If(t.start)))
    }

    /// `url(...)` with an unquoted address.
    fn plain_url(&mut self, name: &'a str) -> R<Option<u32>> {
        let back = self.at;
        self.at += 1;
        while is_space(self.peek()) {
            self.at += 1;
        }
        let open = format!("{name}(");
        let mut parts = vec![self.v.strs.intern(&open)];
        let mut from = self.at;
        loop {
            match self.peek() {
                b'#' if self.peek_at(1) == b'{' => {
                    self.part(&mut parts, from, self.at);
                    let e = self.interpolation()?;
                    parts.push(e);
                    from = self.at;
                }
                b'!' | b'%' | b'&' | b'#' | b'*'..=b'~' => {
                    if self.peek() == b'\\' {
                        return self.todo("escapes in url()");
                    }
                    self.at += 1;
                }
                c if c >= 0x80 => self.at += 1,
                b')' => {
                    self.at += 1;
                    self.part(&mut parts, from, self.at);
                    let t = self.tpl_of(parts);
                    return Ok(Some(self.push(Expr::Text(false, t))));
                }
                c if is_space(c) => {
                    self.part(&mut parts, from, self.at);
                    while is_space(self.peek()) {
                        self.at += 1;
                    }
                    from = self.at;
                    if self.peek() != b')' {
                        break;
                    }
                }
                _ => break,
            }
        }
        self.at = back;
        Ok(None)
    }

    fn arguments(&mut self) -> R<Args> {
        self.expect(b'(')?;
        let was = std::mem::replace(&mut self.in_parens, false);
        let (mut positional, mut named) = (self.vec(), self.vec());
        let (mut rest, mut keyword_rest) = (NONE, NONE);
        loop {
            self.ws()?;
            if self.peek() == b')' {
                break;
            }
            if self.peek() == b',' {
                return self.err("Expected expression.");
            }
            if self.peek() == b'$' {
                // `$name: value`, unless it is just a variable.
                let back = self.at;
                self.at += 1;
                let name = self.ident()?;
                self.ws()?;
                if self.peek() == b':' {
                    self.at += 1;
                    self.ws()?;
                    let sym = self.symbol(name);
                    if named.chunks(2).any(|p: &[u32]| p[0] == sym) {
                        return self.err("Duplicate argument.");
                    }
                    let e = self.space_expression()?;
                    named.extend([sym, e]);
                    self.ws()?;
                    if self.peek() != b',' {
                        break;
                    }
                    self.at += 1;
                    continue;
                }
                self.at = back;
            }
            let e = self.space_expression()?;
            self.ws()?;
            if self.s[self.at..].starts_with(b"...") {
                self.at += 3;
                self.ws()?;
                if rest == NONE {
                    rest = e;
                } else {
                    keyword_rest = e;
                    if self.peek() == b',' {
                        self.at += 1;
                        self.ws()?;
                    }
                    break;
                }
            } else if !named.is_empty() || rest != NONE {
                return self.todo("a positional argument after others");
            } else {
                positional.push(e);
            }
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
        }
        self.expect(b')')?;
        self.in_parens = was;
        let p = self.tpl_of(positional);
        let n = self.tpl_of(named);
        Ok(Args { start: p.start, len: p.len, named: n.start, named_len: n.len / 2, rest, keyword_rest })
    }
}

pub const NO_TPL: Tpl = Tpl { start: 0, len: 0 };
pub const NO_ARGS: Args = Args { start: 0, len: 0, named: 0, named_len: 0, rest: NONE, keyword_rest: NONE };

trait ExtendAst {
    fn extend_from_within_ast(&mut self, ast: &Ast, t: Tpl);
}
impl ExtendAst for Vec<u32> {
    fn extend_from_within_ast(&mut self, ast: &Ast, t: Tpl) {
        self.extend_from_slice(&ast.extra[t.start as usize..(t.start + t.len) as usize]);
    }
}

/// The shortcut for a call to a built-in function, if it has one.
fn quick_for(name: &str, args: &Args) -> Quick {
    if cfg!(feature = "no-quick-calls") || args.named_len > 0 || args.rest != NONE {
        return Quick::No;
    }
    match (name, args.len) {
        ("map-get", 2) => Quick::MapGet,
        ("map-has-key", 2) => Quick::MapHasKey,
        ("type-of", 1) => Quick::TypeOf,
        _ => Quick::No,
    }
}

fn start_dashes(s: &[u8]) -> bool {
    s.starts_with(b"--")
}

fn is_special_function(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(unvendor(&lower), "calc" | "element" | "expression" | "url" | "and" | "or" | "not" | "clamp")
}

/// Functions that are always calculations unless a stylesheet defines them.
pub fn is_calc_name(name: &str) -> bool {
    matches!(
        name,
        "calc" | "clamp" | "hypot" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2" | "sqrt" | "exp"
            | "sign" | "mod" | "rem" | "pow" | "log"
    )
}

/// How many name characters `s` starts with. Works on eight bytes at a time,
/// because a loop over single bytes ends in a mispredicted branch.
#[inline]
fn name_len(s: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x80 * ONES;
    // The high bit of each byte that is at least `from`, for bytes below 128.
    let at_least = |x: u64, from: u8| x + (0x80 - u64::from(from)) * ONES;
    let mut i = 0;
    while let Some(word) = s.get(i..i + 8) {
        let x = u64::from_le_bytes(word.try_into().unwrap());
        let low = x & !HIGH;
        let letter = low | (0x20 * ONES);
        let letters = at_least(letter, b'a') & !at_least(letter, b'z' + 1);
        let digits = at_least(low, b'0') & !at_least(low, b'9' + 1);
        let other = |c: u8| !at_least(low ^ (u64::from(c) * ONES), 1);
        let stop = !(letters | digits | other(b'-') | other(b'_') | x) & HIGH;
        if stop != 0 {
            return i + stop.trailing_zeros() as usize / 8;
        }
        i += 8;
    }
    s[i..].iter().position(|&b| !is_name(b)).map_or(s.len(), |n| i + n)
}

/// How many spaces `s` starts with, up to eight.
#[inline]
fn spaces(s: &[u8]) -> usize {
    match s.get(..8) {
        Some(word) => {
            let x = u64::from_le_bytes(word.try_into().unwrap()) ^ 0x2020_2020_2020_2020;
            x.trailing_zeros() as usize / 8
        }
        None => 0,
    }
}

/// Offset of `needle`, or the length if absent.
#[inline]
fn memchr(needle: u8, s: &[u8]) -> usize {
    let pattern = u64::from(needle) * 0x0101_0101_0101_0101;
    let mut i = 0;
    while i + 8 <= s.len() {
        let x = u64::from_le_bytes(s[i..i + 8].try_into().unwrap()) ^ pattern;
        let hit = x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080;
        if hit != 0 {
            return i + hit.trailing_zeros() as usize / 8;
        }
        i += 8;
    }
    s[i..].iter().position(|&b| b == needle).map_or(s.len(), |p| i + p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_end_of_a_name() {
        for c in 0..=255u8 {
            for at in 0..10 {
                let mut s = *b"aZ09-_\xc3\xa9zz";
                s[at] = c;
                let expected = s.iter().position(|&b| !is_name(b)).unwrap_or(s.len());
                assert_eq!(name_len(&s), expected, "{s:?}");
            }
        }
    }
}
