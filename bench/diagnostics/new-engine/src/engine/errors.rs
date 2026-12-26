//! Finds out where errors happened and what led there. None of this runs in a
//! compile that succeeds.

use super::eval::*;
use crate::program::*;
use crate::report::{Call, Kind, Message, Spot, Style};
use crate::sheet::{Written, find_name};
use crate::values::builtins::Builtin;
use crate::values::signatures;
use crate::values::*;

/// Where the parts of the program are that a clash is about.
pub struct ClashPlaces {
    clash: Clash,
    /// The block of each `@media` that ran, and where its last query is.
    queries: Vec<(Span, Span)>,
    /// The compound selectors of the rule in the clash: the index of the
    /// selector in the list, the text, the place, and that of the selector up to
    /// there.
    compounds: Vec<(u32, String, Span, Span)>,
}

impl ClashPlaces {
    pub fn of(clash: Clash) -> Self {
        ClashPlaces { clash, queries: Vec::new(), compounds: Vec::new() }
    }
}

impl<'a> Engine<'a> {
    /// An error with the calls that led to it.
    pub fn describe(&self, e: Error) -> Message {
        if e.unsupported {
            return Message { kind: Kind::Unsupported, message: e.message, spots: Vec::new(), calls: Vec::new() };
        }
        let calls = self.trace(e.marks.as_ref().filter(|_| !e.in_trace).map(|marks| &marks.place));
        // A list of files.
        let lines = e.message.split('\n').map(|line| match line.strip_prefix("  /") {
            Some(path) => format!("  {}", self.style.path(&format!("/{path}"))),
            None => line.to_owned(),
        });
        let message = lines.collect::<Vec<_>>().join("\n");
        Message { kind: Kind::Error, message, spots: e.marks.map_or(Vec::new(), |marks| self.spots(&marks)), calls }
    }

    /// The places that a message is about.
    pub(super) fn spots(&self, marks: &Marks) -> Vec<Spot> {
        let spot = |place: &Place, label: Option<&str>| Spot::of(&self.v, &self.files.sources, place, label);
        let others = marks.others.iter().map(|(place, label)| spot(place, Some(label)));
        std::iter::once(spot(&marks.place, marks.label.as_deref())).chain(others).collect()
    }

    /// The message about an argument that is not a selector shows its text.
    pub(super) fn in_argument(&self, mut e: Box<Error>) -> Box<Error> {
        if let Some(marks @ Marks { place: place @ Place::Text { name: None, .. }, .. }) = &e.marks {
            let calls = vec![Call::at(&self.v, &self.files.sources, place, "root stylesheet".to_owned())];
            let shown = Message { kind: Kind::Error, message: e.message, spots: self.spots(marks), calls };
            // That never has colors.
            let style = Style { color: false, ..self.style.clone() };
            e.message = shown.text(&style)["Error: ".len()..].to_owned();
            e.marks = None;
        }
        e
    }

    /// The calls running now, innermost first, after a place in the last one.
    pub(super) fn trace(&self, inner: Option<&Place>) -> Vec<Call> {
        let frames = &self.run.frames;
        let member = |i: usize| match i.checked_sub(1).map(|i| frames[i].runs) {
            None => "root stylesheet".to_owned(),
            Some(Member::Callable(name)) => format!("{}()", self.v.text(name)),
            Some(Member::Content) => "@content".to_owned(),
            Some(Member::Use) => "@use".to_owned(),
            Some(Member::Forward) => "@forward".to_owned(),
            Some(Member::Import) => "@import".to_owned(),
            Some(Member::Meta(name)) => format!("{name}()"),
        };
        let call = |place: &Place, i: usize| Call::at(&self.v, &self.files.sources, place, member(i));
        let outer = (0..frames.len()).rev().map(|i| call(&Place::Source(frames[i].at), i));
        inner.map(|place| call(place, frames.len())).into_iter().chain(outer).collect()
    }

    /// Places an error at the last load.
    pub(super) fn at_load(&self, mut e: Box<Error>) -> Box<Error> {
        if let (None, None, None, Some(frame)) = (&e.marks, &e.clash, &e.misfit, self.run.frames.last()) {
            e = located(e, frame.at);
            e.in_trace = true;
        }
        e
    }

    /// The same for a file whose CSS is printed again here.
    pub(super) fn at_print(&self, mut e: Box<Error>) -> Box<Error> {
        if let Some(Marks { place: Place::Source(span), .. }) = &mut e.marks {
            *span = self.statement_at(*span);
        }
        self.at_load(e)
    }

    /// The same for a clash with an earlier load of the same file.
    pub(super) fn at_loads(&self, e: Box<Error>, others: Vec<(Place, String)>) -> Box<Error> {
        let mut e = self.at_load(e);
        if let (false, Some(marks)) = (others.is_empty(), &mut e.marks) {
            marks.label = Some("new load".to_owned());
            marks.others = others;
        }
        e
    }

    /// The selector `text` of the rule that is the statement `i` failed. If a
    /// parent is to blame, only `in_parent` finds the place.
    pub(super) fn in_selector(&mut self, mut e: Box<Error>, text: u32, sel: Tpl, i: u32) -> Box<Error> {
        let Some(misfit) = &mut e.misfit else { return self.in_template(e, sel, i) };
        misfit.rule = self.sheet.parent_node();
        let (text, child) = (self.v.text(text), self.v.text(misfit.child));
        let start = find_name(text, child);
        let place = self.source_of(text, (start, start + child.len()), sel, i);
        e.others = Some(("outer selector", vec![(Place::Source(place), "parent selector".to_owned())]));
        e
    }

    /// Notes where the last query of the `@media` with this block is.
    pub(super) fn note_query(&mut self, text: u32, query: Tpl, block: Span, i: u32) {
        let text = self.v.text(text);
        let last = text.rsplit(',').next().unwrap().trim();
        let start = last.as_ptr() as usize - text.as_ptr() as usize;
        let mut place = self.source_of(text, (start, start + last.len()), query, i);
        // After an expression, places in the text are off by one.
        place.1 = place.0 + self.files.sources.text(place).trim_end().len() as u32;
        self.clash.as_mut().unwrap().queries.push((block, place));
    }

    /// Notes where the compound selectors of the rule that was just opened are,
    /// if the clash is about that one.
    pub(super) fn note_compounds(&mut self, text: u32, sel: Tpl, i: u32) {
        let Against::Rule(node, _) = self.clash.as_ref().unwrap().clash.against else { return };
        if node != self.sheet.rule_node() {
            return;
        }
        let text = self.v.text(text);
        let mut found: Vec<(u32, usize, usize)> = Vec::new();
        let (mut depth, mut part, mut start) = (0, 0, 0);
        for (at, c) in text.char_indices().chain([(text.len(), ',')]) {
            depth += i32::from(matches!(c, '(' | '[')) - i32::from(matches!(c, ')' | ']'));
            if depth > 0 || !matches!(c, ' ' | '\t' | '\n' | '\r' | ',' | '>' | '+' | '~') {
                continue;
            }
            if at > start {
                found.push((part, start, at));
            }
            start = at + 1;
            part += u32::from(c == ',');
        }
        for (k, &(part, start, end)) in found.iter().enumerate() {
            let place = self.source_of(text, (start, end), sel, i);
            // The end of it with the combinators after it.
            let to = found.get(k + 1).map_or(text.len(), |next| next.1);
            let to = text[..to].trim_end_matches(|c: char| c == ',' || c.is_ascii_whitespace()).len();
            let first = found.iter().find(|f| f.0 == part).unwrap().1;
            let up_to = self.source_of(text, (first, to), sel, i);
            self.clash.as_mut().unwrap().compounds.push((part, text[start..end].to_owned(), place, up_to));
        }
    }

    /// Finds the places of a clash between an `@extend` and what it extends.
    pub(super) fn place_clash(&mut self, mut e: Box<Error>) -> Box<Error> {
        let ClashPlaces { clash, queries, compounds } = self.clash.take().unwrap();
        let last_query = |block: Span| queries.iter().rfind(|q| q.0 == block).map_or(Span(0, 0), |q| q.1);
        let (about, media) = self.sheet.place_of(Step::Extend(clash.about));
        let media = media.map_or(Span(0, 0), last_query);
        let (label, others) = match clash.against {
            Against::Extend(first) => {
                let (first, its_media) = self.sheet.place_of(Step::Extend(first));
                let its_media = its_media.map_or(Span(0, 0), last_query);
                let others = [
                    (media, "second extension @media"),
                    (first, "first extension"),
                    (its_media, "first extension @media"),
                ];
                ("second extension", others.to_vec())
            }
            Against::Rule(node, known) => {
                let target = self.sheet.target(&self.v, clash.about);
                let has = |c: &str| {
                    c.match_indices(target).any(|(i, _)| !c[i + target.len()..].bytes().next().is_some_and(is_name))
                };
                let near: Vec<_> = compounds.iter().filter(|c| known.is_none_or(|k| k.0 == c.0)).collect();
                let found = near
                    .iter()
                    .find(|c| has(&c.1))
                    .or(near.first())
                    .map_or(Span(0, 0), |c| if c.1 == target { c.2 } else { c.3 });
                let mut others = vec![(media, "extension @media"), (found, "extended selector")];
                let mut around = self.sheet.place_of(Step::Rule(node)).1;
                if let Some((_, by)) = known {
                    around = self.sheet.place_of(Step::Extend(by)).1;
                    if let (Some(first), Some(last)) = (near.first(), near.last()) {
                        others.push((Span(first.2.0, last.2.1), "target selector"));
                    }
                }
                others.extend(around.map(|around| (last_query(around), "extended selector @media")));
                ("extension", others)
            }
        };
        // Dart Sass keeps one label for each place, the last one.
        let last = |(i, other): &(usize, &(Span, &str))| {
            others[i + 1..].iter().all(|o| o.0 != other.0 || o.1 == "target selector")
        };
        let others =
            others.iter().enumerate().filter(last).map(|(_, o)| (Place::Source(o.0), o.1.to_owned())).collect();
        e.clash = None;
        e.marks = Some(Marks::with(about, label, others));
        e
    }

    /// An error reached the rule `node`, which is the statement `i` with this
    /// selector. If that is to blame, this finds out which part.
    pub(super) fn in_parent(&mut self, mut e: Box<Error>, node: u32, text: u32, sel: Tpl, i: u32) -> Box<Error> {
        let Some(misfit) = e.misfit.as_mut().filter(|misfit| misfit.rule == node) else { return e };
        let (parent, parts) = self.sheet.written_parts(node);
        match parts[misfit.parent] {
            Written::Parent(i) => (misfit.rule, misfit.parent) = (parent.unwrap(), i),
            Written::Own(k) => {
                let part = self.sheet.selector_places(&mut self.v, text)[k];
                let place = if misfit.simple { part.simple } else { part.compound };
                e.misfit = None;
                let place = self.source_of(self.v.text(text), place, sel, i);
                return located(e, place);
            }
        }
        e
    }

    /// Where a part of the text of a template was written.
    pub(super) fn source_of(&mut self, text: &str, (start, end): (usize, usize), t: Tpl, i: u32) -> Span {
        let e = error_in::<()>(text, start, end, "").unwrap_err();
        let tell = self.v.tell;
        let e = self.in_template(e, t, i);
        self.v.tell = tell;
        match e.marks {
            Some(Marks { place: Place::Source(span), .. }) => span,
            _ => Span(0, 0),
        }
    }

    /// Finds where the text of an error comes from: the template `t` of the
    /// statement `i`. It evaluates the template again, piece by piece.
    pub(super) fn in_template(&mut self, mut e: Box<Error>, t: Tpl, i: u32) -> Box<Error> {
        let (mut start, mut end) = match &e.marks {
            Some(Marks { place: Place::Text { name: None, start, end, .. }, .. }) => (*start, *end),
            _ => return e,
        };
        // What this evaluates has said what it had to say.
        self.v.tell = false;
        struct Piece {
            /// Where its text ends in the text of the template.
            end: usize,
            source: Span,
            /// The expression, if it comes from one. `source` is then `#{...}`.
            expr: Option<Span>,
        }
        let whole = self.ast.stmt_spans[i as usize];
        let text = self.files.sources.text(whole);
        // In the indented syntax comments are not part of a selector, and places
        // after them are off.
        let indented = self.v.text(self.files.sources.find(whole.0).0).ends_with(".sass");
        let media = text.starts_with("@media");
        let mut at = 0;
        if let Some(rest) = text.strip_prefix('@') {
            at = 1 + rest.bytes().take_while(|&c| is_name(c)).count();
            at += space(&text[at..]);
        }
        let mut without_comments = at;
        let mut pieces: Vec<Piece> = Vec::new();
        let mut done = 0;
        for k in t.start..t.start + t.len {
            let part = self.ast.extra[k as usize];
            if part & EXPR == 0 {
                let piece = self.v.text(part);
                // Comments and the space around them are not in the template. Dart
                // Sass overlooks that in media queries.
                while !media && at < text.len() && !text[at..].starts_with(piece) {
                    let comment = text[at..].starts_with("//");
                    at += if comment { text[at..].find('\n').unwrap_or(1) } else { 1 };
                    at += (at..=text.len()).position(|i| text.is_char_boundary(i)).unwrap_or(0);
                }
                done += piece.len();
                let from = whole.0 + if indented { without_comments } else { at } as u32;
                at += piece.len();
                without_comments += piece.len();
                pieces.push(Piece { end: done, source: Span(from, from + piece.len() as u32), expr: None });
            } else {
                let span = self.ast.outer_span(part & !EXPR);
                let mark = self.v.draft();
                let _ = self.append_template(Tpl { start: k, len: 1 }, As::Css);
                done += self.v.draft() - mark;
                let open = text[..(span.0 - whole.0) as usize].rfind("#{").unwrap_or(0);
                at = (span.1 - whole.0) as usize;
                at += space(text.get(at..).unwrap_or_default()) + 1;
                without_comments = at;
                let source = Span(whole.0 + open as u32, whole.0 + at as u32);
                pieces.push(Piece { end: done, source, expr: Some(span) });
            }
        }
        // What follows up to the block belongs to a selector.
        let rest = text.get(at..).unwrap_or_default();
        let mut after = &rest[..space(rest)];
        let selector = !text.starts_with('@') || text.starts_with("@at-root");
        if !selector {
            after = "";
        } else if indented {
            after = &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()];
        }
        let newline = indented && selector;
        let after_space = ["expected selector.", "expected \")\".", "expected \"]\".", "expected more input."];
        if done == 0 || start == done && after_space.contains(&e.message.as_str()) {
            // This was read too.
            (start, end) = (done + after.len(), done + after.len());
        }
        if !after.is_empty() || newline {
            let source = whole.0 + if indented { without_comments } else { at } as u32;
            let len = after.len() + usize::from(newline);
            pieces.push(Piece { end: done + len, source: Span(source, source + len as u32), expr: None });
        }
        if pieces.is_empty() {
            let here = whole.0 + at as u32;
            e.marks = Some(Marks::at(Span(here, here)));
            return e;
        }
        let piece = |offset: usize| pieces.iter().position(|p| offset < p.end).unwrap_or(pieces.len() - 1);
        let (from, to) = (piece(start), piece(end));
        let offset = |i: usize, offset: usize| {
            let start = i.checked_sub(1).map_or(0, |i| pieces[i].end);
            pieces[i].source.0 + (offset - start) as u32
        };
        let (a, b) = (&pieces[from], &pieces[to]);
        let span = match (a.expr, b.expr) {
            (Some(a), Some(b)) => Span(a.0, b.1),
            (Some(_), None) => Span(a.source.0, offset(to, end)),
            (None, Some(_)) => Span(offset(from, start), b.source.1),
            (None, None) => Span(offset(from, start), offset(to, end)),
        };
        // Dart Sass shows the text too where its parser stopped.
        let show = start == end && a.expr.is_some();
        let text = e.marks.take().map(|marks| marks.place).filter(|_| show);
        e.marks = Some(match text {
            Some(mut text) => {
                if let Place::Text { text, .. } = &mut text {
                    // The space before the block belongs to it.
                    text.push_str(after);
                }
                Marks::with(span, "", vec![(text, "error in interpolated output".to_owned())])
            }
            None if span.0 == span.1 && expects(&e.message) => {
                let source = self.files.sources.before(span).as_bytes();
                let at = span.0 - (source.len() - before_newlines(source, source.len())) as u32;
                Marks::at(Span(at, at))
            }
            None => Marks::at(span),
        });
        e
    }

    /// An item of a list could not be printed. Dart Sass evaluates the whole
    /// list before it finds that out, so other items may fail first or warn.
    pub(super) fn evaluate_rest(&mut self, e: Box<Error>, list: ListExpr, from: u32) -> Box<Error> {
        if is_unprintable(&e) {
            for i in from..list.len {
                if let Err(other) = self.expr(self.ast.extra[(list.start + i) as usize]) {
                    return other;
                }
            }
        }
        e
    }

    /// Prints a declaration without the value, which is not valid in CSS. That
    /// only matters if the declaration turns out to be part of the output.
    pub(super) fn unprintable(&mut self, e: Box<Error>, d: Decl, mark: usize, name_end: usize) -> R<()> {
        let invalid = is_unprintable(&e);
        let e = located(e, self.ast.outer_span(d.value));
        if !invalid {
            return Err(e);
        }
        self.v.cut_draft(name_end);
        self.print_declaration(mark, name_end, ": ", d.span);
        self.sheet.invalidate(e);
        Ok(())
    }

    /// Places the error of an `@error` at the call that led to it.
    pub(super) fn thrown_by(&self, mut e: Box<Error>, call: Span) -> Box<Error> {
        if std::mem::take(&mut e.thrown) {
            e.marks = Some(Marks::at(call));
            e.in_trace = true;
        }
        e
    }

    /// An error about a call that does not fit what it calls.
    pub(super) fn misfit<T>(&self, message: impl Into<String>, call: Span, id: u32) -> R<T> {
        let decl = &self.ast.callables[id as usize];
        let (params, whole) = (decl.params_span, self.files.sources.before(decl.params_span));
        // The name belongs to it if there is one right before.
        let name = whole.trim_end().rsplit(|c: char| c.is_ascii() && !is_name(c as u8)).next().unwrap();
        let mut from = params.0;
        if name.starts_with(|c: char| !c.is_ascii_digit() && c != '-') {
            from -= (whole.len() - whole.trim_end().len() + name.len()) as u32;
        }
        let to = from + self.files.sources.text(Span(from, params.1)).trim_end().len() as u32;
        let others = vec![(Place::Source(Span(from, to)), "declaration".to_owned())];
        error_at(message, Marks::with(call, "invocation", others))
    }

    /// The name of a parameter as its declaration spells it.
    pub(super) fn parameter_name(&self, id: u32, sym: u32) -> &'a str {
        let params = self.files.sources.text(self.ast.callables[id as usize].params_span);
        let end = |p: &str| p.bytes().position(|c| !is_name(c)).unwrap_or(p.len());
        let mut names = params.split('$').skip(1).map(|p| &p[..end(p)]);
        names.find(|name| name.replace('_', "-") == self.v.text(sym)).unwrap_or(self.v.text(sym))
    }

    /// Whether a built-in function got a name that it has no use for.
    pub(super) fn has_leftover(&self, b: &Builtin, count: usize, names: &[u32]) -> bool {
        let names: Vec<&str> = names.iter().map(|&n| self.v.text(n)).collect();
        signatures::leftover(b.name, count, &names).is_some()
    }

    /// Places the error of a built-in function at its call. Arguments that do
    /// not fit matter more than what the function found, because Dart Sass
    /// checks them first.
    pub(super) fn builtin_failed(
        &self,
        mut e: Box<Error>,
        b: &Builtin,
        count: usize,
        names: &[u32],
        at: Span,
    ) -> Box<Error> {
        if e.marks.is_some() {
            return e;
        }
        let names: Vec<&str> = names.iter().map(|&n| self.v.text(n)).collect();
        let leftover = || signatures::leftover(b.name, count, &names).filter(|_| e.unsupported);
        if let Some(misfit) = signatures::misfit(b.name, count, &names).or_else(leftover) {
            e.unsupported = false;
            e.message = misfit.message;
            e.marks = misfit.declaration.map(|(module, text)| {
                let start = "@function ".len();
                let place = Place::Text {
                    name: Some(module).filter(|m| !m.is_empty()),
                    text: format!("@function {text} {{"),
                    start,
                    end: start + text.len(),
                };
                Marks::with(at, "invocation", vec![(place, "declaration".to_owned())])
            });
        }
        located(e, at)
    }

    /// Places an error about numbers that do not go together at those numbers.
    pub(super) fn calculation_failed(&self, mut e: Box<Error>, args: &Args, values: &[V]) -> Box<Error> {
        let at = |i: usize| self.ast.outer_span(self.ast.extra[args.start as usize + i]);
        if e.message.ends_with("isn't compatible with CSS calculations.") {
            let i = values.iter().position(|v| matches!(v.k(), K::Num(u, _) if u >= UNIT_COMPLEX));
            e.marks = i.map(|i| Marks::at(at(i)));
        }
        if e.message.ends_with(" are incompatible.") {
            let pair = |i: usize| {
                Some((i, (i + 1..values.len()).find(|&j| self.v.never_compatible_values(values[i], values[j]))?))
            };
            e.marks = (0..values.len()).find_map(pair).map(|(i, j)| {
                let other = (Place::Source(at(j)), self.v.show(values[j]));
                Marks::with(at(i), &self.v.show(values[i]), vec![other])
            });
        }
        e
    }

    /// Places an error about a map whose keys start at `start` in `extra`.
    #[cold]
    pub(super) fn duplicate_key(&self, mut e: Box<Error>, start: u32, values: &[V]) -> Box<Error> {
        let keys: Vec<V> = values.iter().step_by(2).copied().collect();
        let at = |i: usize| self.ast.outer_span(self.ast.extra[start as usize + i * 2]);
        let pair = (0..keys.len()).find_map(|i| Some((i, keys[..i].iter().position(|&k| self.v.eq(k, keys[i]))?)));
        if let Some((second, first)) = pair {
            let others = vec![(Place::Source(at(first)), "first key".to_owned())];
            e.marks = Some(Marks::with(at(second), "second key", others));
        }
        e
    }
}

/// Whether the error is that a value has no CSS, which was found on printing.
/// One from inside of a function already has a place.
fn is_unprintable(e: &Error) -> bool {
    e.marks.is_none() && e.message.ends_with("isn't a valid CSS value.")
}
