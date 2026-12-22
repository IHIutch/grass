//! Statements, the scopes they open, and at-rules.

use super::cursor::*;
use super::expr::*;
use super::{In, Local, OpenLoop, Parser};
use crate::program::ast::*;
use crate::values::builtins::BUILTINS;
use crate::values::sass_modules::builtin_module;
use crate::values::*;
use crate::vars::{Member, VARIABLE};

impl Parser<'_, '_> {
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
        let global = self.vars.slot(self.module, Member::Var, sym);
        self.frame.next = self.frame.max;
        let slot = self.declare(sym, global);
        self.frame.clears.last_mut().unwrap().push(slot);
        (slot, global)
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

    pub(super) fn statements(&mut self, top: bool) -> R<Block> {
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
                    let sym = self.v.symbol(name);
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
                let ns = self.v.intern_static(name);
                let var = self.ident()?;
                self.public(var)?;
                let sym = self.v.symbol(var);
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
                let id = self.v.intern_static(name);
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
            let g = self.vars.slot(module, Member::Var, sym);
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
                self.vars.allow_config(self.module, sym);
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
                    let s = self.v.text(self.ast.extra[last]);
                    if let Some(rest) = s.strip_suffix("optional").and_then(|r| r.trim_end().strip_suffix('!')) {
                        optional = true;
                        self.ast.extra[last] = self.v.intern_static(rest.trim_end());
                        if rest.trim_end().is_empty() {
                            text.len -= 1;
                        }
                    }
                }
                let odd = |&p: &u32| p & EXPR == 0 && self.v.text(p).contains(['!', '/']);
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
                let text = self.v.intern_static(&self.src[start - 1..start + name.len()]);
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

    fn include(&mut self) -> R<Stmt> {
        let name = self.ident()?;
        self.not_dashed(name)?;
        let (mut ns, mut sym) = (NONE, self.v.symbol(name));
        if self.peek() == b'.' {
            self.at += 1;
            let member = self.ident()?;
            self.public(member)?;
            ns = self.v.intern_static(name);
            sym = self.v.symbol(member);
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
            self.v.name_callable(decl.name);
            self.ast.callables.push(decl);
            content = self.ast.callables.len() as u32 - 1;
        } else {
            self.end_statement()?;
        }
        let module = self.module;
        let slot = if ns == NONE { self.vars.slot(module, Member::Mixin, sym) } else { self.ns_ref(ns, sym) };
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
            syms.push(self.v.symbol(name));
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
        let sym = self.v.symbol(name);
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
            let sym = self.v.symbol(name);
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
        let sym = self.v.symbol(name);
        self.ws()?;
        let mut decl = Callable {
            name: self.v.intern_static(name),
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
        self.v.name_callable(decl.name);
        self.ast.callables.push(decl);
        let id = self.ast.callables.len() as u32 - 1;
        let module = self.module;
        Ok(if mixin {
            Stmt::DefineMixin(self.vars.slot(module, Member::Mixin, sym), id)
        } else {
            Stmt::DefineFunction(self.vars.slot(module, Member::Function, sym), id)
        })
    }

    fn import(&mut self) -> R<()> {
        loop {
            self.ws()?;
            if !matches!(self.peek(), b'"' | b'\'') {
                return self.todo("a plain CSS @import");
            }
            let url = self.static_string()?;
            let text = self.v.text(url);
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
        Ok(self.v.intern_static(&self.src[start..self.at - 1]))
    }

    /// What a namespace stands for: a built-in module, or another one (None).
    /// None if it only names a built-in module.
    fn use_rule(&mut self) -> R<Option<Stmt>> {
        if self.seen_non_use || !self.at_top() {
            return self.err("@use rules must be written before any other rules.");
        }
        let url = self.static_string()?;
        let text = self.v.text(url);
        let base = text.rsplit(['/', ':']).next().unwrap();
        let base = base.strip_prefix('_').unwrap_or(base).split('.').next().unwrap();
        let mut name = self.v.intern_static(base);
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
                name = self.v.intern_static(n);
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
                return self.err(&format!("There's already a module with namespace \"{}\".", self.v.text(name)));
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
                let sym = self.v.symbol(name);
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
        if self.v.text(url).starts_with("sass:") {
            return self.todo("@forward of a built-in module");
        }
        self.ws()?;
        let mut prefix = NONE;
        if self.s[self.at..].starts_with(b"as") && !is_name(self.peek_at(2)) {
            self.at += 2;
            self.ws()?;
            let n = self.ident()?;
            prefix = self.v.symbol(n);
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
                    let sym = self.v.symbol(n);
                    names.push(if variable { sym | VARIABLE } else { sym });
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
            parts.push(self.v.intern_static(", "));
        }
        Ok(self.tpl_of(parts))
    }

    fn media_query(&mut self, parts: &mut Vec<u32>) -> R<()> {
        if self.peek() == b'(' {
            self.media_feature(parts)?;
            self.ws()?;
            for (word, text) in [("and", " and "), ("or", " or ")] {
                if self.scan_word(word) {
                    parts.push(self.v.intern_static(text));
                    return self.media_logic(parts, word);
                }
            }
            return Ok(());
        }
        if !self.starts_interp_ident() {
            return self.err("Expected media query.");
        }
        if self.scan_word("not") {
            parts.push(self.v.intern_static("not"));
            self.ws()?;
            if !self.starts_interp_ident() {
                return self.todo("this media query");
            }
        } else {
            let t = self.interp_ident()?;
            parts.extend_from_slice(self.ast.parts(t));
        }
        self.ws()?;
        if !self.starts_interp_ident() {
            if self.peek() == b'(' {
                return self.todo("this media query");
            }
            return Ok(());
        }
        parts.push(self.v.intern_static(" "));
        if !self.at_and() {
            let t = self.interp_ident()?;
            parts.extend_from_slice(self.ast.parts(t));
            self.ws()?;
            if !self.at_and() {
                return Ok(());
            }
            parts.push(self.v.intern_static(" "));
        }
        self.scan_word("and");
        parts.push(self.v.intern_static("and "));
        self.media_logic(parts, "and")
    }

    fn at_and(&self) -> bool {
        self.s[self.at..].get(..3).is_some_and(|w| w.eq_ignore_ascii_case(b"and")) && !is_name(self.peek_at(3))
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
                parts.push(self.v.intern_static(text));
            }
        }
    }

    fn media_feature(&mut self, parts: &mut Vec<u32>) -> R<()> {
        self.expect(b'(')?;
        parts.push(self.v.intern_static("("));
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
            parts.push(self.v.intern_static(": "));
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
                parts.push(self.v.intern(&op));
                self.ws()?;
                let e = self.media_expression()?;
                parts.push(e | EXPR);
                self.ws()?;
            }
        }
        self.ws()?;
        self.expect(b')')?;
        parts.push(self.v.intern_static(")"));
        Ok(())
    }

    /// `[not] (name: value) [and (name: value)]...`; no other forms.
    fn supports_condition(&mut self) -> R<Tpl> {
        let mut parts = self.vec();
        if self.at_word("not") {
            self.at += 3;
            parts.push(self.v.intern_static("not "));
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
                    parts.push(self.v.intern_static(text));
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
        parts.push(self.v.intern_static("("));
        let custom = self.s[self.at..].starts_with(b"--");
        let t = self.interp_ident()?;
        parts.extend_from_slice(self.ast.parts(t));
        if self.peek() != b':' {
            return self.todo("this @supports condition");
        }
        self.at += 1;
        if custom {
            parts.push(self.v.intern_static(":"));
            let raw = self.raw_value()?;
            if raw.is_empty() {
                return self.todo("this @supports condition");
            }
            parts.extend(raw);
        } else {
            self.ws()?;
            parts.push(self.v.intern_static(": "));
            let calls = self.ast.calls.len();
            let e = self.expression()?;
            // Calculations must keep their form.
            if self.ast.calls[calls..].iter().any(|c| {
                BUILTINS.get(c.sym.wrapping_sub(FIRST_NAME) as usize).is_some_and(|b| b.calc.is_some())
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
        parts.push(self.v.intern_static(")"));
        self.ws()
    }
}
