//! What a run tells the user on the way: `@warn`, `@debug` and deprecated
//! uses of the language.

use super::eval::*;
use super::watch::Watch;
use crate::program::*;
use crate::report::{Kind, Message};
use crate::sheet::{Bogus, BogusPart, Born};
use crate::values::builtins::Builtin;
use crate::values::deprecated::{Deprecation, adjacent_compounds, successor, use_instead};
use crate::values::signatures;
use crate::values::*;
use crate::vars::Vars;
use crate::{Messages, Options, restate};

/// How many warnings of a kind there are before Dart Sass only counts them.
const LIMIT: u32 = 5;

/// In `Say::number`: it has to be said again.
const GONE: u32 = NONE - 1;

/// What was said, and what a warning must not say again.
pub(super) struct Said {
    pub texts: Vec<Message>,
    /// The path, start, length and text of warnings, and a number for each. The
    /// same place in two copies of a file is one place.
    seen: Table<(u32, u32, u32, u64), u32>,
    count: u32,
    /// What the running statement said, if that is recorded. See `watch`.
    pub said: Vec<Say>,
    /// The number of that statement, and that of the last one for each warning.
    unit: u32,
    units: Vec<u32>,
    /// Calls that took a shortcut since because of what they said.
    spent: Vec<u32>,
    counts: [u32; Deprecation::NAMES.len()],
    limit: u32,
    /// What to do about each kind.
    treat: [Treat; Deprecation::NAMES.len()],
    /// Whether anyone wants to know. If not, some may still be errors.
    pub wanted: bool,
    /// Whether to leave out what is about dependencies.
    pub quiet_deps: bool,
    /// Where the parts of the selectors of some rules were written, by node.
    places: Vec<(u32, Vec<[Span; 3]>)>,
    /// The rules with an `@extend`, and those around them.
    extenders: Vec<OpenRule>,
}

/// What becomes of deprecation warnings of a kind.
#[derive(Clone, Copy, PartialEq)]
enum Treat {
    Say,
    Hush,
    Fail,
}

/// A message as the statement that said it has to repeat it.
pub(super) struct Say {
    /// NONE if it is always repeated.
    pub number: u32,
    pub kind: Option<Deprecation>,
    /// If there was a reason to make one.
    pub text: Option<Message>,
    /// Whether the result of a function brought it along.
    pub repeated: bool,
}

impl Said {
    /// Whether anything can come of a warning.
    pub fn tells(&self) -> bool {
        self.wanted || self.treat.contains(&Treat::Fail)
    }

    fn treat(&self, kind: Option<Deprecation>) -> Treat {
        kind.map_or(if self.wanted { Treat::Say } else { Treat::Hush }, |kind| self.treat[kind as usize])
    }

    /// Another statement starts, which has to say everything itself.
    pub fn start_unit(&mut self, ast: &mut Ast) {
        self.unit += 1;
        self.said.clear();
        for id in self.spent.drain(..) {
            let call = &mut ast.calls[id as usize];
            (call.fresh, call.quick) = (true, Quick::No);
        }
    }

    /// What it said, where `repeated` came with the results of functions.
    pub fn end_unit(&mut self, repeated: &mut Vec<u32>) -> Vec<Say> {
        let mut said = std::mem::take(&mut self.said);
        for number in repeated.drain(..) {
            if !said.iter().any(|s| s.number == number) {
                said.push(Say { number, kind: None, text: None, repeated: true });
            }
        }
        said
    }

    pub fn start_over(&mut self, heard: &mut [bool]) {
        heard.fill(false);
        self.counts = [0; Deprecation::NAMES.len()];
        self.texts.clear();
    }

    /// Whether everything is known that a statement has to say now.
    pub fn can_repeat(&self, vars: &Vars, said: &[Say]) -> bool {
        if said.is_empty() {
            return true;
        }
        let mut counts = self.counts;
        said.iter().all(|say| {
            if say.number == GONE || say.number != NONE && vars.recorder.heard[say.number as usize] {
                return say.number != GONE;
            }
            let shown = say.kind.is_none_or(|kind| {
                counts[kind as usize] += 1;
                counts[kind as usize] <= self.limit
            });
            !say.repeated && (say.text.is_some() || !shown)
        })
    }

    pub fn repeat(&mut self, heard: &mut [bool], said: &[Say]) {
        for say in said {
            if say.number != NONE && std::mem::replace(&mut heard[say.number as usize], true) {
                continue;
            }
            let shown = say.kind.is_none_or(|kind| {
                self.counts[kind as usize] += 1;
                self.counts[kind as usize] <= self.limit
            });
            if let Some(text) = say.text.as_ref().filter(|_| shown) {
                self.texts.push(text.clone());
            }
        }
    }

    /// What was said about places in a file that was edited does not count any
    /// more.
    pub fn forget(&mut self, url: &Option<String>, path: u32, watch: &mut Option<Box<Watch>>) {
        let mut gone = vec![false; self.count as usize];
        self.seen.retain(|key, number| {
            gone[*number as usize] = key.0 == path;
            key.0 != path
        });
        for say in watch.iter_mut().flat_map(|w| w.said()) {
            let mentions = say.text.as_ref().is_some_and(|text| text.mentions(url));
            if mentions || say.number < GONE && gone[say.number as usize] {
                say.number = GONE;
            }
        }
    }

    pub fn new(options: &Options) -> Self {
        let limit = if options.messages == Messages::All { u32::MAX } else { LIMIT };
        let wanted = options.messages != Messages::None;
        let treat = Deprecation::NAMES.map(|name| match name {
            _ if options.fatal.contains(&name) => Treat::Fail,
            _ if !wanted || options.silence.contains(&name) => Treat::Hush,
            _ => Treat::Say,
        });
        Said {
            texts: Vec::new(),
            seen: Table::default(),
            count: 0,
            said: Vec::new(),
            unit: 0,
            units: Vec::new(),
            spent: Vec::new(),
            counts: [0; Deprecation::NAMES.len()],
            limit,
            treat,
            wanted,
            quiet_deps: options.quiet_deps,
            places: Vec::new(),
            extenders: Vec::new(),
        }
    }
}

impl Engine<'_> {
    /// Everything that was said. At the end of a compile that is `done` it
    /// also says how many warnings were left out.
    pub fn messages(&mut self, done: bool) -> Vec<Message> {
        let left_out: u32 = self.said.counts.iter().map(|n| n.saturating_sub(self.said.limit)).sum();
        if done && left_out > 0 {
            let message = format!(
                "{left_out} repetitive deprecation warnings omitted.\nRun in verbose mode to see all warnings."
            );
            let (spots, calls) = (Vec::new(), Vec::new());
            self.said.texts.push(Message { kind: Kind::Warning, message, spots, calls });
        }
        std::mem::take(&mut self.said.texts)
    }

    /// Warns if the last load found its file only in the working directory.
    pub(super) fn warn_about_directory(&mut self, from: u32, path: u32) -> R<()> {
        if !self.files.is_from_working_directory(&self.v, from, path) {
            return Ok(());
        }
        let at = self.run.frames[self.run.frames.len() - 1].at;
        self.say(Some(Deprecation::FsImporterCwd), Marks::at(at), 0, |_| {
            "Using the current working directory as an implicit load path is deprecated. Either add it as an \
             explicit load path or importer, or load this stylesheet from a different URL."
                .to_owned()
        })
    }

    /// Notes the message `v` of the `@warn` at `at`.
    pub(super) fn warn(&mut self, v: V, at: Span) {
        let mut text = String::new();
        match v.k() {
            K::Str(_, id) => text.push_str(self.v.text(id)),
            // It was printed before.
            _ => drop(self.v.write(&mut text, v, Form::Css, true)),
        }
        let calls = self.trace(Some(&Place::Source(at)));
        self.say_always(Message { kind: Kind::Warning, message: text, spots: Vec::new(), calls });
    }

    /// The same for a `@debug`.
    pub(super) fn debug(&mut self, v: V, at: Span) {
        let text = match v.k() {
            K::Str(_, id) => self.v.text(id).to_owned(),
            _ => {
                let mut text = String::new();
                let _ = self.v.write(&mut text, v, Form::Inspect, true);
                text
            }
        };
        let spots = self.spots(&Marks::at(at));
        self.say_always(Message { kind: Kind::Debug, message: text, spots, calls: Vec::new() });
    }

    fn say_always(&mut self, text: Message) {
        if self.vars.recorder.on {
            self.said.said.push(Say { number: NONE, kind: None, text: Some(text.clone()), repeated: false });
        }
        self.said.texts.push(text);
    }

    /// Warns about a place in the code that is running.
    fn say(&mut self, kind: Option<Deprecation>, marks: Marks, id: u64, text: impl FnOnce(&Self) -> String) -> R<()> {
        let Place::Source(code) = marks.place else { return Ok(()) };
        self.say_from(kind, marks, code, id, text)
    }

    /// The same for the running code at `code`, unless the same was said about
    /// the place before. `id` tells apart the texts that a place can get. `text`
    /// only makes one if someone will see it.
    #[cold]
    fn say_from(
        &mut self,
        kind: Option<Deprecation>,
        marks: Marks,
        code: Span,
        id: u64,
        text: impl FnOnce(&Self) -> String,
    ) -> R<()> {
        let Place::Source(span) = marks.place else { return Ok(()) };
        if !self.v.tell || self.said.quiet_deps && self.files.sources.is_quiet(code.0) {
            return Ok(());
        }
        match (self.said.treat(kind), kind) {
            (Treat::Fail, Some(kind)) => return fatal(kind, marks, text(self)),
            (Treat::Hush, _) => return Ok(()),
            _ => {}
        }
        let (path, _, start) = self.files.sources.find(span.0);
        let new = self.said.count;
        let number = *self.said.seen.entry((path, start as u32, span.1 - span.0, id)).or_insert(new);
        self.said.count += u32::from(number == new);
        let mut say = None;
        if self.vars.recorder.on {
            self.vars.note_said(number);
            self.said.units.resize(self.said.count as usize, 0);
            if std::mem::replace(&mut self.said.units[number as usize], self.said.unit) != self.said.unit {
                self.said.said.push(Say { number, kind, text: None, repeated: false });
                say = Some(self.said.said.len() - 1);
            }
            self.vars.recorder.heard.resize(self.said.count as usize, false);
            if std::mem::replace(&mut self.vars.recorder.heard[number as usize], true) {
                return Ok(());
            }
        } else if number != new {
            return Ok(());
        }
        let Some(kind) = self.count(kind) else { return Ok(()) };
        let (spots, calls) = (self.spots(&marks), self.trace(Some(&marks.place)));
        let text = Message { kind, message: text(self), spots, calls };
        if let Some(say) = say {
            self.said.said[say].text = Some(text.clone());
        }
        self.said.texts.push(text);
        Ok(())
    }

    /// Counts a warning. None if there were enough of its kind.
    fn count(&mut self, kind: Option<Deprecation>) -> Option<Kind> {
        let Some(kind) = kind else { return Some(Kind::Warning) };
        let count = &mut self.said.counts[kind as usize];
        *count += 1;
        (*count <= self.said.limit).then(|| Kind::Deprecation(kind.name()))
    }

    /// Warns about white space missing in the selector `text` that was just
    /// read, from the template `sel` of the statement `i`. Dart Sass says this
    /// while it reads, each time, without the calls that led there and also about
    /// dependencies.
    pub(super) fn say_adjacent(&mut self, text: u32, sel: Tpl, i: u32) -> R<()> {
        for (apart, place) in self.sheet.take_adjacent() {
            let (kind, message) = (Deprecation::AdjacentCompounds, adjacent_compounds(&apart).1);
            match self.said.treat(Some(kind)) {
                Treat::Fail => {
                    return fatal(kind, Marks::at(self.source_of(self.v.text(text), place, sel, i)), message);
                }
                Treat::Hush => continue,
                Treat::Say => {}
            }
            let kind = Some(kind);
            let counted = self.count(kind);
            self.said.said.push(Say { number: NONE, kind, text: None, repeated: false });
            let Some(kind) = counted else { continue };
            let span = self.source_of(self.v.text(text), place, sel, i);
            let text = Message { kind, message, spots: self.spots(&Marks::at(span)), calls: Vec::new() };
            self.said.said.last_mut().unwrap().text = Some(text.clone());
            self.said.texts.push(text);
        }
        Ok(())
    }

    /// Passes on what a built-in function had to say about its call.
    #[inline(always)]
    pub(super) fn pass_on(&mut self, call: Span) -> R<()> {
        if self.v.said.is_empty() { Ok(()) } else { self.say_passed(call) }
    }

    #[cold]
    fn say_passed(&mut self, call: Span) -> R<()> {
        let mut said = std::mem::take(&mut self.v.said).into_iter();
        said.try_for_each(|(kind, text)| self.say(kind, Marks::at(call), hash_bytes(text.as_bytes()), |_| text))
    }

    /// Warns that a function was called by its global name, unless it has no
    /// place for these arguments: `count` by position and others by name.
    pub(super) fn say_global(&mut self, b: &Builtin, count: usize, names: &[u32], call: Span) -> R<()> {
        let Some((module, name)) = successor(b.name) else { return Ok(()) };
        let names: Vec<&str> = names.iter().map(|&n| self.v.text(n)).collect();
        if signatures::misfit(b.name, count, &names).is_none_or(|misfit| misfit.declaration.is_none()) {
            self.say(Some(Deprecation::GlobalBuiltin), Marks::at(call), hash_bytes(name.as_bytes()), |_| {
                use_instead(module, name)
            })?;
        }
        Ok(())
    }

    /// The same for the first run of the call `id`. Later ones may take a
    /// shortcut, because this is said only once.
    #[cold]
    pub(super) fn first_call(&mut self, id: u32, b: &Builtin, count: usize, names: &[u32], call: Span) -> R<()> {
        let c = &mut self.ast.calls[id as usize];
        c.fresh = false;
        c.quick = c.then;
        if self.vars.recorder.on {
            self.said.spent.push(id);
        }
        self.say_global(b, count, names, call)
    }

    /// Passes on what the parser noticed in a file that is about to run.
    pub(super) fn say_notices(&mut self, notices: &[Notice]) -> R<()> {
        for &Notice { kind, ref marks, what } in notices {
            self.say(kind, marks.clone(), 2, |engine| {
                let source = |span: Span| restate::expression(engine.files.sources.text(span));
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
                    (What::Unary(left, operator, right), _) => {
                        let (left, right) = (source(left), source(right));
                        format!(
                            "This operation is parsed as:\n\n    {left} {operator} {right}\n\nbut you may have \
                             intended it to mean:\n\n    {left} ({operator}{right})\n\nAdd a space after {operator} \
                             to clarify that it's meant to be a binary operation, or wrap\nit in parentheses to make \
                             it a unary operation. This will be an error in future\nversions of Sass.\n\nMore info \
                             and automated migrator: https://sass-lang.com/d/strict-unary"
                        )
                    }
                }
            })?;
        }
        Ok(())
    }

    /// The division `e` had two numbers.
    pub(super) fn say_division(&mut self, e: u32) -> R<()> {
        let span = self.ast.expr_spans[e as usize];
        self.say(Some(Deprecation::SlashDiv), Marks::at(span), 3, |engine| {
            let (call, calc) = restate::division(engine.files.sources.text(span));
            format!(
                "Using / for division outside of calc() is deprecated and will be removed in Dart Sass \
                 2.0.0.\n\nRecommendation: {call} or {calc}\n\nMore info and automated migrator: \
                 https://sass-lang.com/d/slash-div"
            )
        })
    }

    /// The number that `slash` stands for when it leaves the place where a
    /// slash could separate two numbers. It was written at `at`, and `code` is
    /// running.
    #[cold]
    pub(super) fn say_slash(&mut self, slash: V, at: Span, code: Span) -> R<V> {
        let text = format!(
            "Using / for division is deprecated and will be removed in Dart Sass 2.0.0.\n\nRecommendation: \
                 {}\n\nMore info and automated migrator: https://sass-lang.com/d/slash-div",
            self.divided(slash)
        );
        self.say_from(Some(Deprecation::SlashDiv), Marks::at(at), code, hash_bytes(text.as_bytes()), |_| text)?;
        Ok(self.v.unslash(slash))
    }

    fn divided(&self, v: V) -> String {
        let K::Slash(id) = v.k() else { return self.v.show(v) };
        let (left, right) = self.v.slash_parts(id);
        format!("math.div({}, {})", self.divided(left), self.divided(right))
    }

    /// Says it for every such number in the list of arguments `e`.
    pub(super) fn say_slashes(&mut self, args: V, e: u32) -> R<()> {
        let values = match args.k() {
            K::List(l) => self.v.list_at(l).items().to_vec(),
            K::Map(m) => self.v.map_at(m).entries().iter().map(|e| e.value).collect(),
            _ => vec![args],
        };
        for v in values.into_iter().filter(|v| matches!(v.k(), K::Slash(_))) {
            let at = self.written_at(e);
            self.say_slash(v, at, self.ast.expr_spans[e as usize])?;
        }
        Ok(())
    }

    /// `!global` made a variable.
    pub(super) fn say_new_global(&mut self, name: &str, top: bool, at: Span) -> R<()> {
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
        })
    }

    /// The expression `e` put the color `v` in a name or a selector.
    #[cold]
    pub(super) fn say_color(&mut self, v: V, e: u32) -> R<()> {
        let K::Color(id) = v.k() else { return Ok(()) };
        let Some(name) = self.v.color_at(id).name() else { return Ok(()) };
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
        })
    }

    /// Finds out where the parts of the selector of an open rule were written,
    /// for later.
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
        let (base, outer) =
            (std::mem::replace(&mut run.base, rule.base), std::mem::replace(&mut run.outer, rule.outer));
        let text = self.v.text(rule.text).to_owned();
        let places = self.sheet.selector_places(&mut self.v, rule.text);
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

    /// Warns about combinators in wrong places in the selector of a rule that
    /// ends.
    pub(super) fn say_bogus(&mut self, rule: u32) -> R<()> {
        let Some((first, comments)) = self.sheet.first_in(rule) else { return Ok(()) };
        for BogusPart { text, kind, born } in self.sheet.bogus_parts(&mut self.v, rule)? {
            let error =
                "This will be an error in Dart Sass 2.0.0.\n\nMore info: https://sass-lang.com/d/bogus-combinators";
            let start = text.starts_with(['>', '+', '~']);
            let place = self.place_of_part(born);
            let mut marks = Marks::at(place);
            let text = if kind == Bogus::Useless {
                format!("The selector \"{text}\" is invalid CSS. It will be omitted from the generated CSS.\n{error}")
            } else if start {
                format!("The selector \"{text}\" is invalid CSS.\n{error}")
            } else {
                let hint = if comments { "\n(try converting to a //-style comment)" } else { "" };
                let other = (Place::Source(self.statement_at(first)), format!("this is not a style rule{hint}"));
                marks = Marks::with(place, "invalid selector", vec![other]);
                format!(
                    "The selector \"{text}\" is only valid for nesting and shouldn't\nhave children other than style \
                     rules. It will be omitted from the generated CSS.\n{error}"
                )
            };
            let id = self.said.seen.len() as u64;
            self.say(Some(Deprecation::BogusCombinators), marks, id, |_| text)?;
        }
        Ok(())
    }

    /// The statement whose value or block that is, or the same place if there is
    /// none.
    pub(super) fn statement_at(&self, span: Span) -> Span {
        let is = |whole: &&Span| whole.0 <= span.0 && whole.1 == span.1;
        self.ast.stmt_spans.iter().find(is).copied().unwrap_or(span)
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

    fn say_extender(&mut self, rule: u32, at: Span) -> R<()> {
        self.vars.recorder.lost = Some("a warning about combinators");
        for BogusPart { text, kind, born } in self.sheet.bogus_extenders(&mut self.v, rule)? {
            let how = if kind == Bogus::Useless { "can't" } else { "shouldn't" };
            let marks = Marks::with(
                self.place_of_part(born),
                "invalid selector",
                vec![(Place::Source(at), "@extend rule".to_owned())],
            );
            let text = format!(
                "The selector \"{text}\" is invalid CSS and {how} be an extender.\nThis will be an error in Dart Sass \
                 2.0.0.\n\nMore info: https://sass-lang.com/d/bogus-combinators"
            );
            let id = self.said.seen.len() as u64;
            self.say_from(Some(Deprecation::BogusCombinators), marks, at, id, |_| text)?;
        }
        Ok(())
    }
}

/// A warning that has to be an error.
fn fatal<T>(kind: Deprecation, marks: Marks, message: String) -> R<T> {
    let why = format!(
        "This is only an error because you've set the {} deprecation to be fatal.\nRemove this setting if you need to \
         keep using this feature.",
        kind.name()
    );
    error_at(format!("{message}\n\n{why}"), marks)
}
