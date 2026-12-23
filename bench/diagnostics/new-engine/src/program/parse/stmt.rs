//! Statements, the scopes they open, and at-rules.

use super::cursor::*;
use super::expr::*;
use super::{ANY, In, Local, LocalCallable, Name, OpenLoop, Parser, Waiting};
use crate::program::ast::*;
use crate::url;
use crate::values::deprecated::Deprecation;
use crate::values::sass_modules::{builtin_module, builtin_variable};
use crate::values::*;
use crate::vars::{Member, VARIABLE};

impl<'a> Parser<'_, 'a> {
    // ---- scopes ---------------------------------------------------------

    pub(super) fn new_slot(&mut self) -> u32 {
        let slot = self.next_slot();
        self.frame.next += 1;
        self.frame.max = self.frame.max.max(self.frame.next);
        slot
    }

    /// The slot that `new_slot` would return.
    fn next_slot(&mut self) -> u32 {
        if self.frame.unshared {
            self.frame.next = self.frame.max;
        }
        self.frame.next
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
        self.frame.clears.last_mut().unwrap().push(Stmt::Clear(slot));
        (slot, global)
    }

    /// Where the program keeps what Dart Sass remembers about a name, if that
    /// matters.
    pub(super) fn state(&self, sym: u32) -> Option<u32> {
        self.frame.states.iter().find(|s| s.0 == sym).map(|s| s.1)
    }

    /// The same for a function or mixin, whose name no variable has.
    pub(super) fn callable_state(&mut self, member: Member, sym: u32) -> Option<u32> {
        if self.frame.states.is_empty() {
            return None;
        }
        let name = self.v.intern(&callable_name(member, self.v.text(sym)));
        self.state(name)
    }

    /// A callable or a content block starts, for which Dart Sass remembers
    /// nothing yet. Returns how many slots that takes.
    fn forget_all(&mut self) -> u32 {
        for i in 0..self.vars.remembered.len() {
            let (module, sym) = self.vars.remembered[i];
            if module == self.module {
                let slot = self.new_slot();
                self.frame.states.push((sym, slot));
            }
        }
        self.frame.states.len() as u32
    }

    /// It remembers the parameters, which are the variables since `first`.
    fn remember_params(&mut self, first: usize) {
        for l in &self.frame.locals[first..] {
            if let Some(state) = self.state(l.sym) {
                self.frame.clears.last_mut().unwrap().push(Stmt::Remember(state, false));
            }
        }
    }

    /// Parses `{ ... }` in a new scope.
    fn block(&mut self, flow: bool) -> R<Block> {
        self.ws()?;
        self.scoped(flow, |p| p.braces())
    }

    /// A block in the scope that is open.
    fn braces(&mut self) -> R<Block> {
        if self.indent.on {
            let mark = self.tmp.len();
            self.deeper_lines()?;
            return Ok(self.block_since(mark));
        }
        self.expect(b'{')?;
        let block = self.statements(false)?;
        self.expect(b'}')?;
        Ok(block)
    }

    /// The same with where it is. With `declares`, the block may hold
    /// declarations, and with `Some(true)` also `@extend`.
    fn block_with_span(&mut self, declares: Option<bool>) -> R<(Block, Span)> {
        self.ws()?;
        let open = self.at;
        let block = match declares {
            Some(extends) => self.declaring(extends, |p| p.block(false))?,
            None => self.block(false)?,
        };
        Ok((block, self.span(open, self.at)))
    }

    /// Adds a statement to the block being parsed. It goes from `start` to
    /// here, without its `;`.
    pub(super) fn add(&mut self, stmt: Stmt, start: usize) {
        let mut span = self.span(start, self.end_from(self.at));
        if let Stmt::Include(call) = stmt {
            let call = &self.ast.calls[call as usize];
            if call.content == NONE {
                // Without a comment after it.
                span = call.span;
            }
        }
        self.tmp.push(stmt);
        self.tmp_spans.push(span);
        if !self.after.is_empty() {
            self.add_after();
        }
    }

    #[cold]
    fn add_after(&mut self) {
        for stmt in std::mem::take(&mut self.after) {
            self.add_hidden(stmt);
        }
    }

    /// Where a statement ends if the next one starts at `at`.
    fn end_from(&self, at: usize) -> usize {
        at - usize::from(self.s[at - 1] == b';' && !self.indent.on)
    }

    /// Adds a statement that is not in the source.
    pub(super) fn add_hidden(&mut self, stmt: Stmt) {
        self.add_at(stmt, Span(0, 0));
    }

    fn add_at(&mut self, stmt: Stmt, span: Span) {
        self.tmp.push(stmt);
        self.tmp_spans.push(span);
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
        let (block, before, after) = self.scope(flow, f)?;
        Ok(self.wrapped(&before, block, &after))
    }

    /// A block with statements before and after it that are not in the source.
    fn wrapped(&mut self, before: &[Stmt], block: Block, after: &[Stmt]) -> Block {
        if before.is_empty() && after.is_empty() {
            return block;
        }
        let start = self.ast.stmts.len();
        self.ast.stmts.extend(before);
        let all = block.start as usize..(block.start + block.len) as usize;
        self.ast.stmts.extend_from_within(all.clone());
        self.ast.stmts.extend(after);
        self.ast.stmt_spans.resize(start + before.len(), Span(0, 0));
        self.ast.stmt_spans.extend_from_within(all);
        self.ast.stmt_spans.resize(self.ast.stmts.len(), Span(0, 0));
        Block { start: start as u32, len: (self.ast.stmts.len() - start) as u32 }
    }

    /// The rest of a loop: the condition of `@while`, then the body. `vars`
    /// are set by the loop itself. Returns the condition, their slots and the
    /// body.
    fn loop_scope(&mut self, vars: &[u32], has_condition: bool) -> R<(u32, Vec<u32>, Block)> {
        let (start, indent, notices) = (self.at, self.indent, self.notices.len());
        let mut carried: Vec<u32> = Vec::new();
        loop {
            let (mut cond, mut slots) = (NONE, Vec::new());
            let mut more = Vec::new();
            let (mut body, before, after) = self.scope(true, |p| {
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
                let block = p.braces()?;
                more = p.frame.loops.pop().unwrap().carried;
                if p.frame.loops.is_empty() || !more.is_empty() {
                    p.frame.reads.truncate(reads);
                }
                Ok(block)
            })?;
            if more.is_empty() {
                // The variables live through all rounds: clear them once.
                before.iter().for_each(|&s| self.add_hidden(s));
                self.after.extend(after);
                let known: Vec<Stmt> =
                    vars.iter().filter_map(|&sym| Some(Stmt::Remember(self.state(sym)?, false))).collect();
                body = self.wrapped(&known, body, &[]);
                return Ok((cond, slots, body));
            }
            carried.extend(more);
            (self.at, self.indent) = (start, indent);
            self.notices.truncate(notices);
        }
    }

    /// Runs `f` in a new scope. Also returns what to do before and after the
    /// block.
    fn scope(&mut self, flow: bool, f: impl FnOnce(&mut Self) -> R<Block>) -> R<(Block, Vec<Stmt>, Vec<Stmt>)> {
        let (was_flow, was_control) = (self.flow_only, self.in_control);
        self.flow_only &= flow;
        self.in_control |= flow;
        self.depth += 1;
        if self.depth > super::MOST_LEVELS {
            return self.todo("nesting this deep");
        }
        self.frame.scope += 1;
        let mark = self.frame.locals.len();
        let next = self.frame.next;
        let (callables, waiting) = (self.frame.callables.len(), self.waiting.len());
        self.frame.clears.push(Vec::new());
        let forwarding = (self.frame.forwarding, self.frame.before_forwards.take());
        let block = f(self)?;
        if !self.in_block && self.waiting.len() > waiting {
            self.tell_waiting(waiting, mark, callables)?;
        }
        let before = self.frame.clears.pop().unwrap();
        let mut after = Vec::new();
        for c in self.frame.callables.split_off(callables) {
            after.extend(self.callable_state(c.member, c.sym).map(|state| Stmt::Forget(state, c.slot)));
        }
        after.extend(self.frame.before_forwards.map(Stmt::DropForwards));
        (self.frame.forwarding, self.frame.before_forwards) = forwarding;
        for i in mark..self.frame.locals.len() {
            let Local { sym, slot, .. } = self.frame.locals[i];
            after.extend(self.state(sym).map(|state| Stmt::Forget(state, slot)));
            if self.frame.locals[..mark].iter().any(|l| l.sym == sym) {
                self.frame.hid.push(sym);
                self.check_hidden(sym)?;
            }
        }
        self.frame.locals.truncate(mark);
        self.frame.next = next;
        self.frame.scope -= 1;
        self.depth -= 1;
        (self.flow_only, self.in_control) = (was_flow, was_control);
        Ok((block, before, after))
    }

    /// A block ends that defined functions or mixins. What these wait for may
    /// be its variables since `locals` or its `callables` since that one.
    #[cold]
    fn tell_waiting(&mut self, waiting: usize, locals: usize, callables: usize) -> R<()> {
        let mut all = std::mem::take(&mut self.waiting);
        let mut late = Vec::new();
        for w in &mut all[waiting..] {
            let variable = |l: &&Local| w.sym == NONE || l.sym == w.sym;
            for l in self.frame.locals[locals..].iter().rev().filter(variable) {
                match w.what {
                    Name::Variable(_) => w.slots.push(l.slot | OUTER),
                    Name::Variables(_) => add_name(&mut w.all, l.sym, l.slot | OUTER),
                    Name::Global => return self.vars.must_remember(self.module, l.sym),
                    _ => continue,
                }
                late.push(l.slot);
            }
            for c in self.frame.callables[callables..].iter().rev() {
                match w.what {
                    Name::Callable(member, _) if (c.member, c.sym) == (member, w.sym) => w.slots.push(c.slot | OUTER),
                    Name::Callables(_) => {
                        add_name(&mut w.all, c.name(), c.slot | OUTER);
                    }
                    _ => continue,
                }
                late.push(c.slot);
            }
        }
        // A content block may run again.
        late.sort_unstable();
        late.dedup();
        self.frame.clears.last_mut().unwrap().extend(late.into_iter().map(Stmt::Clear));
        if self.frame.clears.len() == 1 {
            for w in all.drain(waiting..) {
                self.found(w);
            }
        }
        self.waiting = all;
        Ok(())
    }

    /// No block is left that a name could refer to.
    fn found(&mut self, w: Waiting) {
        match w.what {
            Name::Variable(id) if !w.slots.is_empty() => {
                let slots = self.tpl(&w.slots);
                let sight = &mut self.ast.sights[id as usize];
                (sight.slots, sight.len) = (slots.start, slots.len);
            }
            Name::Callable(_, call) => self.chain(call, &w.slots, NONE),
            Name::Variables(at) => {
                let (call, start, len) = self.ast.in_sight[at];
                let mut names = self.ast.parts(Tpl { start, len }).to_vec();
                for (sym, slots) in w.all {
                    if names.chunks(2).any(|n| n[0] == sym) {
                        continue;
                    }
                    let global = self.vars.slot(self.module, Member::Var, sym);
                    let slots = self.tpl(&slots);
                    self.ast.sights.push(Sight { slots: slots.start, len: slots.len, global, state: NONE });
                    names.extend([sym, self.ast.sights.len() as u32 - 1]);
                }
                let names = self.tpl(&names);
                self.ast.in_sight[at] = (call, names.start, names.len);
            }
            Name::Callables(at) => {
                let found = self.chains_of(&w.all, false);
                let call = self.ast.callables_in_sight[at].0;
                self.ast.callables_in_sight[at] = (call, found.start, found.len);
            }
            _ => {}
        }
    }

    fn at_top(&self) -> bool {
        self.depth == 0 && self.kind == In::File
    }

    /// At the top level of a file, which may stand for a block of another one.
    fn at_file_top(&self) -> bool {
        self.depth == self.top && self.kind == In::File
    }

    // ---- statements -----------------------------------------------------

    pub(super) fn statements(&mut self, top: bool) -> R<Block> {
        let mark = self.tmp.len();
        if self.indent.on {
            self.lines()?;
            self.end_of_file()?;
            return Ok(self.block_since(mark));
        }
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
            let start = self.at;
            match self.peek() {
                0 if self.at >= self.s.len() => {
                    if !top {
                        let nested = self.in_declaration;
                        return self.err(if nested { "Expected identifier." } else { "expected end of rule." });
                    }
                    self.end_of_file()?;
                    break;
                }
                b'}' => {
                    if top {
                        return self.err_at("unmatched \"}\".", self.at, self.at + 1);
                    }
                    break;
                }
                b'/' if self.peek_at(1) == b'*' => {
                    let s = self.loud_comment()?;
                    self.add(s, start);
                }
                _ => self.statement(start)?,
            }
        }
        Ok(self.block_since(mark))
    }

    /// The statements that were added since there were `mark` of them.
    fn block_since(&mut self, mark: usize) -> Block {
        let start = self.ast.stmts.len() as u32;
        let len = (self.tmp.len() - mark) as u32;
        self.ast.stmts.extend(self.tmp.drain(mark..));
        self.ast.stmt_spans.extend(self.tmp_spans.drain(mark..));
        Block { start, len }
    }

    /// What `!global` sets exists once the file has run, reached or not.
    fn end_of_file(&mut self) -> R<()> {
        for (sym, span) in std::mem::take(&mut self.deep_globals) {
            let null = self.lit(V::Null);
            if self.depth > 0 {
                let stmt = self.assign(sym, null, true, false)?;
                self.add_at(stmt, span);
                for stmt in std::mem::take(&mut self.after) {
                    self.add_hidden(stmt);
                }
                continue;
            }
            let slot = self.vars.slot(self.module, Member::Var, sym);
            if self.module != 0 {
                self.vars.allow_config(self.module, sym);
            }
            self.add_at(Stmt::DefaultGlobal(slot, null, true), span);
        }
        Ok(())
    }

    /// Any statement but a comment.
    #[inline]
    pub(super) fn statement(&mut self, start: usize) -> R<()> {
        let s = match self.peek() {
            b'$' => {
                let sym = self.variable_name()?;
                let globals = self.deep_globals.len();
                let s = self.variable(sym, NONE)?;
                self.add(s, start);
                if self.deep_globals.len() > globals {
                    self.deep_globals[globals].1 = self.span(start, self.end_from(self.at));
                }
                return Ok(());
            }
            b'@' => return self.at_rule(),
            _ if self.in_function() && !self.at_module_variable() => return self.not_in_function(),
            b'&' | b'>' | b'+' | b'~' | b'[' | b'%' => self.style_rule()?,
            _ => self.declaration_or_rule()?,
        };
        self.add(s, start);
        Ok(())
    }

    pub(super) fn in_function(&self) -> bool {
        self.kind == In::Function
    }

    /// Fails on what a function may not hold, after a look at what it is.
    #[cold]
    fn not_in_function<T>(&mut self) -> R<T> {
        let start = self.at;
        let variable = self.ident().and_then(|_| self.expect(b'.')).and_then(|_| self.expect(b'$'));
        self.at = start;
        self.kind = In::File;
        self.declares = true;
        let (what, end) = match self.declaration_or_rule() {
            Ok(Stmt::Rule(..)) => ("style rules", self.at),
            Ok(_) => ("declarations", self.at - usize::from(self.s[self.at - 1] == b';')),
            Err(e) if e.unsupported => return Err(e),
            Err(_) => return variable.and_then(|_| self.no_ident()),
        };
        self.err_at(&format!("@function rules may not contain {what}."), start, end)
    }

    /// At `name.$variable`.
    fn at_module_variable(&self) -> bool {
        let n = self.s[self.at..].iter().take_while(|&&c| is_name(c)).count();
        self.starts_ident() && self.peek_at(n) == b'.' && self.peek_at(n + 1) == b'$'
    }

    fn end_statement(&mut self) -> R<()> {
        self.end_of("")
    }

    /// The end of the statement that `what` names in messages.
    pub(super) fn end_of(&mut self, what: &str) -> R<()> {
        self.ws()?;
        if self.indent.on {
            return self.end_of_line(what);
        }
        match self.peek() {
            b';' => self.at += 1,
            b'}' => {}
            0 if self.at >= self.s.len() => {}
            _ => return self.err("expected \";\"."),
        }
        Ok(())
    }

    fn loud_comment(&mut self) -> R<Stmt> {
        let start = self.at;
        let line = self.s[..start].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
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
                c @ (b'\r' | 0x0c) => {
                    self.part(&mut parts, from, self.at);
                    self.at += 1;
                    if c == 0x0c || self.peek() != b'\n' {
                        self.word(&mut parts, "\n");
                    }
                    from = self.at;
                }
                _ => self.at += 1,
            }
        }
        self.part(&mut parts, from, self.at);
        let text = self.tpl_of(parts);
        let c = Comment { text, column: (start - line) as u32, span: self.span(start, self.at) };
        self.ast.comments.push(c);
        Ok(Stmt::Comment(self.ast.comments.len() as u32 - 1))
    }

    pub(super) fn style_rule(&mut self) -> R<Stmt> {
        self.seen_non_use = true;
        if self.in_declaration {
            return self.no_ident();
        }
        let start = self.at;
        let sel = if self.declares { self.raw_selector_after_name()? } else { self.raw_selector()? };
        if sel.len == 0 {
            return self.no_selector();
        }
        if self.indent.on {
            return self.indented_rule(sel, start);
        }
        if self.peek() != b'{' {
            return self.err("expected \"{\".");
        }
        let (body, span) = self.block_with_span(Some(true))?;
        Ok(Stmt::Rule(sel, body, span))
    }

    /// Fails because what comes next is no selector.
    #[cold]
    fn no_selector<T>(&mut self) -> R<T> {
        let start = self.at;
        self.raw_value(Raw::AtRule)?;
        if self.at == start {
            return self.err("expected end of rule.");
        }
        self.err_from("unrecognized syntax", start)
    }

    fn indented_rule(&mut self, sel: Tpl, start: usize) -> R<Stmt> {
        let end = self.at;
        // For Dart Sass the selector ends too early if it had comments.
        let comments = self.indent.skipped.saturating_sub(1) as u32;
        let (body, mut span) = self.block_with_span(Some(true))?;
        span.0 -= comments;
        self.warn_if_empty(start, end);
        Ok(Stmt::Rule(sel, body, span))
    }

    /// Warns if the block that ended holds nothing. The selector was between
    /// `start` and `end`.
    fn warn_if_empty(&mut self, start: usize, end: usize) {
        if self.indent.on && self.indent.empty {
            let text = "This selector doesn't have any properties and won't be rendered.";
            self.notice(None, start, end, What::Text(text));
        }
    }

    fn declaration_or_rule(&mut self) -> R<Stmt> {
        let start = self.at;
        // Such a character before the name hides a property from old browsers.
        let hack = matches!(self.peek(), b':' | b'*' | b'.') || self.peek() == b'#' && self.peek_at(1) != b'{';
        if hack && (self.in_declaration || self.declares && self.hacked_property()) {
            self.at += 1;
            self.ws()?;
        }
        if !self.starts_interp_ident() {
            if !self.in_declaration {
                self.at = start;
            }
            return self.style_rule();
        }
        let from = self.at;
        let interpolated = self.peek() == b'#' || self.peek_at(1) == b'#';
        // `ns.$name: value`, or a name without interpolation.
        let mut plain = None;
        if !interpolated {
            let name = self.ident()?;
            if self.peek() == b'.' && self.peek_at(1) == b'$' && !self.plain && !hack {
                self.at += 2;
                let ns = self.v.intern_static(name);
                let var = self.ident()?;
                self.public(var, start)?;
                let sym = self.v.symbol(var);
                return self.variable(sym, ns);
            }
            if self.peek() == b'#' {
                self.at = from;
            } else {
                self.comment_in_name()?;
                plain = Some(&self.src[start..self.at]);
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
            None => {
                let name = self.interp_ident(false)?;
                let end = self.at;
                self.comment_in_name()?;
                if from == start && end == self.at {
                    name
                } else {
                    let mut parts = self.vec();
                    self.part(&mut parts, start, from);
                    parts.extend_from_slice(self.ast.parts(name));
                    self.part(&mut parts, end, self.at);
                    self.tpl_of(parts)
                }
            }
        };
        let name_end = self.at;
        if self.in_declaration {
            self.ws()?;
            if self.peek() != b':' {
                return self.err("expected \":\".");
            }
            if self.s[start..].starts_with(b"--") {
                self.at = name_end;
                return self.err_from(NOT_NESTED, start);
            }
        }
        self.ws()?;
        let custom = self.s[start..].starts_with(b"--");
        let raw = custom || self.in_css_function && plain.is_some_and(|name| name.eq_ignore_ascii_case("result"));
        // In the indented syntax, `a:b` is always a selector.
        let selector = |p: &Self| p.peek_at(1) == b':' || p.indent.on && p.interp_ident_at(1);
        if self.peek() != b':' || !self.in_declaration && !raw && selector(self) {
            self.at = start;
            return self.style_rule();
        }
        self.at += 1;
        if raw {
            if self.peek() == b'{' && !self.indent.on && custom {
                return self.err("expected \";\".");
            }
            let from = self.at;
            let parts = self.raw_value(Raw::Property)?;
            if parts.is_empty() && self.indent.on && !self.at_line_end() {
                return self.err("Expected token.");
            }
            let value = self.tpl_of(parts);
            let value = self.push(Expr::Text(false, value));
            self.is_at(value, from, self.at);
            let span = self.span(self.at, self.at);
            self.end_of(if custom { "custom property" } else { "@function result" })?;
            self.ast.decls.push(Decl { name, value, span });
            return Ok(Stmt::CustomDecl(self.ast.decls.len() as u32 - 1));
        }
        // `a:hover {` against `color:red;`: look for what ends the statement.
        let unclear = !self.in_declaration && self.starts_interp_ident();
        if unclear && self.ends_with_block() {
            self.at = start;
            return self.style_rule();
        }
        self.ws()?;
        let mut value = NONE;
        if !self.at_nested()? {
            let from = self.at;
            let read = self.expression().and_then(|value| {
                self.ws()?;
                if unclear && !self.ends_statement() { self.err("expected \";\".") } else { Ok(value) }
            });
            value = match read {
                Err(e) if unclear && !e.unsupported => {
                    self.at = from;
                    self.raw_text(Text::Any)?;
                    if self.peek() == b';' {
                        return Err(e);
                    }
                    self.at = start;
                    return self.style_rule();
                }
                value => value?,
            };
        }
        let span = self.span(self.at, self.at);
        self.ast.decls.push(Decl { name, value, span });
        let decl = self.ast.decls.len() as u32 - 1;
        self.ws()?;
        if self.at_nested()? {
            let was = std::mem::replace(&mut self.in_declaration, true);
            let (body, span) = self.block_with_span(None)?;
            self.ast.decls[decl as usize].span = span;
            self.in_declaration = was;
            return Ok(Stmt::NestedDecl(decl, body));
        }
        self.end_statement()?;
        Ok(Stmt::Decl(decl))
    }

    /// Skips a comment right after the name of a property, of which Dart Sass
    /// takes it for a part.
    fn comment_in_name(&mut self) -> R<()> {
        if self.peek() == b'/' && self.peek_at(1) == b'*' && !self.in_declaration { self.comment() } else { Ok(()) }
    }

    /// Whether a statement or its value may end here.
    fn ends_statement(&self) -> bool {
        self.at >= self.s.len() || matches!(self.peek(), b';' | b'{' | b'}')
    }

    /// Whether declarations in braces come next.
    fn at_nested(&mut self) -> R<bool> {
        let nested = self.at_block()?;
        if nested && self.plain {
            return self.err("Nested declarations aren't allowed in plain CSS.");
        }
        Ok(nested)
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

    /// Tokens as written, but with one space for several, one newline for
    /// several, and escapes as Dart Sass writes them.
    pub(super) fn raw_value(&mut self, of: Raw) -> R<Vec<u32>> {
        let mut parts = self.vec();
        let mut from = self.at;
        let mut brackets: Vec<u8> = Vec::new();
        // Whether only spaces came since a newline, which stay.
        let mut indents = false;
        loop {
            let c = self.peek();
            if matches!(c, b' ' | b'\t') {
                if !indents && is_space(self.peek_at(1)) {
                    self.part(&mut parts, from, self.at);
                    from = self.at + 1;
                }
                self.at += 1;
                continue;
            }
            if matches!(c, b'\n' | b'\r' | 0x0c) {
                if self.indent.line && brackets.is_empty() {
                    break;
                }
                let again = self.at > 0 && matches!(self.s[self.at - 1], b'\n' | b'\r' | 0x0c);
                if again || c != b'\n' {
                    self.part(&mut parts, from, self.at);
                    from = self.at + 1;
                    if !again {
                        self.word(&mut parts, "\n");
                    }
                }
                self.at += 1;
                indents = true;
                continue;
            }
            indents = false;
            match c {
                0 if self.at >= self.s.len() => break,
                b';' if brackets.is_empty() && matches!(of, Raw::Property | Raw::AtRule | Raw::Filter) => break,
                b':' if brackets.is_empty() && of == Raw::BeforeColon => break,
                b'{' if of == Raw::AtRule => break,
                b'(' | b'[' | b'{' => {
                    brackets.push(match c {
                        b'(' => b')',
                        b'[' => b']',
                        _ => b'}',
                    });
                    self.at += 1;
                }
                b')' | b']' | b'}' => {
                    let Some(closing) = brackets.pop() else { break };
                    self.expect(closing)?;
                }
                b'#' if self.peek_at(1) == b'{' => {
                    while self.peek() == b'#' && self.peek_at(1) == b'{' {
                        self.part(&mut parts, from, self.at);
                        let e = self.interpolation()?;
                        parts.push(e);
                        from = self.at;
                        self.skip_name()?;
                    }
                }
                b'"' | b'\'' => {
                    self.part(&mut parts, from, self.at);
                    self.raw_string(&mut parts)?;
                    from = self.at;
                }
                b'/' if self.peek_at(1) == b'*' => self.comment()?,
                b'/' if self.peek_at(1) == b'/' && of != Raw::Property => {
                    self.part(&mut parts, from, self.at);
                    self.comment()?;
                    from = self.at;
                }
                _ if self.starts_ident() => {
                    let start = self.at;
                    let name = self.ident()?;
                    let written = &self.src[start..self.at];
                    if self.peek() == b'(' && matches!(name, "url" | "url-prefix") {
                        self.part(&mut parts, from, start);
                        from = if self.url_contents(written, &mut parts)? { self.at } else { start };
                    } else if matches!(of, Raw::Filter | Raw::Condition) && name != written {
                        self.part(&mut parts, from, start);
                        parts.push(self.v.intern(name));
                        from = self.at;
                    }
                }
                _ => self.at += 1,
            }
        }
        if let Some(&closing) = brackets.last() {
            self.expect(closing)?;
        }
        self.part(&mut parts, from, self.at);
        Ok(parts)
    }

    /// After a variable's name.
    fn variable(&mut self, sym: u32, ns: u32) -> R<Stmt> {
        self.ws_all()?;
        self.expect(b':')?;
        self.ws_all()?;
        let value = self.expression()?;
        let (mut default, mut global) = (false, false);
        self.ws()?;
        while self.peek() == b'!' {
            let flag = self.at;
            self.at += 1;
            let name = self.ident()?;
            if name == "default" && default || name == "global" && global && ns == NONE {
                let text = if default && name == "default" {
                    "!default should only be written once for each variable.\nThis will be an error in Dart Sass 2.0.0."
                } else {
                    "!global should only be written once for each variable.\nThis will be an error in Dart Sass 2.0.0."
                };
                self.notice(Deprecation::DuplicateVarFlags, flag, self.at, What::Text(text));
            }
            match name {
                "default" => default = true,
                "global" if ns != NONE => {
                    return self.err_from("!global isn't allowed for variables in other modules.", flag);
                }
                "global" => global = true,
                _ => return self.err_from("Invalid flag name.", flag),
            }
            self.ws()?;
        }
        self.end_of("variable declaration")?;
        if ns != NONE {
            if self.namespace(ns).flatten().is_some_and(|m| builtin_variable(m, self.v.text(sym)).is_some()) {
                return Ok(Stmt::SetBuiltIn(value, default));
            }
            let r = self.ns_ref(ns, sym);
            return Ok(Stmt::SetNs(r, value, default));
        }
        self.assign(sym, value, default, global)
    }

    /// Assigns to a variable without a namespace.
    fn assign(&mut self, sym: u32, value: u32, default: bool, global: bool) -> R<Stmt> {
        let module = self.module;
        if global || self.at_top() {
            let g = self.vars.slot(module, Member::Var, sym);
            if self.in_block && self.state(sym).is_none() {
                self.waiting.push(Waiting { what: Name::Global, sym, slots: Vec::new(), all: Vec::new() });
            }
            if let Some(at) = self.frame.locals.iter().rposition(|l| l.sym == sym) {
                if self.state(sym).is_none() {
                    if at < self.frame.outside {
                        return self.vars.must_remember(module, sym);
                    }
                    self.frame.passed.push(sym);
                    self.check_hidden(sym)?;
                }
            }
            if global && !self.deep_globals.iter().any(|g| g.0 == sym) {
                self.deep_globals.push((sym, Span(0, 0)));
            }
            if self.at_top() && default && module != 0 {
                self.vars.allow_config(self.module, sym);
            }
            let state = self.state(sym);
            if default {
                // It looks at the variable in sight, which may be a local one.
                self.note_read(sym);
            }
            let sight = if default && (state.is_some() || self.in_block || self.local(sym).is_some()) {
                self.sight(sym)
            } else {
                NONE
            };
            if global && self.v.tell {
                self.add_hidden(Stmt::NewGlobal(g, sight, self.at_top()));
            }
            if !default {
                self.after.extend(state.map(|state| Stmt::Remember(state, true)));
                return Ok(Stmt::SetGlobal(g, value));
            }
            if sight == NONE || self.at_top() {
                if let Some(state) = state {
                    self.add_hidden(Stmt::RememberDefault(state, g));
                }
                return Ok(Stmt::DefaultGlobal(g, value, self.at_top()));
            }
            return Ok(self.set_sight(SetSight { sight, own: g, value, default, flow: false, global: true }));
        }
        let scope = self.frame.scope;
        let mut own = None;
        if let Some(l) = self.local(sym) {
            let (slot, global, declared_in) = (l.slot, l.global, l.scope);
            if self.state(sym).is_none() {
                if global == NONE {
                    return Ok(if default { Stmt::DefaultLocal(slot, value) } else { Stmt::SetLocal(slot, value) });
                }
                if scope == declared_in
                    && !self.frame.forwarding
                    && !self.in_block
                    && self.frame.locals.iter().filter(|l| l.sym == sym).count() == 1
                {
                    self.note_read(sym);
                    return Ok(self.set_maybe(slot, global, value, default));
                }
            }
            own = (scope == declared_in).then_some(slot);
        }
        // An earlier round's value may have been read further up in this loop.
        if let Some(l) = self.frame.loops.last_mut().filter(|_| own.is_none()) {
            let read = self.frame.reads[l.reads..].iter().any(|&r| r == sym || r == ANY);
            if l.scope == scope && read && !l.carried.contains(&sym) {
                l.carried.push(sym);
            }
        }
        self.note_read(sym);
        if self.state(sym).is_none() && self.local(sym).is_none() && !self.frame.forwarding && !self.in_block {
            if !default && !self.flow_only {
                let slot = self.declare(sym, NONE);
                return Ok(Stmt::SetLocal(slot, value));
            }
            let (slot, global) = self.declare_maybe(sym);
            return Ok(self.set_maybe(slot, global, value, default));
        }
        let own = own.unwrap_or_else(|| self.declare_maybe(sym).0);
        let (sight, flow) = (self.sight(sym), self.flow_only);
        Ok(self.set_sight(SetSight { sight, own, value, default, flow, global: false }))
    }

    fn set_sight(&mut self, set: SetSight) -> Stmt {
        self.ast.set_sights.push(set);
        Stmt::SetSight(self.ast.set_sights.len() as u32 - 1)
    }

    /// The variables that a name may mean here, as an index into `sights`.
    pub(super) fn sight(&mut self, sym: u32) -> u32 {
        let mut slots = self.vec();
        let mut sure = false;
        for l in self.frame.locals.iter().rev().filter(|l| l.sym == sym) {
            slots.push(l.slot);
            if l.global == NONE {
                sure = true;
                break;
            }
        }
        let state = self.state(sym);
        let global = if sure && state.is_none() { NONE } else { self.vars.slot(self.module, Member::Var, sym) };
        let id = self.ast.sights.len() as u32;
        if self.in_block && !sure {
            self.waiting.push(Waiting { what: Name::Variable(id), sym, slots: slots.clone(), all: Vec::new() });
        }
        let slots = self.tpl_of(slots);
        self.ast.sights.push(Sight { slots: slots.start, len: slots.len, global, state: state.unwrap_or(NONE) });
        id
    }

    fn set_maybe(&mut self, slot: u32, global: u32, value: u32, default: bool) -> Stmt {
        let flow = self.flow_only;
        self.ast.maybes.push(SetMaybe { slot, global, value, default, flow });
        Stmt::SetMaybe(self.ast.maybes.len() as u32 - 1)
    }

    // ---- at-rules -------------------------------------------------------

    fn at_rule(&mut self) -> R<()> {
        let rule = self.at;
        self.at += 1;
        let start = self.at;
        let mut name = "";
        if self.peek() != b'#' || self.in_function() || self.in_declaration {
            name = self.ident()?;
        }
        if self.peek() == b'#' && self.peek_at(1) == b'{' {
            if self.in_function() || self.in_declaration {
                return self.disallowed(rule);
            }
            self.seen_non_use = true;
            self.at = start;
            let mut parts = self.vec();
            self.word(&mut parts, "@");
            let rest = self.interp_ident(false)?;
            parts.extend_from_slice(self.ast.parts(rest));
            let name = self.tpl_of(parts);
            self.ws()?;
            return self.unknown_at_rule(name, rule);
        }
        if self.plain && self.css_at_rule(name, rule)? {
            return Ok(());
        }
        if self.kind == In::Function
            && !matches!(name, "return" | "if" | "else" | "each" | "for" | "while" | "warn" | "error" | "debug")
        {
            return self.disallowed(rule);
        }
        if !matches!(name, "use" | "forward" | "charset") {
            self.seen_non_use = true;
        }
        if matches!(name, "use" | "forward") && !self.at_file_top() {
            return self.disallowed(rule);
        }
        if self.in_declaration
            && !matches!(
                name,
                "if" | "else" | "each" | "for" | "while" | "warn" | "error" | "debug" | "include" | "content"
            )
        {
            return self.disallowed(rule);
        }
        // After these, the rest may start on another line.
        if matches!(
            name,
            "include"
                | "if"
                | "each"
                | "for"
                | "while"
                | "return"
                | "warn"
                | "error"
                | "debug"
                | "mixin"
                | "function"
                | "extend"
                | "use"
                | "forward"
        ) {
            self.ws_all()?;
        } else {
            self.ws()?;
        }
        let stmt = match name {
            "include" => self.include(rule)?,
            "if" => self.if_rule()?,
            "each" => self.each()?,
            "for" => self.for_rule()?,
            "while" => {
                let (cond, _, body) = self.loop_scope(&[], true)?;
                Stmt::While(cond, body)
            }
            "return" => {
                if self.kind != In::Function {
                    return self.disallowed(rule);
                }
                let e = self.expression()?;
                self.end_of("@return rule")?;
                Stmt::Return(e)
            }
            "warn" | "error" | "debug" => {
                let e = self.expression()?;
                self.ws()?;
                let span = self.span(rule, self.at);
                self.end_of(&format!("@{name} rule"))?;
                let stmt = match name {
                    "warn" => Stmt::Warn(e),
                    "error" => Stmt::Error(e),
                    _ => Stmt::Debug(e),
                };
                if self.indent.on {
                    self.add_at(stmt, span);
                    return Ok(());
                }
                stmt
            }
            "mixin" => self.define(true, rule)?,
            "function" if !self.s[self.at..].starts_with(b"--") => self.define(false, rule)?,
            "content" => {
                if self.kind != In::Mixin {
                    let end = start + name.len();
                    return self.err_at("@content is only allowed within mixin declarations.", rule, end);
                }
                self.has_content = true;
                let args = if self.peek() == b'(' { self.arguments(Taker::Mixin)? } else { NO_ARGS };
                self.ws()?;
                let end = self.at;
                self.end_of("@content rule")?;
                let call = Call { span: self.span(rule, end), ..self.call_to(0, 0, 0, args) };
                Stmt::Content(self.push_call(call))
            }
            "media" => {
                let query = self.media_condition()?;
                let (body, span) = self.block_with_span(None)?;
                Stmt::Media(query, body, span)
            }
            "extend" => {
                if !self.extends {
                    return self.err_from("@extend may only be used within style rules.", rule);
                }
                let text = self.raw_target()?;
                let optional = self.peek() == b'!';
                if optional {
                    self.at += 1;
                    self.expect_word("optional")?;
                }
                self.end_of("@extend rule")?;
                Stmt::Extend(text, optional)
            }
            "import" => return self.import_rule(rule),
            "use" | "forward" => {
                self.uses_modules()?;
                if name == "use" { self.use_rule(rule)? } else { self.forward_rule(rule)? }
            }
            "at-root" => {
                if self.peek() == b'(' {
                    let query = self.at_root_query()?;
                    Stmt::AtRootQuery(query, self.block(false)?)
                } else {
                    let start = self.at;
                    let bare = self.peek() == b'{' || self.indent.on && self.at_line_end();
                    let sel = if bare { NO_TPL } else { self.raw_selector()? };
                    if sel.len == 0 && !bare {
                        return self.no_selector();
                    }
                    let end = self.at;
                    let (body, span) = self.block_with_span((sel.len > 0).then_some(true))?;
                    if !bare {
                        self.warn_if_empty(start, end);
                    }
                    Stmt::AtRoot(sel, body, span)
                }
            }
            "supports" => {
                let cond = self.supports_condition()?;
                let (body, span) = self.block_with_span(None)?;
                Stmt::Supports(cond, body, span)
            }
            "else" => return self.disallowed(rule),
            "charset" if self.at_file_top() => {
                if !matches!(self.peek(), b'"' | b'\'') {
                    return self.err("Expected string.");
                }
                let mut parts = self.vec();
                self.raw_string(&mut parts)?;
                self.tpl_of(parts);
                self.ws()?;
                if self.indent.on {
                    return Ok(());
                }
                return self.end_statement();
            }
            _ => {
                if name == "-moz-document" {
                    let text = self.v.intern("@-moz-document");
                    return self.document(rule, text);
                }
                let text = self.v.intern(&format!("@{name}"));
                let name = self.tpl(&[text]);
                return self.unknown_at_rule(name, rule);
            }
        };
        self.add(stmt, rule);
        Ok(())
    }

    /// The rest of an at-rule that means nothing to Sass. The name is with its
    /// `@`.
    pub(super) fn unknown_at_rule(&mut self, name: Tpl, rule: usize) -> R<()> {
        let plain = self.ast.parts(name);
        let css_function =
            self.in_css_function || plain.len() == 1 && self.v.text(plain[0]).eq_ignore_ascii_case("@function");
        let value = if self.peek() == b'!' { NO_TPL } else { self.raw_at_rule()? };
        let ends = |c| matches!(c, b'!' | b';' | b'{' | b'}');
        if value.len == 0
            && if self.indent.on {
                !self.at_line_end() && self.peek() != b'!'
            } else {
                self.at < self.s.len() && !ends(self.peek())
            }
        {
            return self.err("Expected token.");
        }
        let (mut body, mut span) = (None, self.span(rule, self.at));
        if self.at_block()? {
            let was = std::mem::replace(&mut self.in_css_function, css_function);
            let (block, inside) = self.block_with_span(Some(false))?;
            self.in_css_function = was;
            (body, span) = (Some(block), inside);
        } else {
            self.end_statement()?;
        }
        self.ast.at_rules.push(AtRule { name, value, body, span });
        self.add(Stmt::At(self.ast.at_rules.len() as u32 - 1), rule);
        Ok(())
    }

    /// The rest of a `@-moz-document`, the only at-rule whose value Dart Sass
    /// reads as what it is.
    fn document(&mut self, rule: usize, name: u32) -> R<()> {
        let mut parts = self.vec();
        let mut warns = false;
        loop {
            if self.peek() == b'#' {
                self.at += 1;
                if self.peek() != b'{' {
                    return self.err("expected \"{\".");
                }
                self.at -= 1;
                let e = self.interpolation()?;
                parts.push(e);
                warns = true;
            } else {
                let start = self.at;
                let function = self.ident()?;
                match function {
                    "url" | "url-prefix" | "domain" => {
                        let first = parts.len();
                        if !self.url_contents(function, &mut parts)? {
                            self.expect(b'(')?;
                            self.ws()?;
                            parts.push(self.v.intern(function));
                            self.word(&mut parts, "(");
                            self.string_as_written(&mut parts)?;
                        }
                        let empty = |parts: &[u32]| {
                            let text: Vec<_> =
                                parts.iter().map(|&p| if p & EXPR == 0 { self.v.text(p) } else { "$" }).collect();
                            matches!(text.concat().as_str(), "url-prefix()" | "url-prefix('')" | "url-prefix(\"\")")
                        };
                        warns |= !empty(&parts[first..]);
                    }
                    "regexp" => {
                        self.word(&mut parts, "regexp(");
                        self.expect(b'(')?;
                        self.string_as_written(&mut parts)?;
                        warns = true;
                    }
                    _ => return self.err_from("Invalid function name.", start),
                }
            }
            self.ws()?;
            if self.peek() != b',' {
                break;
            }
            let from = self.at;
            self.at += 1;
            self.ws()?;
            self.part(&mut parts, from, self.at);
        }
        let name = self.tpl(&[name]);
        let value = self.tpl_of(parts);
        let (body, span) = self.block_with_span(Some(false))?;
        if warns {
            let text = "@-moz-document is deprecated and support will be removed in Dart Sass 2.0.0.\n\nFor details, see https://sass-lang.com/d/moz-document.";
            self.notice(Deprecation::MozDocument, rule, self.at, What::Text(text));
        }
        self.ast.at_rules.push(AtRule { name, value, body: Some(body), span });
        self.add(Stmt::At(self.ast.at_rules.len() as u32 - 1), rule);
        Ok(())
    }

    /// The string that must come here, and the parenthesis after it.
    fn string_as_written(&mut self, parts: &mut Vec<u32>) -> R<()> {
        if !matches!(self.peek(), b'"' | b'\'') {
            return self.err("Expected string.");
        }
        self.raw_string(parts)?;
        self.expect(b')')?;
        self.word(parts, ")");
        Ok(())
    }

    /// Fails on an at-rule and what follows it.
    fn disallowed<T>(&mut self, start: usize) -> R<T> {
        self.ws()?;
        self.raw_at_rule()?;
        self.err_from("This at-rule is not allowed here.", start)
    }

    /// The rest of the `@include` at `start`.
    pub(super) fn include(&mut self, start: usize) -> R<Stmt> {
        let at = self.at;
        let name = self.ident()?;
        if self.peek() != b'.' {
            self.not_dashed(name, at)?;
        }
        let (mut ns, mut sym) = (NONE, self.v.symbol(name));
        if self.peek() == b'.' {
            self.at += 1;
            let at = self.at;
            let member = self.ident()?;
            self.public(member, at)?;
            ns = self.v.intern_static(name);
            sym = self.v.symbol(member);
        }
        self.ws()?;
        let args = if self.peek() == b'(' { self.arguments(Taker::Mixin)? } else { NO_ARGS };
        let mut end = self.at;
        self.ws()?;
        let mut params = None;
        if self.scan_word("using") {
            self.ws_all()?;
            params = Some(());
        }
        let mut content = NONE;
        if params.is_some() || self.at_block()? {
            end = start + self.src[start..end].trim_end().len();
            // The block runs in this frame, so its slots come from it too.
            let here = self.span(self.at, self.at);
            let mut decl = Callable {
                name: 0,
                params_span: here,
                span: here,
                params: 0,
                params_len: 0,
                rest: false,
                body: Block { start: 0, len: 0 },
                slots: 0,
                states: 0,
                env: self.env,
                has_content: false,
                taken: false,
                outer: NONE,
            };
            let mut first = 0;
            let outside = std::mem::replace(&mut self.frame.outside, self.frame.locals.len());
            let states = std::mem::take(&mut self.frame.states);
            let in_declaration = std::mem::take(&mut self.in_declaration);
            let in_content = std::mem::replace(&mut self.in_content, true);
            let in_mixin = std::mem::take(&mut self.frame.in_mixin);
            let body = self.declaring(true, |p| {
                p.scoped(false, |p| {
                    decl.states = p.forget_all();
                    first = p.next_slot();
                    let before = p.frame.locals.len();
                    if params.is_some() {
                        p.parameters(&mut decl)?;
                        p.ws()?;
                    }
                    p.remember_params(before);
                    p.braces()
                })
            })?;
            self.frame.outside = outside;
            self.frame.states = states;
            self.in_declaration = in_declaration;
            self.in_content = in_content;
            self.frame.in_mixin = in_mixin;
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
        let call = Call { content, span: self.span(start, end), ..self.call_to(sym, sym, slot, args) };
        let call = if ns == NONE { call } else { Call { whose: Whose::Namespace, ..call } };
        let call = self.push_call(call);
        if ns == NONE {
            self.may_be_local(call, Member::Mixin, sym);
        }
        Ok(Stmt::Include(call))
    }

    fn not_dashed(&self, name: &str, start: usize) -> R<()> {
        if name.starts_with("--") {
            return self.err_from(
                "Sass @mixin names beginning with -- are forbidden for forward-compatibility with plain CSS \
                 mixins.\n\nFor details, see https://sass-lang.com/d/css-function-mixin",
                start,
            );
        }
        Ok(())
    }

    fn if_rule(&mut self) -> R<Stmt> {
        let depth = self.depth_of_line();
        let mut clauses = Vec::new();
        let cond = self.expression()?;
        let body = self.block(true)?;
        clauses.extend([cond, body.start, body.len]);
        while self.indent.on && self.else_at(depth)? {
            self.ws()?;
            let mut cond = NONE;
            if self.scan_word("if") {
                self.ws_all()?;
                cond = self.expression()?;
            }
            let body = self.block(true)?;
            clauses.extend([cond, body.start, body.len]);
            if cond == NONE {
                break;
            }
        }
        while !self.indent.on {
            let back = self.at;
            self.ws()?;
            let rule = self.at;
            self.at += usize::from(self.peek() == b'@');
            if self.at == rule || !self.scan_exact("else") {
                if self.at == rule || !self.scan_exact("elseif") {
                    self.at = back;
                    break;
                }
                let text = "@elseif is deprecated and will not be supported in future Sass versions.\n\nRecommendation: \
                            @else if";
                self.notice(Deprecation::Elseif, rule, self.at, What::Text(text));
                self.at -= 2;
            }
            self.ws()?;
            let mut cond = NONE;
            if self.scan_word("if") {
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
            self.ws_all()?;
            self.expect(b'$')?;
            let name = self.ident()?;
            syms.push(self.v.symbol(name));
            self.ws_all()?;
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
        }
        self.expect_word("in")?;
        self.ws_all()?;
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
        self.ws_all()?;
        self.expect_word("from")?;
        self.ws_all()?;
        if self.scan_word("through") || self.scan_word("to") {
            return self.err("Expected expression.");
        }
        let from = self.with_line(false, |p| p.expression_in(Within::For))?;
        self.ws_all()?;
        let inclusive = self.scan_word("through");
        if !inclusive && !self.scan_word("to") {
            return self.err("Expected \"to\" or \"through\".");
        }
        self.ws_all()?;
        let to = self.expression()?;
        self.ws()?;
        let (_, slots, body) = self.loop_scope(&[sym], false)?;
        self.ast.fors.push(For { slot: slots[0], from, to, inclusive, body });
        Ok(Stmt::For(self.ast.fors.len() as u32 - 1))
    }

    /// `($a, $b: 1, $rest...)`, declaring each parameter in this scope.
    fn parameters(&mut self, decl: &mut Callable) -> R<()> {
        self.with_line(false, |p| p.parameters_in_parens(decl))
    }

    fn parameters_in_parens(&mut self, decl: &mut Callable) -> R<()> {
        let start = self.at;
        self.expect(b'(')?;
        let mut params: Vec<Param> = Vec::new();
        let mut spans: Vec<Span> = Vec::new();
        loop {
            self.ws()?;
            if self.peek() != b'$' {
                break;
            }
            let param = self.at;
            self.at += 1;
            let name = self.ident()?;
            let sym = self.v.symbol(name);
            self.ws()?;
            let mut default = NONE;
            if self.peek() == b':' {
                self.at += 1;
                self.ws()?;
                default = self.space_expression()?;
                self.ws()?;
            } else if self.peek() == b'.' {
                for _ in 0..3 {
                    self.expect(b'.')?;
                }
                decl.rest = true;
                self.ws()?;
                if self.peek() == b',' {
                    self.at += 1;
                    self.ws()?;
                }
            }
            let span = self.span(param, self.at);
            if let Some(i) = params.iter().position(|p| p.sym == sym) {
                let second = vec![(Place::Source(span), "second".to_owned())];
                return error_at("Duplicate parameter.", Marks::with(spans[i], "first", second));
            }
            self.declare(sym, NONE);
            if decl.rest {
                break;
            }
            params.push(Param { sym, default });
            spans.push(span);
            if self.peek() != b',' {
                break;
            }
            self.at += 1;
        }
        self.expect(b')')?;
        decl.params_span = self.span(start, self.at);
        decl.params = self.ast.params.len() as u32;
        decl.params_len = params.len() as u32;
        self.ast.params.extend(params);
        Ok(())
    }

    /// The signature of a function of the host.
    pub fn signature(mut self) -> R<Callable> {
        let start = self.at;
        let name = self.ident()?;
        let sym = self.v.symbol(name);
        let mut decl = self.callable(sym);
        let known = self.ast.exprs.len();
        self.parameters(&mut decl)?;
        if self.at < self.s.len() {
            return self.err("expected no more input.");
        }
        let variable = |e: &Expr| matches!(e, Expr::Local(_) | Expr::Maybe(..) | Expr::Global(_) | Expr::Sight(_));
        if self.ast.exprs[known..].iter().any(variable) {
            // Dart Sass looks for it where the call is.
            return self.todo("a default with a variable in a signature of the host");
        }
        decl.span = self.span(start, self.at);
        decl.slots = self.frame.max;
        self.v.name_callable(sym);
        Ok(decl)
    }

    /// A callable of which only the name is known.
    fn callable(&self, name: u32) -> Callable {
        let here = self.span(self.at, self.at);
        Callable {
            name,
            params_span: here,
            span: here,
            params: 0,
            params_len: 0,
            rest: false,
            body: Block { start: 0, len: 0 },
            slots: 0,
            states: 0,
            env: self.env,
            has_content: false,
            taken: false,
            outer: NONE,
        }
    }

    /// The rest of the `@mixin` or `@function` at `start`.
    pub(super) fn define(&mut self, mixin: bool, start: usize) -> R<Stmt> {
        let at = self.at;
        let name = self.ident()?;
        if mixin {
            self.not_dashed(name, at)?;
        } else {
            let lower = name.to_ascii_lowercase();
            if lower == "type" {
                return self.err_from("This name is reserved for the plain-CSS function.", at);
            }
            if matches!(name, "expression" | "url" | "and" | "or" | "not") || unvendor(name) == "element" {
                return self.err_from("Invalid function name.", at);
            }
            if matches!(&*lower, "expression" | "url") || unvendor(&lower) == "element" {
                let text = "Custom functions with this name are deprecated and will be removed in a future\nrelease. \
                            Please choose a different name.\nMore info: https://sass-lang.com/d/function-name";
                self.notice(Deprecation::FunctionName, at, self.at, What::Text(text));
            }
        }
        if !mixin && is_calc_name(name) {
            self.ast.own_calculation = true;
        }
        let sym = self.v.symbol(name);
        if mixin {
            self.ws()?
        } else {
            self.ws_all()?
        }
        let mut decl = self.callable(sym);
        let in_mixin = self.kind == In::Mixin || self.in_content;
        let in_block = self.depth > 0;
        let in_control = std::mem::take(&mut self.in_control);
        self.in_block = in_block && !in_mixin && !in_control;
        let outer = std::mem::take(&mut self.frame);
        let outer_kind = std::mem::replace(&mut self.kind, if mixin { In::Mixin } else { In::Function });
        self.has_content = false;
        let parse = |p: &mut Self| {
            if p.peek() == b'(' {
                p.parameters(&mut decl)?;
            } else if !mixin {
                return p.err("expected \"(\".");
            }
            if in_mixin || in_control {
                let what = if mixin { "mixin" } else { "function" };
                let message = match (in_mixin, mixin) {
                    (true, _) => format!("Mixins may not contain {what} declarations."),
                    (_, true) => "Mixins may not be declared in control directives.".to_owned(),
                    _ => "Functions may not be declared in control directives.".to_owned(),
                };
                return p.err_from(&message, start);
            }
            p.forget_all();
            p.remember_params(0);
            p.ws()?;
            p.frame.in_mixin = mixin;
            p.braces()
        };
        let body = if mixin { self.declaring(true, |p| p.scoped(false, parse)) } else { self.scoped(false, parse) };
        decl.has_content = self.has_content;
        decl.span = self.span(start, self.at);
        (self.kind, self.in_control, self.in_block) = (outer_kind, in_control, false);
        decl.slots = std::mem::replace(&mut self.frame, outer).max;
        decl.body = body?;
        self.v.name_callable(decl.name);
        self.ast.callables.push(decl);
        let id = self.ast.callables.len() as u32 - 1;
        let module = self.module;
        let member = if mixin { Member::Mixin } else { Member::Function };
        let state = self.callable_state(member, sym);
        if in_block {
            self.frame.unshared = true;
            let scope = self.frame.scope;
            let same = |c: &&LocalCallable| (c.member, c.sym, c.scope) == (member, sym, scope);
            let slot = self.frame.callables.iter().find(same).map(|c| c.slot);
            let slot = slot.unwrap_or_else(|| self.new_slot());
            self.frame.callables.push(LocalCallable { member, sym, slot, env: self.env, scope });
            self.after.extend(state.map(|state| Stmt::Forget(state, NONE)));
        }
        if let Some(state) = state {
            let (slots, global) = (self.slots_of(member, sym), self.vars.slot(module, member, sym));
            let chain = self.push_chain(&slots, global, state);
            self.after.push(Stmt::LookUp(member, chain));
        }
        if in_block {
            let slot = self.frame.callables.last().unwrap().slot;
            return Ok(Stmt::DefineLocal(slot, id));
        }
        Ok(if mixin {
            Stmt::DefineMixin(self.vars.slot(module, Member::Mixin, sym), id)
        } else {
            Stmt::DefineFunction(self.vars.slot(module, Member::Function, sym), id)
        })
    }

    fn import_rule(&mut self, rule: usize) -> R<()> {
        loop {
            self.ws()?;
            let start = self.at;
            let stmt = self.import(rule)?;
            self.add(stmt, start);
            if self.peek() != b',' {
                return self.end_of("@import rule");
            }
            self.at += 1;
        }
    }

    /// One URL of the `@import` at `rule` with what follows it: plain CSS, or a
    /// Sass file.
    fn import(&mut self, rule: usize) -> R<Stmt> {
        let start = self.at;
        let mut parts = self.vec();
        let mut file = None;
        let url = self.bare_url();
        let bare = url.is_some();
        if let Some(url) = url {
            if is_css_url(url) {
                let text = V::Str(true, self.v.intern_static(url));
                parts.push(self.v.intern(&self.v.show(text)));
            } else {
                file = Some(self.v.intern_static(url));
            }
        } else if self.letter_at(0, "u") {
            let url = self.url()?;
            parts.push(url);
        } else {
            let url = self.static_string()?;
            file = Some(url).filter(|&url| !is_css_url(self.v.text(url)));
            self.part(&mut parts, start, self.at);
        }
        let end = self.at;
        self.ws()?;
        let modified = !bare && self.import_modifiers(&mut parts)?;
        let text = self.tpl_of(parts);
        match file {
            Some(url) if !modified => {
                let url = self.normal_url(url, self.span(start, end))?;
                let text = "Sass @import rules are deprecated and will be removed in Dart Sass 3.0.0.\n\nMore info \
                            and automated migrator: https://sass-lang.com/d/import";
                self.notice(Deprecation::Import, start, end, What::Text(text));
                if self.in_control || self.kind != In::File {
                    return self.disallowed(rule);
                }
                Ok(if self.depth > 0 { self.inline(url) } else { Stmt::Import(url) })
            }
            _ => Ok(Stmt::CssImport(text, self.span(start, self.at))),
        }
    }

    /// Parses the file that an `@import` in this block names.
    fn inline(&mut self, url: u32) -> Stmt {
        let mut file = Inline {
            path: NONE,
            body: Block { start: 0, len: 0 },
            failed: None,
            notices: Vec::new(),
            own: None,
            visible: NO_TPL,
            here: NO_TPL,
            callables_here: NO_TPL,
            before: NONE,
            again: self.shares_forwards == Some(self.frame.scope),
        };
        if let Err(e) = self.inline_file(url, &mut file) {
            file.failed = Some(e);
        }
        self.ast.inlines.push(file);
        Stmt::Inline(self.ast.inlines.len() as u32 - 1)
    }

    fn inline_file(&mut self, url: u32, file: &mut Inline) -> R<()> {
        let here = *self.open.last().unwrap();
        let path = self.files.find(self.v, here, url, true)?;
        file.path = path;
        if self.open.contains(&path) {
            // The program stops there.
            return Ok(());
        }
        if self.files.mentions(self.v, path, b"@forward") {
            let mut syms: Vec<u32> = self.frame.locals.iter().map(|l| l.sym).collect();
            syms.sort_unstable();
            syms.dedup();
            let mut visible = Vec::new();
            for sym in syms {
                self.note_read(sym);
                visible.extend([sym, self.sight(sym)]);
            }
            file.visible = self.tpl(&visible);
        }
        (file.body, file.notices, file.own) = self.other_file(path).map_err(|mut e| {
            if e.unsupported {
                e.message = format!("{}: {}", self.v.text(path), e.message);
            }
            e
        })?;
        if file.own.is_some_and(|own| own.forwards) {
            self.block_forwards(file)?;
        }
        Ok(())
    }

    /// Names in the rest of this block may be those that the file forwards.
    fn block_forwards(&mut self, file: &mut Inline) -> R<()> {
        let scope = self.frame.scope;
        self.frame.forwarding = true;
        if self.frame.before_forwards.is_none() {
            self.frame.next = self.frame.max;
            let slot = self.new_slot();
            self.frame.clears.last_mut().unwrap().push(Stmt::Clear(slot));
            self.frame.before_forwards = Some(slot);
        }
        file.before = self.frame.before_forwards.unwrap();
        let mut here = Vec::new();
        for i in 0..self.frame.locals.len() {
            let l = &self.frame.locals[i];
            if l.scope == scope {
                here.extend([l.sym, l.slot]);
                self.frame.locals[i].global = self.vars.slot(self.module, Member::Var, l.sym);
            }
        }
        file.here = self.tpl(&here);
        let callables = self.frame.callables.iter().filter(|c| c.scope == scope);
        let callables: Vec<u32> = callables.flat_map(|c| [c.name(), c.slot]).collect();
        file.callables_here = self.tpl(&callables);
        Ok(())
    }

    /// A quoted string whose text is used as it is, even `#{`.
    fn static_string(&mut self) -> R<u32> {
        let quote = self.peek();
        if self.at >= self.s.len() {
            return self.err("expected more input.");
        }
        if !matches!(quote, b'"' | b'\'') {
            return self.err("Expected string.");
        }
        let mut start = self.at + 1;
        let mut decoded = String::new();
        self.at = start;
        while self.peek() != quote {
            match self.peek() {
                b'\\' => {
                    decoded.push_str(&self.src[start..self.at]);
                    self.at = unescape_in_string(self.src, self.at, &mut decoded);
                    start = self.at;
                }
                b'\n' | b'\r' | 0x0c => return self.unclosed(quote),
                0 if self.at >= self.s.len() => return self.unclosed(quote),
                _ => self.at += 1,
            }
        }
        self.at += 1;
        let last = &self.src[start..self.at - 1];
        if decoded.is_empty() {
            return Ok(self.v.intern_static(last));
        }
        Ok(self.v.intern(&(decoded + last)))
    }

    /// Reads the URL of a module.
    fn module_url(&mut self) -> R<u32> {
        let start = self.at;
        let url = self.static_string()?;
        self.normal_url(url, self.span(start, self.at))
    }

    /// The usual form of the URL that is there.
    fn normal_url(&mut self, url: u32, at: Span) -> R<u32> {
        match url::normal(self.v.text(url)) {
            Ok(url) => Ok(self.v.intern(&url)),
            Err(wrong) => error_at(format!("Invalid URL: {wrong}"), Marks::at(at)),
        }
    }

    fn use_rule(&mut self, rule: usize) -> R<Stmt> {
        let url = self.module_url()?;
        let text = self.v.text(url);
        let last = url::last_part(text);
        let default = default_namespace(&last);
        let mut name = self.v.intern(default.unwrap_or_default());
        let mut named = false;
        self.ws()?;
        if self.scan_word("as") {
            self.ws_all()?;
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
        if let (Err(base), false) = (default, named) {
            let message = format!(
                "The default namespace \"{base}\" is not a valid Sass identifier.\n\nRecommendation: add an \"as\" \
                 clause to define an explicit namespace."
            );
            return self.err_from(&message, rule);
        }
        let (with, with_len) = self.with_clause(false)?;
        if self.seen_non_use {
            return self.err_from("@use rules must be written before any other rules.", rule);
        }
        let whole = self.span(rule, self.at);
        self.end_of("@use rule")?;
        let builtin = match text.strip_prefix("sass:") {
            Some(module) => match builtin_module(module) {
                Some(m) if with_len == 0 => Some(m),
                Some(_) => return error_at("Built-in modules can't be configured.", Marks::at(whole)),
                // Like any other file that does not exist.
                None => None,
            },
            None => None,
        };
        if let Some(own) = &mut self.own {
            own.user |= builtin.is_none() || name == NONE;
        }
        if name != NONE {
            if let Some(other) = self.namespaces.iter().find(|n| n.0 == name) {
                let message = format!("There's already a module with namespace \"{}\".", self.v.text(name));
                let others = vec![(Place::Source(other.2), "original @use".to_owned())];
                return error_at(message, Marks::with(whole, "new @use", others));
            }
            self.namespaces.push((name, builtin, whole));
        }
        let (names, names_len) = (0, 0);
        self.ast.uses.push(Use { url, name, with, with_len, names, names_len, show: false, hide: false });
        Ok(Stmt::Use(self.ast.uses.len() as u32 - 1))
    }

    fn with_clause(&mut self, allow_default: bool) -> R<(u32, u32)> {
        self.with_line(false, |p| p.with_in_parens(allow_default))
    }

    fn with_in_parens(&mut self, allow_default: bool) -> R<(u32, u32)> {
        let mut items = Vec::new();
        if self.scan_word("with") {
            self.ws()?;
            self.expect(b'(')?;
            loop {
                self.ws()?;
                if !items.is_empty() && !self.starts_expression() {
                    break;
                }
                let start = self.at;
                self.expect(b'$')?;
                let name = self.ident()?;
                if name.starts_with(['-', '_']) {
                    let text =
                        "Configuring private variables is deprecated.\nThis will be an error in Dart Sass 2.0.0.";
                    self.notice(Deprecation::WithPrivate, start, self.at, What::Text(text));
                }
                let sym = self.v.symbol(name);
                self.ws()?;
                self.expect(b':')?;
                self.ws()?;
                let e = self.space_expression()?;
                self.ws()?;
                let mut default = false;
                if self.peek() == b'!' && allow_default {
                    let flag = self.at;
                    self.at += 1;
                    if self.ident()? != "default" {
                        return self.err_from("Invalid flag name.", flag);
                    }
                    default = true;
                    self.ws()?;
                }
                if items.chunks(WITH as usize).any(|i: &[u32]| i[0] == sym) {
                    return self.err_from("The same variable may only be configured once.", start);
                }
                let span = self.span(start, self.at);
                items.extend([sym, e, u32::from(default), span.0, span.1]);
                if self.peek() != b',' {
                    break;
                }
                self.at += 1;
            }
            self.expect(b')')?;
        }
        let t = self.tpl(&items);
        Ok((t.start, t.len / WITH))
    }

    fn forward_rule(&mut self, rule: usize) -> R<Stmt> {
        let url = self.module_url()?;
        self.ws()?;
        let mut prefix = NONE;
        if self.scan_word("as") {
            self.ws_all()?;
            let n = self.ident()?;
            prefix = self.v.symbol(n);
            self.expect(b'*')?;
            self.ws()?;
        }
        let (mut show, mut hide) = (false, false);
        let mut names = Vec::new();
        for (word, flag) in [("show", &mut show), ("hide", &mut hide)] {
            if self.scan_word(word) {
                *flag = true;
                loop {
                    self.ws_all()?;
                    let variable = self.peek() == b'$';
                    self.at += usize::from(variable);
                    if !self.starts_ident() {
                        return self.err("Expected variable, mixin, or function name");
                    }
                    let n = self.ident()?;
                    let sym = self.v.symbol(n);
                    names.push(if variable { sym | VARIABLE } else { sym });
                    self.ws()?;
                    if self.peek() != b',' {
                        break;
                    }
                    self.at += 1;
                }
                break;
            }
        }
        let names = self.tpl(&names);
        let (with, with_len) = self.with_clause(true)?;
        if self.seen_non_use {
            return self.err_from("@forward rules must be written before any other rules.", rule);
        }
        self.end_of("@forward rule")?;
        if let Some(own) = &mut self.own {
            (own.user, own.forwards) = (true, true);
        }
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
}

pub const NOT_NESTED: &str = "Declarations whose names begin with \"--\" may not be nested.";

/// Whether `@import` leaves this URL to the browser.
fn is_css_url(url: &str) -> bool {
    url.len() >= 5 && (url.ends_with(".css") || ["http://", "https://", "//"].iter().any(|p| url.starts_with(p)))
}
