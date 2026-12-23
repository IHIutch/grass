//! What a run tells the user on the way: `@warn`, `@debug` and deprecated
//! uses of the language. Every message gets its final text at once, with the
//! place and the calls that led there.

use std::collections::HashSet;

use super::eval::*;
use crate::program::*;
use crate::sheet::{Bogus, BogusPart, Born};
use crate::values::builtins::Builtin;
use crate::values::deprecated::{adjacent_compounds, successor, use_instead, Deprecation};
use crate::values::signatures;
use crate::values::*;
use crate::{restate, Messages};

/// How many warnings of a kind there are before Dart Sass only counts them.
const LIMIT: u32 = 5;

/// What was said, and what a warning must not say again.
pub(super) struct Said {
    pub texts: Vec<String>,
    /// The path, start, length and text of warnings. The same place in two
    /// copies of a file is one place.
    seen: HashSet<(u32, u32, u32, u64)>,
    counts: [u32; Deprecation::COUNT],
    limit: u32,
    /// Where the parts of the selectors of some rules were written, by node.
    places: Vec<(u32, Vec<[Span; 3]>)>,
    /// The rules with an `@extend`, and those around them.
    extenders: Vec<OpenRule>,
}

impl Said {
    pub fn new(messages: Messages) -> Self {
        let limit = if messages == Messages::All { u32::MAX } else { LIMIT };
        Said { texts: Vec::new(), seen: HashSet::new(), counts: [0; Deprecation::COUNT], limit, places: Vec::new(), extenders: Vec::new() }
    }

}

impl Engine<'_> {
    /// Everything that was said. At the end of a compile that is `done` it
    /// also says how many warnings were left out.
    pub fn messages(&mut self, done: bool) -> Vec<String> {
        let left_out: u32 = self.said.counts.iter().map(|n| n.saturating_sub(self.said.limit)).sum();
        if done && left_out > 0 {
            self.said.texts.push(format!(
                "WARNING: {left_out} repetitive deprecation warnings omitted.\nRun in verbose mode to see all \
                 warnings.\n"
            ));
        }
        std::mem::take(&mut self.said.texts)
    }

    /// Notes the message `v` of the `@warn` at `at`.
    #[cold]
    pub(super) fn warn(&mut self, v: V, at: Span) {
        let mut text = Vec::new();
        match v.k() {
            K::Str(_, id) => text.extend_from_slice(self.v.text(id).as_bytes()),
            // It was printed before.
            _ => drop(self.v.write(&mut text, v, Form::Css, true)),
        }
        let trace = self.trace(Some(&Place::Source(at)));
        let trace = self.style.trace(&self.v, &self.files.sources, &trace, "    ");
        self.said.texts.push(format!("WARNING: {}{trace}\n", String::from_utf8_lossy(&text)));
    }

    /// The same for a `@debug`.
    #[cold]
    pub(super) fn debug(&mut self, v: V, at: Span) {
        let text = match v.k() {
            K::Str(_, id) => self.v.text(id).to_owned(),
            _ => {
                let mut text = Vec::new();
                let _ = self.v.write(&mut text, v, Form::Inspect, true);
                String::from_utf8_lossy(&text).into_owned()
            }
        };
        let line = self.style.line(&self.v, &self.files.sources, at);
        self.said.texts.push(format!("{line} DEBUG: {text}"));
    }

    /// Warns about a place, unless the same was said about it before. `id`
    /// tells apart the texts that a place can get. `text` only makes one if
    /// someone will see it.
    #[cold]
    fn say(&mut self, kind: Option<Deprecation>, marks: Marks, id: u64, text: impl FnOnce(&Self) -> String) {
        let Place::Source(span) = marks.place else {
            return;
        };
        let (path, _, start) = self.files.sources.find(span.0);
        if !self.v.tell || !self.said.seen.insert((path, start as u32, span.1 - span.0, id)) {
            return;
        }
        let Some(title) = self.title(kind) else { return };
        let source = self.style.highlight(&self.v, &self.files.sources, &marks);
        let trace = self.style.trace(&self.v, &self.files.sources, &self.trace(Some(&marks.place)), "    ");
        let text = format!("{title}: {}\n\n{source}{trace}\n", text(self));
        self.said.texts.push(text);
    }

    /// What a warning starts with, or None if there were enough of its kind.
    fn title(&mut self, kind: Option<Deprecation>) -> Option<String> {
        let Some(kind) = kind else { return Some("WARNING".to_owned()) };
        let count = &mut self.said.counts[kind as usize];
        *count += 1;
        (*count <= self.said.limit).then(|| format!("DEPRECATION WARNING [{}]", kind.name()))
    }

    /// Warns about white space missing in the selector `text` that was just
    /// read, from the template `sel` of the statement `i`. Dart Sass says this
    /// while it reads, each time and without the calls that led there.
    #[cold]
    pub(super) fn say_adjacent(&mut self, text: u32, sel: Tpl, i: u32) {
        for (apart, place) in self.sheet.take_adjacent() {
            let (kind, message) = adjacent_compounds(&apart);
            let Some(title) = self.title(kind) else { continue };
            let span = self.source_of(self.v.text(text), place, sel, i);
            let source = self.style.highlight(&self.v, &self.files.sources, &Marks::at(span));
            let (path, _, at) = self.files.sources.place(span.0);
            let path = match self.v.text(path) {
                "" => String::new(),
                path => format!(" of {}", self.style.path(path)),
            };
            let (line, column) = (at.line + 1, at.column + 1);
            self.said.texts.push(format!("{title} on line {line}, column {column}{path}: \n{message}\n{source}\n"));
        }
    }

    /// Passes on what a built-in function had to say about its call.
    #[cold]
    pub(super) fn pass_on(&mut self, call: Span) {
        for (kind, text) in std::mem::take(&mut self.v.said) {
            self.say(kind, Marks::at(call), hash_bytes(text.as_bytes()), |_| text);
        }
    }

    /// Warns that a function was called by its global name, unless it has no
    /// place for these arguments: `count` by position and others by name.
    #[cold]
    pub(super) fn say_global(&mut self, b: &Builtin, count: usize, names: &[u32], call: Span) {
        let Some((module, name)) = successor(b.name) else { return };
        let names: Vec<&str> = names.iter().map(|&n| self.v.text(n)).collect();
        if signatures::misfit(b.name, count, &names).is_none_or(|misfit| misfit.declaration.is_none()) {
            self.say(Some(Deprecation::GlobalBuiltin), Marks::at(call), hash_bytes(name.as_bytes()), |_| use_instead(module, name));
        }
    }

    /// The same for the first run of the call `id`. Later ones may take a
    /// shortcut, because this is said only once.
    #[cold]
    pub(super) fn first_call(&mut self, id: u32, b: &Builtin, count: usize, names: &[u32], call: Span) {
        let c = &mut self.ast.calls[id as usize];
        c.fresh = false;
        c.quick = c.then;
        self.say_global(b, count, names, call);
    }

    /// Passes on what the parser noticed in a file that is about to run.
    #[cold]
    pub(super) fn say_notices(&mut self, notices: Vec<Notice>) {
        for Notice { kind, marks, what } in notices {
            self.say(kind, marks.clone(), 2, |engine| {
                let source = |span: Span, plus: bool| restate::expression(engine.files.sources.text(span), plus);
                match (what, &marks.place) {
                    (What::Text(text), _) => text.to_owned(),
                    (What::If, Place::Source(call)) => {
                        let modern = restate::modern_if(engine.files.sources.text(*call));
                        let modern = modern.map_or(String::new(), |text| format!("Suggestion: {text}\n\n"));
                        format!(
                            "The Sass if() syntax is deprecated in favor of the modern CSS syntax.\n\n{modern}More \
                             info: https://sass-lang.com/d/if-function"
                        )
                    }
                    (What::If, _) => unreachable!(),
                    (What::Prefixed(function, then, text), place) => {
                        let parts = engine.ast.parts(text).iter().map(|&part| match part & EXPR {
                            0 => (false, engine.v.text(part)),
                            _ => (true, engine.files.sources.text(engine.ast.outer_span(part & !EXPR))),
                        });
                        let quoted = format!("#{{{}}}", restate::in_quotes(parts.collect()));
                        let head = format!("Vendor-prefixed {function} functions will no longer");
                        let info = "More info: https://sass-lang.com/d/function-name";
                        if then.is_empty() {
                            return format!(
                                "{head} be supported in a future release of Dart Sass. To preserve current \
                                 behavior:\n\n{quoted}\n\n{info}"
                            );
                        }
                        let Place::Source(call) = place else { unreachable!() };
                        // Dart Sass has lost the name of the first.
                        let name = match function {
                            "url()" => "null".to_owned(),
                            _ => engine.files.sources.text(*call).split('(').next().unwrap().to_ascii_lowercase(),
                        };
                        format!(
                            "{head} have special parsing in a future release of Dart Sass. Once that happens, this \
                             argument will {then}. To preserve current behavior:\n\n{name}({quoted})\n\n{info}"
                        )
                    }
                    (What::Unary(left, plus, operator, right), _) => {
                        let (left, right) = (source(left, plus), source(right, false));
                        format!(
                            "This operation is parsed as:\n\n    {left} {operator} {right}\n\nbut you may have \
                             intended it to mean:\n\n    {left} ({operator}{right})\n\nAdd a space after {operator} \
                             to clarify that it's meant to be a binary operation, or wrap\nit in parentheses to make \
                             it a unary operation. This will be an error in future\nversions of Sass.\n\nMore info \
                             and automated migrator: https://sass-lang.com/d/strict-unary"
                        )
                    }
                }
            });
        }
    }

    /// The division `e` had two numbers. That is said only once, so it is an
    /// ordinary operation from now on.
    #[cold]
    pub(super) fn say_division(&mut self, e: u32) {
        let Expr::Div(a, b) = self.ast.exprs[e as usize] else { return };
        self.ast.exprs[e as usize] = Expr::Bin(Op::Div, a, b);
        let span = self.ast.expr_spans[e as usize];
        self.say(Some(Deprecation::SlashDiv), Marks::at(span), 3, |engine| {
            let (call, calc) = restate::division(engine.files.sources.text(span), engine.ast.starts_with_plus(e));
            format!(
                "Using / for division outside of calc() is deprecated and will be removed in Dart Sass \
                 2.0.0.\n\nRecommendation: {call} or {calc}\n\nMore info and automated migrator: \
                 https://sass-lang.com/d/slash-div"
            )
        });
    }

    /// The number that `slash` stands for when it leaves the place where a
    /// slash could separate two numbers.
    #[cold]
    #[inline(never)]
    pub(super) fn say_slash(&mut self, slash: V, at: Span) -> V {
        if self.v.tell {
            let text = format!(
                "Using / for division is deprecated and will be removed in Dart Sass 2.0.0.\n\nRecommendation: \
                 {}\n\nMore info and automated migrator: https://sass-lang.com/d/slash-div",
                self.divided(slash)
            );
            self.say(Some(Deprecation::SlashDiv), Marks::at(at), hash_bytes(text.as_bytes()), |_| text);
        }
        self.v.unslash(slash)
    }

    fn divided(&self, v: V) -> String {
        let K::Slash(id) = v.k() else { return self.v.show(v) };
        let (left, right) = self.v.slash_parts(id);
        format!("math.div({}, {})", self.divided(left), self.divided(right))
    }

    /// Says it for every such number in the list of arguments `e`.
    #[cold]
    pub(super) fn say_slashes(&mut self, args: V, e: u32) {
        let values = match args.k() {
            K::List(l) => self.v.list_at(l).items().to_vec(),
            K::Map(m) => self.v.map_at(m).entries().iter().map(|e| e.value).collect(),
            _ => vec![args],
        };
        for v in values.into_iter().filter(|v| matches!(v.k(), K::Slash(_))) {
            let at = self.written_at(e);
            self.say_slash(v, at);
        }
    }

    /// `!global` made a variable.
    #[cold]
    pub(super) fn say_new_global(&mut self, name: &str, top: bool, at: Span) {
        self.say(Some(Deprecation::NewGlobal), Marks::at(at), 4 + u64::from(top), |_| {
            let start = "As of Dart Sass 2.0.0, !global assignments won't be able to declare new variables.\n\n";
            if top {
                format!(
                    "{start}Since this assignment is at the root of the stylesheet, the !global flag is\nunnecessary \
                     and can safely be removed."
                )
            } else {
                format!("{start}Recommendation: add `{name}: null` at the stylesheet root.")
            }
        });
    }

    /// The expression `e` put the color `v` in a name or a selector.
    #[cold]
    pub(super) fn say_color(&mut self, v: V, e: u32) {
        let K::Color(id) = v.k() else { return };
        let Some(name) = self.v.color_at(id).name() else { return };
        let at = self.ast.outer_span(e);
        let shown = self.v.show(v);
        self.say(None, Marks::at(at), hash_bytes(shown.as_bytes()), |engine| {
            let instead = restate::as_string(engine.files.sources.text(at));
            format!(
                "You probably don't mean to use the color value {name} in interpolation here.\nIt may end up \
                 represented as {shown}, which will likely produce invalid CSS.\nAlways quote color names when using \
                 them as strings or map keys (for example, \"{name}\").\nIf you really want to use the color value \
                 here, use '{instead}'."
            )
        });
    }

    /// Finds out where the parts of the selector of an open rule were written,
    /// for later.
    #[cold]
    pub(super) fn keep_places(&mut self, rule: u32) {
        self.sheet.watch();
        if self.said.places.iter().any(|p| p.0 == rule) {
            return;
        }
        let places = self.run.rules.iter().rfind(|r| r.node == rule).copied().map(|open| self.places_of(open));
        self.said.places.push((rule, places.unwrap_or_default()));
    }

    /// Where the parts of the selector of a rule were written, for each
    /// `Extent`.
    fn places_of(&mut self, rule: OpenRule) -> Vec<[Span; 3]> {
        let run = &mut self.run;
        let (base, outer) = (std::mem::replace(&mut run.base, rule.base), std::mem::replace(&mut run.outer, rule.outer));
        let text = self.v.text(rule.text).to_owned();
        let places = self.sheet.selector_places(&mut self.v, rule.text).unwrap_or_default();
        let mut place = |place| self.source_of(&text, place, rule.sel, rule.stmt);
        let places = places.into_iter().map(|p| [place(p.whole), place(p.first), place(p.first_alone)]).collect();
        (self.run.base, self.run.outer) = (base, outer);
        places
    }

    /// Where a part of a selector was written: a part of that of an open rule,
    /// or of one with an `@extend`.
    fn place_of_part(&mut self, Born { node: rule, part, extent }: Born) -> Span {
        if !self.said.places.iter().any(|p| p.0 == rule) {
            if let Some(&closed) = self.said.extenders.iter().find(|r| r.node == rule) {
                let places = self.places_of(closed);
                self.said.places.push((rule, places));
            }
            self.keep_places(rule);
        }
        let places = self.said.places.iter().find(|p| p.0 == rule).map_or(&[][..], |p| &p.1);
        places.get(part as usize).map_or(Span(0, 0), |p| p[extent as usize])
    }

    /// What tells a message about a selector from others. Dart Sass repeats
    /// these messages for the next rule, except those about a single place that
    /// white space follows, because it cannot compare the other places. `now`
    /// tells the rules apart.
    fn says_again(&self, marks: &Marks, text: &str, now: usize) -> u64 {
        match marks.place {
            Place::Source(span) if marks.others.is_empty() && self.files.sources.after(span.1).starts_with([' ', '\t', '\n', '\r']) => {
                hash_bytes(text.as_bytes())
            }
            _ if marks.others.is_empty() => hash_bytes(format!("{now} {text}").as_bytes()),
            _ => self.said.seen.len() as u64,
        }
    }

    /// Warns about combinators in wrong places in the selector of a rule that
    /// ends.
    #[cold]
    pub(super) fn say_bogus(&mut self, rule: u32) -> R<()> {
        let Some((first, comments)) = self.sheet.first_in(rule) else { return Ok(()) };
        let now = self.said.seen.len();
        for BogusPart { text, kind, born } in self.sheet.bogus_parts(&mut self.v, rule)? {
            let error = "This will be an error in Dart Sass 2.0.0.\n\nMore info: https://sass-lang.com/d/bogus-combinators";
            let (start, end) = (text.starts_with(['>', '+', '~']), text.trim_end().ends_with(['>', '+', '~']));
            let place = self.place_of_part(born);
            let mut marks = Marks::at(place);
            let text = if kind == Bogus::Useless {
                format!("The selector \"{text}\" is invalid CSS. It will be omitted from the generated CSS.\n{error}")
            } else if start {
                format!("The selector \"{text}\" is invalid CSS.\n{error}")
            } else {
                debug_assert!(end);
                let hint = if comments { "\n(try converting to a //-style comment)" } else { "" };
                let other = (Place::Source(self.statement_at(first)), format!("this is not a style rule{hint}"));
                marks = Marks::with(place, "invalid selector", vec![other]);
                format!(
                    "The selector \"{text}\" is only valid for nesting and shouldn't\nhave children other than style \
                     rules. It will be omitted from the generated CSS.\n{error}"
                )
            };
            let id = self.says_again(&marks, &text, now);
            self.say(Some(Deprecation::BogusCombinators), marks, id, |_| text);
        }
        Ok(())
    }

    /// The statement whose value or block that is, or the same place if there is
    /// none.
    pub(super) fn statement_at(&self, span: Span) -> Span {
        let is = |(s, whole): &(&Stmt, &Span)| match s {
            Stmt::Decl(d) | Stmt::CustomDecl(d) | Stmt::NestedDecl(d, _) => self.ast.decls[*d as usize].span == span,
            _ => whole.0 <= span.0 && whole.1 == span.1,
        };
        self.ast.stmts.iter().zip(&self.ast.stmt_spans).find(is).map_or(span, |(_, &whole)| whole)
    }

    /// Warns about the selector around the `@extend` at `at` if it cannot
    /// extend anything.
    pub(super) fn extender(&mut self, at: Span) -> R<()> {
        // The selectors of these rules can become those of others.
        let last = self.said.extenders.last().map_or(0, |r| r.node);
        for i in self.run.rules.partition_point(|r| r.node <= last)..self.run.rules.len() {
            let rule = self.run.rules[i];
            self.said.extenders.push(rule);
            let parts = rule.sel.start as usize..(rule.sel.start + rule.sel.len) as usize;
            if self.ast.extra[parts].iter().any(|part| part & EXPR != 0) {
                self.keep_places(rule.node);
            }
        }
        self.sheet.bogus_rule().map_or(Ok(()), |rule| self.say_extender(rule, at))
    }

    #[cold]
    fn say_extender(&mut self, rule: u32, at: Span) -> R<()> {
        let now = self.said.seen.len();
        for BogusPart { text, kind, born } in self.sheet.bogus_extenders(&mut self.v, rule)? {
            let how = if kind == Bogus::Useless { "can't" } else { "shouldn't" };
            let marks = Marks::with(self.place_of_part(born), "invalid selector", vec![(Place::Source(at), "@extend rule".to_owned())]);
            let text = format!(
                "The selector \"{text}\" is invalid CSS and {how} be an extender.\nThis will be an error in Dart Sass \
                 2.0.0.\n\nMore info: https://sass-lang.com/d/bogus-combinators"
            );
            let id = self.says_again(&marks, &text, now);
            self.say(Some(Deprecation::BogusCombinators), marks, id, |_| text);
        }
        Ok(())
    }
}
