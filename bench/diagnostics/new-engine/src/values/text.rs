//! Values as text: CSS, or Sass source with `inspect`.

use super::base::*;
use super::color::FORMAT_FN;
use super::number::*;
use super::sass_modules::{builtin_mixin_name, member_name};
use super::value::*;

impl<'a> Values<'a> {
    pub fn is_blank(&self, v: V) -> bool {
        match v.k() {
            K::Null => true,
            K::Str(false, 0) => true,
            K::List(l) => {
                let l = self.list_at(l);
                !l.brackets && l.items().iter().all(|&v| self.is_blank(v))
            }
            _ => false,
        }
    }

    /// How messages show a value.
    pub fn show(&self, v: V) -> String {
        let mut out = String::new();
        let parens = matches!(v.k(), K::List(l) if {
            let l = self.list_at(l);
            !l.brackets && l.len > 0 && !(l.len == 1 && l.sep == Sep::Comma)
        });
        if parens {
            out.push('(');
        }
        _ = self.write(&mut out, v, Form::Inspect, true);
        if parens {
            out.push(')');
        }
        out
    }

    pub fn write(&self, out: &mut String, v: V, form: Form, quote: bool) -> R<()> {
        let inspect = form == Form::Inspect;
        if !inspect && matches!(v.k(), K::Map(_) | K::Func(_) | K::Mixin(_) | K::Module(..)) {
            return error(format!("{} isn't a valid CSS value.", self.show(v)));
        }
        match v.k() {
            K::Num(u, n) if u < UNIT_COMPLEX && n.is_finite() => {
                write_number(out, n, form);
                self.write_unit(out, u);
            }
            K::Str(quoted, id) => {
                let s = self.text(id);
                if quoted && quote {
                    write_quoted(out, s, form);
                } else {
                    write_unquoted(out, s, form);
                }
            }
            K::Color(c) => {
                let color = &self.colors[c as usize];
                if color.format < FORMAT_FN && form != Form::Short {
                    put(out, self.text(color.format));
                } else {
                    color.write(out, form);
                }
            }
            K::Null | K::Undef => {
                if inspect {
                    put(out, "null");
                }
            }
            K::Bool(b) => out.push_str(if b { "true" } else { "false" }),
            K::Num(u, n) => {
                put(out, "calc(");
                self.write_calc_num(out, u, n, form);
                out.push(')');
            }
            K::Slash(s) => {
                let s = &self.slashes[s as usize];
                self.write(out, s.left, form, quote)?;
                out.push('/');
                self.write(out, s.right, form, quote)?;
            }
            K::List(l) => return self.write_list(out, self.list_at(l), form, quote),
            K::Map(m) => {
                out.push('(');
                for (i, e) in self.map_at(m).entries().iter().enumerate() {
                    if i > 0 {
                        put(out, ", ");
                    }
                    self.write_map_part(out, e.key)?;
                    put(out, ": ");
                    self.write_map_part(out, e.value)?;
                }
                out.push(')');
            }
            K::Calc(c) => {
                let calc = &self.calcs[c as usize];
                put(out, self.text(calc.name));
                out.push('(');
                for (i, &arg) in calc.args.iter().enumerate() {
                    if i > 0 {
                        put(out, if form == Form::Short { "," } else { ", " });
                    }
                    self.write_calc_arg(out, arg, form)?;
                }
                out.push(')');
            }
            K::CalcOp(_) => self.write_calc_arg(out, v, form)?,
            K::Func(f) => {
                put(out, "get-function(");
                write_quoted(out, self.function_name(f), form);
                out.push(')');
            }
            K::Mixin(f) => {
                put(out, "get-mixin(");
                let name = if f & MEMBER != 0 { builtin_mixin_name(f & !MEMBER) } else { self.function_name(f) };
                write_quoted(out, name, form);
                out.push(')');
            }
            K::Module(name, _) => {
                put(out, "get-module(");
                if name != NONE {
                    write_quoted(out, self.text(name), form);
                }
                out.push(')');
            }
        }
        Ok(())
    }

    fn write_map_part(&self, out: &mut String, v: V) -> R<()> {
        let parens = match v.k() {
            K::List(l) => {
                let l = self.list_at(l);
                l.sep == Sep::Comma && !l.brackets
            }
            _ => false,
        };
        if parens {
            out.push('(');
        }
        self.write(out, v, Form::Inspect, true)?;
        if parens {
            out.push(')');
        }
        Ok(())
    }

    fn write_list(&self, out: &mut String, list: List, form: Form, quote: bool) -> R<()> {
        let inspect = form == Form::Inspect;
        if list.brackets {
            out.push('[');
        } else if list.len == 0 {
            if !inspect {
                return error("() isn't a valid CSS value.");
            }
            put(out, "()");
            return Ok(());
        }
        let singleton = inspect && list.len == 1 && matches!(list.sep, Sep::Comma | Sep::Slash);
        if singleton && !list.brackets {
            out.push('(');
        }
        let sep = match (list.sep, form) {
            (Sep::Comma, Form::Short) => ",",
            (Sep::Comma, _) => ", ",
            (Sep::Slash, Form::Short) => "/",
            (Sep::Slash, _) => " / ",
            _ => " ",
        };
        let mut first = true;
        for &item in list.items() {
            if !inspect && self.is_blank(item) {
                continue;
            }
            if !first {
                put(out, sep);
            }
            first = false;
            let parens = inspect && self.needs_parens(list.sep, item);
            if parens {
                out.push('(');
            }
            self.write(out, item, form, quote)?;
            if parens {
                out.push(')');
            }
        }
        if singleton {
            out.push(if list.sep == Sep::Comma { ',' } else { '/' });
            if !list.brackets {
                out.push(')');
            }
        }
        if list.brackets {
            out.push(']');
        }
        Ok(())
    }

    fn needs_parens(&self, outer: Sep, v: V) -> bool {
        let K::List(l) = v.k() else { return false };
        let l = self.list_at(l);
        if l.len < 2 || l.brackets {
            return false;
        }
        match outer {
            Sep::Comma => l.sep == Sep::Comma,
            Sep::Slash => matches!(l.sep, Sep::Comma | Sep::Slash),
            _ => l.sep != Sep::Undecided,
        }
    }

    // ---- calculations ---------------------------------------------------

    pub fn write_calc_num(&self, out: &mut String, unit: u32, n: f64, form: Form) {
        let finite = n.is_finite();
        if finite {
            write_number(out, n, form);
        } else {
            put(out, infinite(n));
        }
        if finite && unit < UNIT_COMPLEX {
            return self.write_unit(out, unit);
        }
        let ComplexUnit { num, den } = self.unit_parts(unit);
        let [times, by] = if form == Form::Short { ["*1", "/1"] } else { [" * 1", " / 1"] };
        for (i, &u) in num.iter().enumerate() {
            put(out, if finite && i == 0 { "" } else { times });
            put(out, self.text(u));
        }
        for &u in &den {
            put(out, by);
            put(out, self.text(u));
        }
    }

    pub fn write_calc_arg(&self, out: &mut String, v: V, form: Form) -> R<()> {
        match v.k() {
            K::Num(u, n) => {
                self.write_calc_num(out, u, n, form);
                Ok(())
            }
            K::CalcOp(id) => {
                let op = self.calc_ops[id as usize];
                let level = |o: u8| if matches!(o, b'+' | b'-') { 1 } else { 2 };
                let inner = |v: V| match v.k() {
                    K::CalcOp(i) => Some(self.calc_ops[i as usize].op),
                    _ => None,
                };
                let left = inner(op.left).is_some_and(|o| level(o) < level(op.op));
                self.write_parens(out, op.left, left, form)?;
                let spaces = form != Form::Short || level(op.op) == 1;
                put(out, if spaces { " " } else { "" });
                out.push(op.op.into());
                put(out, if spaces { " " } else { "" });
                let right = match (inner(op.right), op.op) {
                    (Some(_), b'/') => true,
                    (Some(_), b'+') => false,
                    (Some(o), _) => level(o) == 1,
                    (None, b'/') => {
                        matches!(op.right.k(), K::Num(u, n) if u >= UNIT_COMPLEX || !n.is_finite() && u != 0)
                    }
                    _ => false,
                };
                self.write_parens(out, op.right, right, form)
            }
            _ => self.write(out, v, form, true),
        }
    }

    pub fn write_parens(&self, out: &mut String, v: V, parens: bool, form: Form) -> R<()> {
        if parens {
            out.push('(');
        }
        self.write_calc_arg(out, v, form)?;
        if parens {
            out.push(')');
        }
        Ok(())
    }

    /// The name of a tagged function id.
    pub fn function_name(&self, f: u32) -> &'a str {
        if f & (BUILTIN | PLAIN | MEMBER) == MEMBER {
            return member_name(f & !MEMBER);
        }
        self.text(if f & BUILTIN != 0 {
            FIRST_NAME + (f & !BUILTIN)
        } else if f & PLAIN != 0 {
            f & !PLAIN
        } else {
            self.callable_names[f as usize]
        })
    }

    // ---- text under construction -----------------------------------------
    //
    // One buffer that everybody appends to. Who starts a text notes where it
    // begins, and ends by interning or cutting everything from there on.

    /// Where text appended from now on begins.
    pub fn draft(&self) -> usize {
        self.scratch.len()
    }

    #[inline]
    pub fn draft_str(&mut self, text: &str) {
        put(&mut self.scratch, text);
    }

    #[inline(always)]
    pub fn draft_text(&mut self, id: u32) {
        put(&mut self.scratch, self.strs.get(id));
    }

    /// Appends a value.
    pub fn draft_value(&mut self, v: V, form: Form, quote: bool) -> R<()> {
        let mut out = std::mem::take(&mut self.scratch);
        let written = self.write(&mut out, v, form, quote);
        self.scratch = out;
        written
    }

    /// Turns the text after `mark` into what an unquoted string prints.
    pub fn draft_as_unquoted(&mut self, mark: usize, form: Form) {
        if !plain_text(&self.scratch.as_bytes()[mark..]) {
            let text = self.scratch.split_off(mark);
            write_unquoted(&mut self.scratch, &text, form);
        }
    }

    pub fn drafted(&self, range: std::ops::RangeFrom<usize>) -> &str {
        &self.scratch[range]
    }

    pub fn cut_draft(&mut self, mark: usize) {
        self.scratch.truncate(mark);
    }

    /// Interns the text after `mark` and removes it.
    pub fn intern_draft(&mut self, mark: usize) -> u32 {
        let id = self.strs.intern(&self.scratch[mark..]);
        self.scratch.truncate(mark);
        id
    }
}

/// Printable ASCII only, so it can be written as it is.
pub fn plain_text(s: &[u8]) -> bool {
    const ONES: u64 = 0x0101_0101_0101_0101;
    let (words, rest) = s.as_chunks();
    let plain = |x: u64| (x | x.wrapping_sub(0x20 * ONES)) & (0x80 * ONES) == 0;
    words.iter().all(|&word| plain(u64::from_le_bytes(word))) && rest.iter().all(|b| (b' '..0x80).contains(b))
}

pub fn write_unquoted(out: &mut String, s: &str, form: Form) {
    // Private-use characters need escapes; newlines collapse to a space.
    if plain_text(s.as_bytes()) {
        put(out, s);
        return;
    }
    let mut after_newline = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => out.push(' '),
            ' ' if after_newline => continue,
            _ if is_private_use(c) && form != Form::Short => write_escape(out, c, chars.peek()),
            _ => out.push(c),
        }
        after_newline = c == '\n';
    }
}

/// The name whose characters are `text`, with escapes where it needs them.
pub fn identifier(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    let dashes = text.bytes().take(2).take_while(|&c| c == b'-').count();
    if text == "-" {
        return Some("\\2d ".to_owned());
    }
    out.extend(chars.by_ref().take(dashes));
    let mut starts = dashes < 2;
    chars.peek()?;
    for c in chars {
        let plain = !c.is_ascii() || if starts { is_name_start(c as u8) } else { is_name(c as u8) };
        if is_private_use(c) || c.is_ascii_control() || starts && c.is_ascii_digit() {
            write_escape(&mut out, c, Some(&' '));
        } else {
            put(&mut out, if plain { "" } else { "\\" });
            out.push(c);
        }
        starts = false;
    }
    Some(out)
}

/// The namespace that `@use` gives a URL with this last part, or the text that
/// would be it if it were a name.
pub fn default_namespace(last: &str) -> Result<&str, &str> {
    let base = last.strip_prefix('_').unwrap_or(last).split('.').next().unwrap();
    let letter = base.bytes().find(|&c| c != b'-').unwrap_or(0);
    if is_name(letter) && !letter.is_ascii_digit() { Ok(base) } else { Err(base) }
}

/// The characters of a name that is all of `text`.
pub fn resolved(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut at = 0;
    while let Some(&c) = text.as_bytes().get(at) {
        if c == b'\\' {
            let (c, end) = escaped(text, at)?;
            out.push(c);
            at = end;
        } else if is_name(c) {
            let c = text[at..].chars().next().unwrap();
            out.push(c);
            at += c.len_utf8();
        } else {
            return None;
        }
    }
    (!matches!(text, "" | "-")).then_some(out)
}

fn is_private_use(c: char) -> bool {
    matches!(c as u32, 0xe000..=0xf8ff | 0xf0000..=0x10ffff)
}

pub fn write_quoted(out: &mut String, s: &str, form: Form) {
    if s.bytes().all(|b| (b' '..0x7f).contains(&b) && b != b'"' && b != b'\\') {
        out.push('"');
        put(out, s);
        out.push('"');
        return;
    }
    let quote = if s.contains('"') && !s.contains('\'') { '\'' } else { '"' };
    out.push(quote);
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\t' && c.is_ascii_control() || is_private_use(c) && form != Form::Short {
            write_escape(out, c, chars.peek());
            continue;
        }
        if c == '\\' || c == quote {
            out.push('\\');
        }
        out.push(c);
    }
    out.push(quote);
}

/// Where the n-th selector of a list is: its start and end, and where the white
/// space after it ends.
pub fn selector_part(list: &str, n: usize) -> (usize, usize, usize) {
    let mut depth = 0;
    let mut parts = list.split(|c| {
        depth += i32::from(matches!(c, '(' | '[')) - i32::from(matches!(c, ')' | ']'));
        c == ',' && depth == 0
    });
    let part = parts.nth(n).unwrap_or(list).trim_start();
    let start = part.as_ptr() as usize - list.as_ptr() as usize;
    (start, start + part.trim_end().len(), start + part.len())
}

/// The character that the escape at `at` of `s` stands for, and where it ends.
/// None if a line ends there, which nothing can escape.
pub fn escaped(s: &str, at: usize) -> Option<(char, usize)> {
    let rest = &s[at + 1..];
    let (mut digits, mut value) = (0, 0);
    while let Some(digit) = rest.as_bytes().get(digits).and_then(|&c| char::from(c).to_digit(16)).filter(|_| digits < 6)
    {
        value = value << 4 | digit;
        digits += 1;
    }
    if digits > 0 {
        let end = at + 1 + digits;
        let end = end + usize::from(s.as_bytes().get(end).is_some_and(|&c| is_space(c)));
        return Some((char::from_u32(value).filter(|&c| c != '\0').unwrap_or('\u{fffd}'), end));
    }
    match rest.chars().next() {
        None => Some(('\u{fffd}', s.len())),
        Some('\n' | '\r' | '\x0c') => None,
        Some(c) => Some((c, at + 1 + c.len_utf8())),
    }
}

/// Adds the escape at `at` of `s`. A character that a name may hold is written
/// as itself, or if it `starts` one, a character that may do that. Others keep
/// a backslash. Returns where the escape ends, if it is one.
pub fn unescape(s: &str, at: usize, starts: bool, text: &mut String) -> Option<usize> {
    let (c, end) = escaped(s, at)?;
    let fits = |c: u8| if starts { is_name_start(c) } else { is_name(c) };
    if !c.is_ascii() || fits(c as u8) {
        text.push(c);
    } else if c.is_ascii_control() || c.is_ascii_digit() {
        text.push('\\');
        if c >= '\x10' {
            text.push(char::from(b'0' + (c as u8 >> 4)));
        }
        text.push(char::from_digit(c as u32 & 15, 16).unwrap());
        text.push(' ');
    } else {
        text.push('\\');
        text.push(c);
    }
    Some(end)
}

/// Adds what the escape at `at` of `s` stands for in a quoted string. Returns
/// where it ends.
pub fn unescape_in_string(s: &str, at: usize, text: &mut String) -> usize {
    match escaped(s, at) {
        Some((c, end)) => {
            text.push(c);
            end
        }
        None if s[at + 1..].starts_with("\r\n") => at + 3,
        None => at + 2,
    }
}
