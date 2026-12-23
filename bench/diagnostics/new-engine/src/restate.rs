//! Expressions as warnings quote them. Dart Sass prints them from its syntax
//! tree, so spaces, parentheses and numbers may differ from the source. The
//! tree of this engine leaves out what that takes, so this reads the source
//! again. It only sees expressions that the parser accepted.

use crate::values::{Color, Form, is_name, is_name_start, is_space, write_exact};

#[derive(Clone)]
enum Part {
    Text(String),
    Expr(Tree),
}

#[derive(Clone, Copy, PartialEq)]
enum Between {
    Nothing,
    Spaces,
    Commas,
}

#[derive(Clone, Default)]
struct Args {
    positional: Vec<Tree>,
    named: Vec<(String, Tree)>,
    /// The ones with `...`.
    rest: Vec<Tree>,
}

#[derive(Clone)]
enum Tree {
    /// What always looks the same: a number, a word, a variable.
    Atom(String),
    Null,
    Text {
        quoted: bool,
        parts: Vec<Part>,
    },
    Binary(&'static str, Box<Tree>, Box<Tree>),
    Unary(&'static str, Box<Tree>),
    /// The name, whether it holds interpolation, and the arguments.
    Call(String, bool, Args),
    /// `if()` with clauses.
    Clauses(String),
    List(Vec<Tree>, Between, bool),
    Map(Vec<(Tree, Tree)>),
    Parens(Box<Tree>),
}
use Tree::*;

/// The operators by how tightly they bind, longer ones first.
const OPERATORS: [(&str, u8); 13] = [
    ("==", 3),
    ("!=", 3),
    (">=", 4),
    ("<=", 4),
    (">", 4),
    ("<", 4),
    ("=", 0),
    ("+", 5),
    ("-", 5),
    ("*", 6),
    ("/", 6),
    ("%", 6),
    ("or", 1),
];

fn level(operator: &str) -> u8 {
    if operator == "and" { 2 } else { OPERATORS.iter().find(|o| o.0 == operator).unwrap().1 }
}

/// The expression as Dart Sass prints it.
pub fn expression(source: &str, plus: bool) -> String {
    tree(source, plus).show()
}

/// An interpolated string of these parts: text, and expressions if true.
pub fn in_quotes(parts: Vec<(bool, &str)>) -> String {
    let part = |(is_expression, text)| match is_expression {
        true => Part::Expr(tree(text, false)),
        false => Part::Text(str::to_owned(text)),
    };
    quoted(&parts.into_iter().map(part).collect::<Vec<_>>())
}

/// What to write instead of a division: as a function call and as a `calc()`.
pub fn division(source: &str, plus: bool) -> (String, String) {
    let tree = tree(source, plus);
    let calc = Call("calc".to_owned(), false, Args { positional: vec![tree.clone().for_calc()], ..Args::default() });
    (tree.divided(), calc.show())
}

/// The modern form of a call of `if()`, if Dart Sass has one to suggest.
pub fn modern_if(source: &str) -> Option<String> {
    let Call(_, _, Args { positional, named, rest }) = tree(source, false) else { return None };
    let ([condition, yes, no], true, true) = (&positional[..], named.is_empty(), rest.is_empty()) else { return None };
    let (condition, yes_text, no_text) = (condition.show(), yes.show(), no.show());
    Some(match (yes, no) {
        (_, Null) => format!("if(sass({condition}): {yes_text})"),
        (Null, _) => format!("if(not sass({condition}): {no_text})"),
        _ => format!("if(sass({condition}): {yes_text}; else: {no_text})"),
    })
}

/// An expression that makes a string of a color, whatever it is.
pub fn as_string(source: &str) -> String {
    let empty = Text { quoted: true, parts: Vec::new() };
    Binary("+", Box::new(empty), Box::new(tree(source, false))).show()
}

/// `plus` if a `+` at the start is an operator even before a number.
fn tree(source: &str, plus: bool) -> Tree {
    let mut reader = Reader { source, at: 0, lone_plus: plus };
    reader.space();
    reader.commas()
}

// ---- printing --------------------------------------------------------------

impl Tree {
    /// Whether it is a list of several items without brackets.
    fn open_list(&self) -> Option<Between> {
        match self {
            List(items, between, false) if items.len() > 1 => Some(*between),
            _ => None,
        }
    }

    fn show(&self) -> String {
        match self {
            Atom(text) | Clauses(text) => text.clone(),
            Null => "null".to_owned(),
            Text { quoted: false, parts } => parts.iter().map(Part::show).collect(),
            Text { parts, .. } => quoted(parts),
            Binary(operator, left, right) => {
                let own = level(operator);
                let left_parens = left.open_list().is_some() || matches!(&**left, Binary(o, ..) if level(o) < own);
                let same = |o: &str| o == *operator && matches!(o, "or" | "and" | "+" | "*");
                let right_parens =
                    right.open_list().is_some() || matches!(&**right, Binary(o, ..) if level(o) <= own && !same(o));
                format!("{} {operator} {}", left.wrapped(left_parens), right.wrapped(right_parens))
            }
            Unary(operator, of) => {
                let parens = matches!(**of, Binary(..) | Unary(..)) || of.open_list().is_some();
                let space = if *operator == "not" { " " } else { "" };
                format!("{operator}{space}{}", of.wrapped(parens))
            }
            Call(name, _, args) => {
                let show = |arg: &Tree| arg.wrapped(arg.open_list() == Some(Between::Commas));
                let positional = args.positional.iter().map(show);
                let named = args.named.iter().map(|(name, arg)| format!("${name}: {}", show(arg)));
                let rest = args.rest.iter().map(|arg| show(arg) + "...");
                format!("{name}({})", positional.chain(named).chain(rest).collect::<Vec<_>>().join(", "))
            }
            List(items, between, brackets) => {
                let parens = |item: &Tree| match item {
                    Unary("+" | "-", _) => *between == Between::Spaces,
                    _ => match item.open_list() {
                        Some(inner) if *between == Between::Commas => inner == Between::Commas,
                        Some(inner) => inner != Between::Nothing,
                        None => false,
                    },
                };
                let shown: Vec<_> = items.iter().map(|item| item.wrapped(parens(item))).collect();
                let inside = shown.join(if *between == Between::Commas { ", " } else { " " });
                match (items.len(), brackets) {
                    (_, true) => format!("[{inside}]"),
                    (0, _) => "()".to_owned(),
                    (1, _) if *between == Between::Commas => format!("({inside},)"),
                    _ => inside,
                }
            }
            Map(pairs) => {
                let pairs: Vec<_> =
                    pairs.iter().map(|(key, value)| format!("{}: {}", key.show(), value.show())).collect();
                format!("({})", pairs.join(", "))
            }
            Parens(inner) => format!("({})", inner.show()),
        }
    }

    fn wrapped(&self, parens: bool) -> String {
        if parens { format!("({})", self.show()) } else { self.show() }
    }

    /// A division with `math.div()`.
    fn divided(&self) -> String {
        match self {
            Binary("/", left, right) => format!("math.div({}, {})", left.divided(), right.divided()),
            Parens(inner) => inner.show(),
            _ => self.show(),
        }
    }

    /// The same without what cannot be part of a calculation.
    fn for_calc(self) -> Tree {
        let boxed = |tree: Box<Tree>| Box::new(tree.for_calc());
        let all = |trees: Vec<Tree>| trees.into_iter().map(Tree::for_calc).collect::<Vec<_>>();
        match self {
            Binary("%", ..) => Call("math.max".to_owned(), false, Args { positional: vec![self], ..Args::default() }),
            Binary(operator, left, right) => Binary(operator, boxed(left), boxed(right)),
            Unary("+", of) => *of,
            Unary("-", of) => Binary("*", Box::new(Atom("-1".to_owned())), of),
            Unary(operator, of) => Unary(operator, boxed(of)),
            Call(name, false, args) => {
                let named = args.named.into_iter().map(|(name, arg)| (name, arg.for_calc())).collect();
                Call(name, false, Args { positional: all(args.positional), named, rest: all(args.rest) })
            }
            List(items, between, brackets) => List(all(items), between, brackets),
            Map(pairs) => Map(pairs.into_iter().map(|(key, value)| (key.for_calc(), value.for_calc())).collect()),
            Parens(inner) => Parens(boxed(inner)),
            Text { quoted, parts } => {
                let part = |part| match part {
                    Part::Expr(tree) => Part::Expr(tree.for_calc()),
                    text => text,
                };
                Text { quoted, parts: parts.into_iter().map(part).collect() }
            }
            _ => self,
        }
    }
}

impl Part {
    fn show(&self) -> String {
        match self {
            Part::Text(text) => text.clone(),
            Part::Expr(tree) => format!("#{{{}}}", tree.show()),
        }
    }
}

fn quoted(parts: &[Part]) -> String {
    let has = |c: char| parts.iter().any(|p| matches!(p, Part::Text(text) if text.contains(c)));
    let quote = if has('"') && !has('\'') { '\'' } else { '"' };
    let mut out = String::from(quote);
    for part in parts {
        let Part::Text(text) = part else {
            out.push_str(&part.show());
            continue;
        };
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if matches!(c, '\n' | '\r' | '\x0c') {
                out.push_str("\\a");
                if chars.peek().is_some_and(|c| c.is_ascii_whitespace() || c.is_ascii_hexdigit()) {
                    out.push(' ');
                }
                continue;
            }
            if c == '\\' || c == quote {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out.push(quote);
    out
}

// ---- reading ---------------------------------------------------------------

struct Reader<'s> {
    source: &'s str,
    at: usize,
    /// Whether a `+` comes next that belongs to no number.
    lone_plus: bool,
}

impl<'s> Reader<'s> {
    fn rest(&self) -> &'s str {
        &self.source[self.at..]
    }

    fn peek(&self, n: usize) -> u8 {
        self.source.as_bytes().get(self.at + n).copied().unwrap_or(0)
    }

    fn take(&mut self, text: &str) -> bool {
        let found = self.rest().starts_with(text);
        self.at += if found { text.len() } else { 0 };
        found
    }

    /// Skips white space and comments. Returns whether there were any.
    fn space(&mut self) -> bool {
        let start = self.at;
        loop {
            let rest = self.rest();
            self.at += match rest.as_bytes() {
                [b'/', b'/', ..] => rest.find('\n').unwrap_or(rest.len()),
                [b'/', b'*', ..] => rest[2..].find("*/").map_or(rest.len(), |i| i + 4),
                [c, ..] if is_space(*c) => 1,
                _ => return self.at > start,
            }
        }
    }

    fn starts_word(&self) -> bool {
        let n = usize::from(self.peek(0) == b'-');
        let c = self.peek(n);
        is_name_start(c) || c == b'\\' || n == 1 && c == b'-' || c == b'#' && self.peek(n + 1) == b'{'
    }

    fn starts_number(&self) -> bool {
        let n = usize::from(matches!(self.peek(0), b'-' | b'+'));
        self.peek(n).is_ascii_digit() || self.peek(n) == b'.' && self.peek(n + 1).is_ascii_digit()
    }

    fn ends(&self) -> bool {
        self.at >= self.source.len()
            || matches!(self.peek(0), b')' | b']' | b'}' | b',' | b':' | b';' | b'{')
            || self.rest().starts_with("...")
    }

    fn commas(&mut self) -> Tree {
        let first = self.spaces();
        if self.peek(0) != b',' {
            return first;
        }
        let mut items = vec![first];
        while self.take(",") {
            self.space();
            if self.ends() {
                break;
            }
            self.lone_plus = self.peek(0) == b'+';
            items.push(self.spaces());
        }
        List(items, Between::Commas, false)
    }

    fn spaces(&mut self) -> Tree {
        let first = self.binary(None);
        self.space();
        let mut items = vec![first];
        while !self.ends() {
            let before = self.at;
            items.push(self.binary(None));
            self.space();
            if self.at == before {
                break;
            }
        }
        if items.len() == 1 { items.remove(0) } else { List(items, Between::Spaces, false) }
    }

    /// The operator that comes next, if it belongs to the expression before.
    fn operator(&self, spaced: bool) -> Option<&'static str> {
        let word = |w: &str| self.rest().starts_with(w) && !is_name(self.peek(w.len()));
        if word("and") {
            return Some("and");
        }
        let found = OPERATORS.iter().map(|o| o.0).find(|o| self.rest().starts_with(o))?;
        match found {
            "or" if !word("or") => None,
            "-" if spaced && self.starts_number() || self.starts_word() => None,
            _ => Some(found),
        }
    }

    /// Operators that bind more tightly than `above`.
    fn binary(&mut self, above: Option<u8>) -> Tree {
        let mut left = self.single();
        loop {
            let before = self.at;
            let spaced = self.space();
            let operator = self.operator(spaced).filter(|o| above.is_none_or(|above| level(o) > above));
            let Some(operator) = operator else {
                self.at = before;
                return left;
            };
            self.at += operator.len();
            self.space();
            let right = self.binary(Some(level(operator)));
            left = Binary(operator, Box::new(left), Box::new(right));
        }
    }

    fn single(&mut self) -> Tree {
        let start = self.at;
        match self.peek(0) {
            b'(' => self.parens(),
            b'[' => {
                self.at += 1;
                self.space();
                let inner = if self.ends() { List(Vec::new(), Between::Nothing, false) } else { self.commas() };
                self.space();
                self.at += 1;
                match inner {
                    List(items, between, false) => List(items, between, true),
                    other => List(vec![other], Between::Nothing, true),
                }
            }
            b'"' | b'\'' => self.string(),
            b'$' => {
                self.at += 1;
                self.name();
                Atom(self.source[start..self.at].to_owned())
            }
            b'&' => {
                self.at += 1;
                Atom("&".to_owned())
            }
            b'!' => {
                self.at += 1;
                self.space();
                self.name();
                Atom("!important".to_owned())
            }
            b'#' if self.peek(1) != b'{' => self.hash(),
            _ if !std::mem::take(&mut self.lone_plus) && self.starts_number() => self.number(),
            _ if self.starts_word() => self.word(),
            c @ (b'+' | b'-' | b'/') => {
                self.at += 1;
                self.space();
                let operator = match c {
                    b'+' => "+",
                    b'-' => "-",
                    _ => "/",
                };
                Unary(operator, Box::new(self.single()))
            }
            _ => {
                // Something the parser would not have accepted.
                self.at = self.source.len();
                Atom(self.source[start..].to_owned())
            }
        }
    }

    fn parens(&mut self) -> Tree {
        self.at += 1;
        self.space();
        if self.take(")") {
            return List(Vec::new(), Between::Nothing, false);
        }
        let first = self.spaces();
        if self.peek(0) == b':' {
            let mut pairs = Vec::new();
            let mut key = first;
            while self.take(":") {
                self.space();
                let value = self.spaces();
                pairs.push((key, value));
                self.take(",");
                self.space();
                if self.ends() {
                    break;
                }
                key = self.spaces();
            }
            self.at += 1;
            return Map(pairs);
        }
        let mut items = vec![first];
        let commas = self.peek(0) == b',';
        while self.take(",") {
            self.space();
            if self.ends() {
                break;
            }
            items.push(self.spaces());
        }
        self.at += 1;
        Parens(Box::new(if commas { List(items, Between::Commas, false) } else { items.remove(0) }))
    }

    /// Moves past the characters of a name.
    fn name(&mut self) {
        while is_name(self.peek(0)) || self.peek(0) == b'\\' {
            self.at += if self.peek(0) == b'\\' { 2 } else { 1 };
        }
        self.at = self.at.min(self.source.len());
        while !self.source.is_char_boundary(self.at) {
            self.at += 1;
        }
    }

    fn interpolation(&mut self) -> Part {
        self.at += 2;
        self.space();
        let tree = self.commas();
        self.space();
        self.at += 1;
        Part::Expr(tree)
    }

    fn string(&mut self) -> Tree {
        let quote = self.peek(0);
        self.at += 1;
        let (mut parts, mut text) = (Vec::new(), String::new());
        while self.at < self.source.len() && self.peek(0) != quote {
            if self.peek(0) == b'#' && self.peek(1) == b'{' {
                if !text.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                }
                parts.push(self.interpolation());
                continue;
            }
            let c = self.rest().chars().next().unwrap();
            self.at += c.len_utf8();
            if c != '\\' {
                text.push(c);
                continue;
            }
            let digits = self.rest().bytes().take(6).take_while(u8::is_ascii_hexdigit).count();
            if digits > 0 {
                let code = u32::from_str_radix(&self.rest()[..digits], 16).unwrap();
                self.at += digits;
                self.at += usize::from(is_space(self.peek(0)));
                text.push(char::from_u32(code).filter(|&c| c != '\0').unwrap_or('\u{fffd}'));
            } else if let Some(c) = self.rest().chars().next() {
                self.at += c.len_utf8();
                if !matches!(c, '\n' | '\r' | '\x0c') {
                    text.push(c);
                }
            }
        }
        self.at += 1;
        if !text.is_empty() {
            parts.push(Part::Text(text));
        }
        Text { quoted: true, parts }
    }

    fn number(&mut self) -> Tree {
        let start = self.at;
        self.at += usize::from(matches!(self.peek(0), b'-' | b'+'));
        let digits = |reader: &mut Self| {
            while reader.peek(0).is_ascii_digit() {
                reader.at += 1;
            }
        };
        digits(self);
        if self.peek(0) == b'.' && self.peek(1).is_ascii_digit() {
            self.at += 1;
            digits(self);
        }
        let sign = usize::from(matches!(self.peek(1), b'+' | b'-'));
        if matches!(self.peek(0), b'e' | b'E') && self.peek(1 + sign).is_ascii_digit() {
            self.at += 1 + sign;
            digits(self);
        }
        let mut text = Vec::new();
        write_exact(&mut text, self.source[start..self.at].trim_start_matches('+').parse().unwrap_or(0.0));
        let unit = self.at;
        if self.peek(0) == b'%' {
            self.at += 1;
        } else if self.starts_word() && self.peek(0) != b'#' && !self.rest().starts_with("--") {
            while is_name(self.peek(0))
                && !(self.peek(0) == b'-' && (self.peek(1).is_ascii_digit() || self.peek(1) == b'.'))
            {
                self.at += 1;
            }
        }
        Atom(String::from_utf8(text).unwrap() + &self.source[unit..self.at])
    }

    /// A color, or a word that starts with `#`.
    fn hash(&mut self) -> Tree {
        let start = self.at;
        self.at += 1;
        if self.starts_word() {
            self.template(start);
        } else {
            self.name();
        }
        let text = &self.source[start..self.at];
        let digits = &text[1..];
        let color = matches!(digits.len(), 4 | 8) && digits.bytes().all(|c| c.is_ascii_hexdigit());
        if !color {
            return Atom(text.to_owned());
        }
        // Dart Sass does not write these in hexadecimal.
        let wide: String =
            if digits.len() == 4 { digits.chars().flat_map(|c| [c, c]).collect() } else { digits.to_owned() };
        let value = u32::from_str_radix(&wide, 16).unwrap();
        let mut out = Vec::new();
        Color::from_hex(value >> 8, f64::from(value & 255) / 255.0).write(&mut out, Form::Inspect);
        Atom(String::from_utf8(out).unwrap())
    }

    /// A name with interpolation, which started at `start`.
    fn template(&mut self, start: usize) -> Vec<Part> {
        let (mut parts, mut from) = (Vec::new(), start);
        loop {
            self.name();
            if self.at > from {
                parts.push(Part::Text(self.source[from..self.at].to_owned()));
            }
            if self.peek(0) != b'#' || self.peek(1) != b'{' {
                return parts;
            }
            parts.push(self.interpolation());
            from = self.at;
        }
    }

    fn word(&mut self) -> Tree {
        let start = self.at;
        let parts = self.template(start);
        let [Part::Text(name)] = &parts[..] else {
            if self.peek(0) == b'(' {
                let name = parts.iter().map(Part::show).collect();
                return Call(name, true, self.arguments());
            }
            return Text { quoted: false, parts };
        };
        let mut name = name.clone();
        if name == "not" {
            self.space();
            return Unary("not", Box::new(self.single()));
        }
        if self.peek(0) == b'.' && self.peek(1) != b'.' {
            self.at += 1;
            let variable = self.take("$");
            self.name();
            name = self.source[start..self.at].to_owned();
            if variable {
                return Atom(name);
            }
        }
        if self.peek(0) != b'(' {
            return if name == "null" { Null } else { Atom(name) };
        }
        if name.eq_ignore_ascii_case("url") {
            if let Some(url) = self.url(&name) {
                return url;
            }
        }
        if name == "if" {
            let open = self.at;
            self.at += 1;
            self.space();
            if self.rest().starts_with("sass(") || self.rest().starts_with("not sass(") {
                return self.clauses();
            }
            self.at = open;
        }
        Call(name, false, self.arguments())
    }

    /// `url()` with an address that is not an expression.
    fn url(&mut self, name: &str) -> Option<Tree> {
        let open = self.at;
        self.at += 1;
        while is_space(self.peek(0)) {
            self.at += 1;
        }
        let (mut parts, mut from) = (vec![Part::Text(format!("{name}("))], self.at);
        while self.at < self.source.len() {
            let c = self.peek(0);
            if c == b'#' && self.peek(1) == b'{' {
                parts.push(Part::Text(self.source[from..self.at].to_owned()));
                parts.push(self.interpolation());
                from = self.at;
                continue;
            }
            let end = self.at;
            while is_space(self.peek(0)) {
                self.at += 1;
            }
            if self.take(")") {
                parts.push(Part::Text(format!("{})", &self.source[from..end])));
                return Some(Text { quoted: false, parts });
            }
            if end != self.at || !matches!(c, b'!' | b'#' | b'%' | b'&' | b'*'..=b'~' | 0x80..) {
                break;
            }
            self.at += 1;
        }
        self.at = open;
        None
    }

    /// `sass(condition): value; else: value)`.
    fn clauses(&mut self) -> Tree {
        let mut out = Vec::new();
        while self.at < self.source.len() && !self.take(")") {
            let condition = if self.rest().get(..4).is_some_and(|w| w.eq_ignore_ascii_case("else")) {
                self.at += 4;
                "else".to_owned()
            } else {
                let not = if self.take("not") { "not " } else { "" };
                self.space();
                self.take("sass(");
                self.space();
                let condition = self.commas().show();
                self.space();
                self.take(")");
                format!("{not}sass({condition})")
            };
            self.space();
            self.take(":");
            self.space();
            out.push(format!("{condition}: {}", self.commas().show()));
            self.space();
            self.take(";");
            self.space();
        }
        Clauses(format!("if({})", out.join("; ")))
    }

    fn arguments(&mut self) -> Args {
        let mut args = Args::default();
        self.at += 1;
        self.space();
        while self.at < self.source.len() && !self.take(")") {
            let start = self.at;
            if self.take("$") {
                self.name();
                let name = self.source[start + 1..self.at].replace('_', "-");
                self.space();
                if self.take(":") {
                    self.space();
                    args.named.push((name, self.spaces()));
                    self.take(",");
                    self.space();
                    continue;
                }
                self.at = start;
            }
            let arg = self.spaces();
            if self.take("...") {
                args.rest.push(arg);
                self.space();
            } else {
                args.positional.push(arg);
            }
            self.take(",");
            self.space();
            if self.at == start {
                break;
            }
        }
        args
    }
}
