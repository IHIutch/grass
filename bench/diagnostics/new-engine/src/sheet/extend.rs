//! `@extend`, replayed at the end over the rules that can change.
//!
//! While the stylesheet runs, `@extend` only writes a log entry. At the end
//! the log and the rules are replayed in source order, but only for rules
//! that mention an extended selector; no other rule can be affected.
//!
//! A complex selector here is a list of compounds and combinators, each a
//! number; two compounds in a row mean the descendant combinator. A compound is
//! a list of places. Dart Sass goes by where a selector was written in some
//! decisions: nested rules share the simple selectors of the rule around them,
//! and each of them has the specificity of the selector that first extended
//! something with it. So each simple selector that was written has a place of
//! its own.

use std::collections::VecDeque;

use super::modules::ModuleGraph;
use super::out::{Kind, Out};
use super::pieces::Piece;
use super::sel::*;
use crate::values::*;

/// New selectors by the first node of a rule.
pub type Changed = Table<u32, u32>;

/// One `@extend` as it ran.
#[derive(Clone, Copy)]
struct Extend {
    /// Its place in the list of all.
    number: u32,
    /// Rules before this node existed when the `@extend` ran.
    at: u32,
    /// The first output node of the rule that contains it.
    rule: u32,
    module: u32,
    target: u32,
    optional: bool,
    /// Text of the media queries around it, and their block.
    media: Option<(u32, Span)>,
    span: Span,
}

/// What a replay does, and by simple selector whether it is extended.
pub struct Steps {
    all: Vec<One>,
    targets: Vec<bool>,
}

enum One {
    Rule { node: u32, module: u32 },
    Extend(Extend),
}

impl Steps {
    pub fn rules(&self) -> impl Iterator<Item = u32> + '_ {
        self.all.iter().filter_map(|one| if let One::Rule { node, .. } = one { Some(*node) } else { None })
    }
}

/// How a rule came to its selector.
#[derive(Clone, Copy)]
struct Nested {
    node: u32,
    /// What was written, and the rule around it.
    selector: u32,
    parent: u32,
    implicit: bool,
}

/// A simple selector where it was written.
struct Spot {
    /// Its number in the table of selectors, and what is there.
    id: u32,
    simple: Simple,
    /// Its argument, if that is a selector.
    inner: Vec<Cx>,
}

/// A complex selector.
#[derive(Clone, Copy)]
struct Cx {
    id: u32,
    line_break: bool,
    /// Tells it from equal ones, except for copies. See `born`.
    me: u32,
}

/// What puts `extender` in the place of a target.
#[derive(Clone, Copy)]
struct Ext {
    extender: Cx,
    media: u32,
    optional: bool,
    /// The `@extend` rules behind this that must find their target, as an
    /// index into `origins`, or NONE. Two merged rules count as optional, but
    /// each must still match by itself.
    origin: u32,
    /// The `@extend` it comes from.
    by: u32,
    /// Stands for the selector being extended itself.
    itself: bool,
}

/// The extensions of each target in the order they were added.
type Sources = Table<u32, Vec<Ext>>;

/// Lists of numbers. Each has a number too, and equal ones share another.
#[derive(Default)]
struct Lists {
    data: Vec<u32>,
    /// For each item what equal ones share.
    keys: Vec<u32>,
    ends: Vec<(u32, u32)>,
    same: Vec<u32>,
    /// By the hash of its keys the first list with these, or NONE. At most half
    /// of it is used.
    first: Vec<u32>,
}

impl Lists {
    fn get(&self, id: u32) -> &[u32] {
        let (start, end) = self.ends[id as usize];
        &self.data[start as usize..end as usize]
    }

    /// The simple selectors of the compounds among these tokens, without those in
    /// arguments.
    fn simples_in<'t>(&'t self, tokens: &'t [u32]) -> impl Iterator<Item = &'t u32> {
        tokens.iter().filter(|&&t| !is_comb(t)).flat_map(|&t| self.get(t))
    }

    /// `key` gives what equal items share.
    fn add(&mut self, items: &[u32], key: impl Fn(u32) -> u32) -> u32 {
        let id = self.ends.len() as u32;
        let start = self.data.len();
        self.data.extend_from_slice(items);
        self.keys.extend(items.iter().map(|&i| key(i)));
        self.ends.push((start as u32, self.data.len() as u32));
        if self.ends.len() * 2 > self.first.len() {
            self.first = vec![NONE; (self.first.len() * 2).max(256)];
            for id in (0..id).filter(|&id| self.same[id as usize] == id) {
                let at = self.place(id);
                self.first[at] = id;
            }
        }
        let at = self.place(id);
        if self.first[at] == NONE {
            self.first[at] = id;
        }
        self.same.push(self.first[at]);
        id
    }

    fn keys(&self, id: u32) -> &[u32] {
        let (start, end) = self.ends[id as usize];
        &self.keys[start as usize..end as usize]
    }

    /// Where the first list with the keys of this one stands, or could.
    fn place(&self, id: u32) -> usize {
        let keys = self.keys(id);
        let mask = self.first.len() - 1;
        let mut at = keys.iter().fold(0, |hash, &key| mix(hash, key.into())) as usize & mask;
        while self.first[at] != NONE && self.keys(self.first[at]) != keys {
            at = (at + 1) & mask;
        }
        at
    }
}

/// What is known about a complex selector. The sets are of plain simple
/// selectors, with one of 64 bits for each. One bit can stand for several, so
/// they only tell what is certainly missing.
struct Facts {
    specificity: i64,
    /// Those that a selector must contain for this one to match all it does.
    needs: u64,
    /// Those it contains. An argument like that of `:is()` can match as any.
    has: u64,
}

struct Rule {
    node: u32,
    selector: Vec<Cx>,
    media: u32,
    changed: bool,
}

/// A few selectors that extend each other can give more results than anyone can
/// wait for. Dart Sass then runs on or crashes. Bulma needs 584.
const MOST_WORK: usize = 100_000;

/// Which selectors take the place of the one that is extended.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// It and the extenders, as for `@extend`.
    Normal,
    /// The same, but only where all the targets are: `selector.extend()`.
    AllTargets,
    /// Only the extenders, and also only there: `selector.replace()`.
    Replace,
}

struct Extender<'e, 'a> {
    v: &'e mut Values<'a>,
    sels: &'e mut Sels,
    out: &'e Out,
    nested: &'e [Nested],
    mode: Mode,
    places: Vec<Spot>,
    compounds: Lists,
    complexes: Lists,
    /// By complex selector.
    facts: Vec<Facts>,
    /// By `Cx::me`: where it was written, and the module for whose rules it
    /// was, or NONE. Trimming must keep those.
    born: Vec<(Born, u32)>,
    /// By node, the selector of the rule as it was written.
    written: Table<u32, Vec<Cx>>,
    /// Whether a simple selector of the table is extended.
    targets: Vec<bool>,
    /// The rules and extensions of the module at hand, and of the others.
    module: u32,
    store: Store,
    stores: Vec<Store>,
    /// One `@extend` as `(NONE, its number)`, or two of these that were merged.
    origins: Vec<(u32, u32)>,
    /// What runs now, or None at the end, and what it changes: a rule, or
    /// the extender with this number. It is for the message about a clash.
    step: Option<Step>,
    changing: Changing,
    /// Set when Dart Sass fails with an error of its own.
    fails: bool,
    /// How many ways to combine selectors were tried.
    work: usize,
    /// A compound that nothing else equals.
    base: [u32; 1],
}

#[derive(Clone, Copy)]
enum Changing {
    Rule(u32),
    /// The `@extend` that uses it comes with it.
    Extender(u32, u32),
}

/// Extensions reach the rules of their own module and of the modules it uses,
/// so each module has its own table.
#[derive(Default)]
struct Store {
    extensions: Sources,
    /// The targets, oldest first.
    targets: Vec<u32>,
    /// Where the extension of a target by an extender is in its list.
    places: Table<(u32, u32), usize>,
    /// Simple selector to the extensions whose extender contains it.
    by_extender: Table<u32, Vec<(u32, Ext)>>,
    /// The specificity of the first extender that contains the simple selector
    /// of a place.
    source_specificity: Table<u32, i64>,
    /// Extended simple selectors, and the rules that contain each.
    containing: Table<u32, Vec<u32>>,
    rules: Vec<Rule>,
}

const CHILD: u32 = COMB | b'>' as u32;
const NEXT: u32 = COMB | b'+' as u32;
const FOLLOWING: u32 = COMB | b'~' as u32;

type Tokens = Vec<u32>;

fn is_comb(t: u32) -> bool {
    t >= COMB
}

fn adjacent_combinators(tokens: &[u32]) -> bool {
    tokens.windows(2).any(|w| is_comb(w[0]) && is_comb(w[1]))
}

/// How many items `paths` gives for these choices.
fn size<T>(choices: &[Vec<T>]) -> usize {
    choices.iter().fold(choices.len(), |n, choice| n.saturating_mul(choice.len()))
}

/// Goes to the next way to take one item from each choice. The last choice varies
/// slowest. Starts with zeros, and returns false after the last one.
fn next_path<T>(path: &mut [usize], choices: &[Vec<T>]) -> bool {
    for (at, choice) in path.iter_mut().zip(choices) {
        *at += 1;
        if *at < choice.len() {
            return true;
        }
        *at = 0;
    }
    false
}

/// Longest common subsequence, where `select` says what two items share.
fn common<T: Clone>(one: &[T], two: &[T], mut select: impl FnMut(&T, &T) -> Option<T>) -> Vec<T> {
    let width = two.len() + 1;
    let mut lengths = vec![0u32; (one.len() + 1) * width];
    let mut picks: Vec<Option<T>> = Vec::with_capacity(one.len() * two.len());
    for (i, a) in one.iter().enumerate() {
        for (j, b) in two.iter().enumerate() {
            let pick = select(a, b);
            lengths[(i + 1) * width + j + 1] = if pick.is_some() {
                lengths[i * width + j] + 1
            } else {
                lengths[(i + 1) * width + j].max(lengths[i * width + j + 1])
            };
            picks.push(pick);
        }
    }
    let (mut i, mut j) = (one.len(), two.len());
    let mut found = Vec::new();
    while i > 0 && j > 0 {
        if let Some(pick) = picks[(i - 1) * two.len() + j - 1].take() {
            found.push(pick);
            i -= 1;
            j -= 1;
        } else if lengths[i * width + j - 1] > lengths[(i - 1) * width + j] {
            j -= 1;
        } else {
            i -= 1;
        }
    }
    found.reverse();
    found
}

/// Compounds that belong together because a combinator joins them.
fn groups(tokens: &[u32]) -> VecDeque<Tokens> {
    let mut groups: VecDeque<Tokens> = VecDeque::new();
    for &t in tokens {
        match groups.back_mut() {
            Some(last) if is_comb(t) || is_comb(*last.last().unwrap()) => last.push(t),
            _ => groups.push_back(vec![t]),
        }
    }
    groups
}

/// The groups before `done`, in both orders if both queues have some.
fn chunks(
    one: &mut VecDeque<Tokens>,
    two: &mut VecDeque<Tokens>,
    mut done: impl FnMut(&VecDeque<Tokens>) -> bool,
) -> Vec<Tokens> {
    let mut take = |queue: &mut VecDeque<Tokens>| {
        let mut chunk = Vec::new();
        while !done(queue) {
            chunk.extend(queue.pop_front().unwrap());
        }
        chunk
    };
    let (a, b) = (take(one), take(two));
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Vec::new(),
        (true, false) => vec![b],
        (false, true) => vec![a],
        (false, false) => vec![[&a[..], &b[..]].concat(), [&b[..], &a[..]].concat()],
    }
}

impl<'e, 'a> Extender<'e, 'a> {
    /// Without any `@extend`.
    fn new(v: &'e mut Values<'a>, sels: &'e mut Sels, out: &'e Out, nested: &'e [Nested], mode: Mode) -> Self {
        let base = sels.simple(v, "%", SimpleKind::Placeholder, NONE);
        let mut x = Extender {
            v,
            sels,
            out,
            nested,
            mode,
            places: Vec::new(),
            compounds: Lists::default(),
            complexes: Lists::default(),
            facts: Vec::new(),
            born: Vec::new(),
            written: Table::default(),
            targets: Vec::new(),
            module: 0,
            store: Store::default(),
            stores: Vec::new(),
            origins: Vec::new(),
            step: None,
            changing: Changing::Rule(NONE),
            fails: false,
            work: 0,
            base: [0],
        };
        x.place(base, Vec::new());
        x
    }

    /// The result, unless it is not complete.
    fn done<T>(&self, result: R<T>) -> R<T> {
        if self.work > MOST_WORK {
            return unsupported("an @extend that gives this many selectors");
        }
        if self.fails { unsupported("an @extend that Dart Sass fails at") } else { result }
    }

    // ---- simple selectors -----------------------------------------------

    fn simple(&self, s: u32) -> Simple {
        self.places[s as usize].simple
    }

    fn text(&self, s: u32) -> &'a str {
        self.sels.simple_text(self.v, self.places[s as usize].id)
    }

    /// The selector in its argument.
    fn argument(&self, s: u32) -> Option<&Vec<Cx>> {
        Some(&self.places[s as usize].inner).filter(|list| !list.is_empty())
    }

    fn has_argument_list(&self, s: u32) -> bool {
        self.argument(s).is_some()
    }

    /// The number that all equal ones share.
    fn key(&self, s: u32) -> u32 {
        self.simple(s).same
    }

    fn same(&self, one: u32, two: u32) -> bool {
        self.key(one) == self.key(two)
    }

    fn has(&self, compound: &[u32], s: u32) -> bool {
        compound.iter().any(|&other| self.same(other, s))
    }

    fn same_complex(&self, one: Cx, two: Cx) -> bool {
        self.complexes.same[one.id as usize] == self.complexes.same[two.id as usize]
    }

    fn kind(&self, s: u32) -> SimpleKind {
        self.simple(s).kind
    }

    fn is_pseudo(&self, s: u32) -> bool {
        matches!(self.kind(s), SimpleKind::PseudoClass | SimpleKind::PseudoElement)
    }

    /// The name of a pseudo selector without colons and argument.
    fn name(&self, s: u32) -> &'a str {
        let name = self.text(s).trim_start_matches(':');
        &name[..find_byte(b'(', name.as_bytes())]
    }

    fn is_host(&self, s: u32) -> bool {
        self.kind(s) == SimpleKind::PseudoClass && matches!(self.name(s), "host" | "host-context")
    }

    fn simple_specificity(&self, s: u32) -> i64 {
        match self.kind(s) {
            SimpleKind::Universal => 0,
            SimpleKind::Type | SimpleKind::PseudoElement => 1,
            SimpleKind::Id => 1_000_000,
            _ => {
                let inner =
                    || self.places[s as usize].inner.iter().map(|c| self.facts[c.id as usize].specificity).max();
                match (inner(), unvendor(self.name(s))) {
                    (Some(_), "where") => 0,
                    (Some(most), "is" | "not" | "has" | "matches") => most,
                    (Some(most), "nth-child" | "nth-last-child") => 1000 + most,
                    _ => 1000,
                }
            }
        }
    }

    // ---- conversion -----------------------------------------------------

    /// A new place for a simple selector of the table.
    fn place(&mut self, id: u32, inner: Vec<Cx>) -> u32 {
        store(&mut self.places, Spot { id, simple: self.sels.simple_at(id), inner })
    }

    /// The simple selector `s` with another argument.
    fn place_with(&mut self, s: u32, inner: Vec<Cx>) -> u32 {
        let list = self.add_list(&inner);
        let id = self.sels.simple_with(self.v, self.places[s as usize].id, list);
        self.place(id, inner)
    }

    fn new_me(&mut self, born: Born) -> u32 {
        store(&mut self.born, (born, NONE))
    }

    /// The next number for a complex selector made from `of`.
    fn next(&mut self, of: u32) -> u32 {
        self.new_me(self.born[of as usize].0)
    }

    /// The same for one that Dart Sass takes only the first compound of `of`
    /// for in messages.
    fn next_first(&mut self, of: u32, extent: Extent) -> u32 {
        self.new_me(Born { extent, ..self.born[of as usize].0 })
    }

    fn compound(&mut self, simples: &[u32]) -> u32 {
        self.compounds.add(simples, |s| self.places[s as usize].simple.same)
    }

    fn complex(&mut self, tokens: &[u32]) -> u32 {
        // Repeated `:not()` can make it more than any integer holds.
        let mut facts = Facts { specificity: 0, needs: 0, has: 0 };
        for &s in self.compounds.simples_in(tokens) {
            facts.specificity = facts.specificity.saturating_add(self.simple_specificity(s));
            if self.has_argument_list(s) {
                facts.has = u64::MAX;
                continue;
            }
            let bit = 1 << (mix(u64::from(self.key(s)), 0) >> 58);
            facts.has |= bit;
            // `*` and `*|a` match others too.
            if !matches!(self.kind(s), SimpleKind::Universal | SimpleKind::Type) {
                facts.needs |= bit;
            }
        }
        self.facts.push(facts);
        self.complexes.add(tokens, |t| if is_comb(t) { t } else { self.compounds.same[t as usize] })
    }

    /// A complex selector whose simple selectors are given one by one, as in the
    /// table of selectors.
    fn split(&mut self, simples: &[u32], line_break: bool, me: u32) -> Cx {
        let mut tokens = Vec::with_capacity(4);
        for part in simples.split_inclusive(|&t| is_comb(t)) {
            let (compound, comb) = match part.split_last() {
                Some((&last, rest)) if is_comb(last) => (rest, last),
                _ => (part, DESC),
            };
            if !compound.is_empty() {
                tokens.push(self.compound(compound));
            }
            if comb != DESC {
                tokens.push(comb);
            }
        }
        Cx { id: self.complex(&tokens), line_break, me }
    }

    /// The reverse.
    fn joined(&self, c: Cx) -> Tokens {
        let mut simples = Vec::new();
        for &t in self.complexes.get(c.id) {
            if is_comb(t) {
                simples.push(t);
                continue;
            }
            if simples.last().is_some_and(|&last| !is_comb(last)) {
                simples.push(DESC);
            }
            simples.extend_from_slice(self.compounds.get(t));
        }
        simples
    }

    /// The same with the numbers of the table of selectors.
    fn printed(&self, c: Cx) -> Tokens {
        self.joined(c).iter().map(|&t| if is_comb(t) { t } else { self.places[t as usize].id }).collect()
    }

    /// Stores a list as a selector the output can print.
    fn add_list(&mut self, list: &[Cx]) -> u32 {
        let complexes: Vec<_> = list.iter().map(|&c| (self.printed(c), c.line_break)).collect();
        self.sels.build(&complexes)
    }

    // ---- places ---------------------------------------------------------

    /// A selector list with places of its own. `node` is that of the rule it was
    /// written for, or NONE.
    fn write(&mut self, sel: u32, node: u32) -> Vec<Cx> {
        let complexes = self.sels.complexes_of(sel).to_vec();
        let mut list = Vec::with_capacity(complexes.len());
        for (part, c) in (0..).zip(complexes) {
            let mut tokens = self.sels.tokens_of(c).to_vec();
            for t in tokens.iter_mut().filter(|t| !is_comb(**t)) {
                let inner = self.sels.simple_at(*t).inner;
                let inner = if inner == NONE { Vec::new() } else { self.write(inner, NONE) };
                *t = self.place(*t, inner);
            }
            let me = self.new_me(Born { node, part, extent: Extent::Whole });
            list.push(self.split(&tokens, c.line_break, me));
        }
        list
    }

    /// The selector of the rule `node` before any `@extend`.
    fn written_at(&mut self, node: u32) -> R<Vec<Cx>> {
        if let Some(known) = self.written.get(&node) {
            return Ok(known.clone());
        }
        let sel = self.out.nodes[node as usize].a;
        let list = match self.nested.binary_search_by_key(&node, |n| n.node) {
            Err(_) => self.write(sel, node),
            Ok(i) => {
                let Nested { selector, parent, implicit, .. } = self.nested[i];
                let parents = self.written_at(parent)?;
                let own = self.write(selector, node);
                let list = self.nest(&own, &parents, implicit)?;
                let complexes = self.sels.complexes_of(sel).iter().map(|&c| self.sels.tokens_of(c));
                if !list.iter().map(|&c| self.printed(c)).eq(complexes) {
                    return unsupported("an @extend in a rule nested like this");
                }
                list
            }
        };
        self.keep(&list);
        self.written.insert(node, list.clone());
        Ok(list)
    }

    /// Notes that this is the selector of a rule as it was written.
    fn keep(&mut self, list: &[Cx]) {
        if !list.iter().all(|c| self.hidden(c.id)) {
            list.iter().for_each(|c| self.born[c.me as usize].1 = self.module);
        }
    }

    /// Whether it is or was made from one that was written for a rule of this
    /// module.
    fn is_original(&self, c: Cx) -> bool {
        self.born.get(c.me as usize).is_some_and(|b| b.1 == self.module)
    }

    /// The same as `Sels::resolve`, but it follows each part: what is combined
    /// with several parents, or what several children are combined with, was
    /// still written only once.
    fn nest(&mut self, list: &[Cx], parents: &[Cx], implicit: bool) -> R<Vec<Cx>> {
        let mut all: Vec<Vec<Cx>> = Vec::new();
        for &c in list {
            let own = self.joined(c);
            let has_parent = |x: &Self, t: u32| !is_comb(t) && x.sels.has_parent(x.places[t as usize].id);
            if !own.iter().any(|&t| has_parent(self, t)) {
                let mut nested = if implicit { Vec::with_capacity(parents.len()) } else { vec![c] };
                for &p in parents.iter().filter(|_| implicit) {
                    let tokens = [&self.joined(p)[..], &[DESC], &own].concat();
                    let me = self.next(c.me);
                    nested.push(self.split(&tokens, c.line_break || p.line_break, me));
                }
                all.push(nested);
                continue;
            }
            // Whether it is `&`, and whether it has a suffix.
            let suffix =
                |x: &Self, t: u32| (!is_comb(t) && x.kind(t) == SimpleKind::Parent).then(|| x.text(t).len() > 1);
            if own.len() == 1 && suffix(self, own[0]) == Some(false) {
                all.push(parents.to_vec());
                continue;
            }
            let mut results = vec![(Tokens::new(), false, NONE)];
            for part in own.split_inclusive(|&t| is_comb(t)) {
                let holds_parent = part.iter().any(|&t| has_parent(self, t));
                let first = results[0].2 == NONE && holds_parent;
                let me = if first { self.next_first(c.me, Extent::First) } else { c.me };
                let suffixed = suffix(self, part[0]);
                // A message about it points at the parent if it starts with `&`.
                let bare = suffixed == Some(false) && part[1..].iter().all(|&t| is_comb(t));
                let mut ways = match suffixed {
                    Some(_) => parents.iter().map(|&p| (self.joined(p), p.line_break, p.me)).collect(),
                    None => vec![(Tokens::new(), false, me)],
                };
                for (way, _, from) in &mut ways {
                    if suffixed == Some(true) {
                        let last = way.last_mut().unwrap();
                        let ids = [*last, part[0]].map(|t| self.places[t as usize].id);
                        let simple = self.sels.with_suffix(self.v, ids[0], ids[1], 0)?;
                        *last = self.place(simple, Vec::new());
                    }
                    for &t in &part[usize::from(suffixed.is_some())..] {
                        way.push(if has_parent(self, t) {
                            let inner = self.places[t as usize].inner.clone();
                            let inner = self.nest(&inner, parents, false)?;
                            self.place_with(t, inner)
                        } else {
                            t
                        });
                    }
                    *from = if bare { *from } else { me };
                }
                let mut longer = Vec::with_capacity(results.len() * ways.len());
                for (tokens, line_break, from) in &results {
                    for (way, breaks, way_from) in &ways {
                        let from = match *from {
                            NONE => *way_from,
                            from if holds_parent => from,
                            _ => me,
                        };
                        longer.push(([&tokens[..], way].concat(), *line_break || *breaks, from));
                    }
                }
                results = longer;
            }
            let mut done = Vec::with_capacity(results.len());
            for (tokens, line_break, from) in results {
                let me = self.next(from);
                done.push(self.split(&tokens, line_break, me));
            }
            all.push(done);
        }
        // The first result of each, then the second of each, and so on.
        let most = all.iter().map(Vec::len).max().unwrap_or(0);
        Ok((0..most).flat_map(|round| all.iter().filter_map(move |a| a.get(round))).copied().collect())
    }

    // ---- unification ----------------------------------------------------

    /// The compound that matches what both match, if any.
    fn unify(&mut self, one: &[u32], two: &[u32]) -> Option<Tokens> {
        let mut result = one.to_vec();
        // Pseudo-classes after a pseudo-element belong to that element.
        let mut after = Vec::new();
        let mut element = false;
        for &s in two {
            if element && self.is_pseudo(s) {
                after = self.unify_simple(s, after)?;
            } else {
                element |= self.kind(s) == SimpleKind::PseudoElement;
                result = self.unify_simple(s, result)?;
            }
        }
        result.extend(after);
        Some(result)
    }

    fn unify_simple(&mut self, s: u32, mut compound: Tokens) -> Option<Tokens> {
        let kind = self.kind(s);
        let first = compound.first().map(|&f| self.kind(f));
        let lone_host = compound.len() == 1 && self.is_host(compound[0]);
        match kind {
            SimpleKind::Type | SimpleKind::Universal => {
                match first {
                    Some(SimpleKind::Universal | SimpleKind::Type) => compound[0] = self.unify_names(s, compound[0])?,
                    _ if kind == SimpleKind::Universal && lone_host => return None,
                    _ if kind == SimpleKind::Type || !matches!(self.qualified(s).0, None | Some("*")) => {
                        compound.insert(0, s)
                    }
                    _ => {}
                }
                Some(compound)
            }
            SimpleKind::PseudoClass | SimpleKind::PseudoElement => {
                let host = self.is_host(s);
                if compound.len() == 1 && (first == Some(SimpleKind::Universal) || lone_host && !host) {
                    return self.unify_simple(compound[0], vec![s]);
                }
                if host && !compound.iter().all(|&c| self.is_host(c) || self.has_argument_list(c)) {
                    return None;
                }
                if self.has(&compound, s) {
                    return Some(compound);
                }
                match compound.iter().position(|&c| self.kind(c) == SimpleKind::PseudoElement) {
                    Some(_) if kind == SimpleKind::PseudoElement => return None,
                    Some(at) => compound.insert(at, s),
                    None => compound.push(s),
                }
                Some(compound)
            }
            _ => {
                if kind == SimpleKind::Id
                    && compound.iter().any(|&c| self.kind(c) == SimpleKind::Id && !self.same(c, s))
                {
                    return None;
                }
                if compound.len() == 1 && (first == Some(SimpleKind::Universal) || lone_host) {
                    return self.unify_simple(compound[0], vec![s]);
                }
                if !self.has(&compound, s) {
                    let at = compound.iter().position(|&c| self.is_pseudo(c)).unwrap_or(compound.len());
                    compound.insert(at, s);
                }
                Some(compound)
            }
        }
    }

    /// The namespace and name of a type or universal selector.
    fn qualified(&self, simple: u32) -> (Option<&'a str>, &'a str) {
        namespace_and_name(self.text(simple))
    }

    /// The same for two type or universal selectors.
    fn unify_names(&mut self, one: u32, two: u32) -> Option<u32> {
        let either = |a, b, any| if a == b || b == any { Some(a) } else { Some(b).filter(|_| a == any) };
        let ((namespace, name), (other, other_name)) = (self.qualified(one), self.qualified(two));
        let namespace = either(namespace, other, Some("*"))?;
        let name = either(Some(name), Some(other_name), Some("*"))??;
        let kind = if name == "*" { SimpleKind::Universal } else { SimpleKind::Type };
        let text = namespace.map_or(name.to_owned(), |namespace| format!("{namespace}|{name}"));
        let unified = self.sels.simple(self.v, &text, kind, NONE);
        Some(self.place(unified, Vec::new()))
    }

    fn unify_ids(&mut self, one: u32, two: u32) -> Option<u32> {
        let (one, two) = (self.compounds.get(one).to_vec(), self.compounds.get(two).to_vec());
        let unified = self.unify(&one, &two)?;
        Some(self.compound(&unified))
    }

    /// Complex selectors that match what all of `complexes` match.
    fn unify_complex(&mut self, mut complexes: Vec<Tokens>) -> Option<Vec<Tokens>> {
        if complexes.len() == 1 {
            return Some(complexes);
        }
        if complexes.iter().any(|c| self.is_useless(c)) {
            return None;
        }
        let mut base: Option<u32> = None;
        let (mut leading, mut trailing) = (None, None);
        for complex in &mut complexes {
            let mut last = complex.pop()?;
            if is_comb(last) {
                trailing = Some(last);
                last = complex.pop().filter(|&t| !is_comb(t))?;
            }
            base = Some(match base {
                None => last,
                Some(base) => self.unify_ids(base, last)?,
            });
            if let [only] = complex[..] {
                if is_comb(only) {
                    leading = Some(only);
                    complex.clear();
                }
            }
        }
        complexes.retain(|c| !c.is_empty());
        if complexes.is_empty() {
            complexes.push(Vec::new());
        }
        let last = complexes.last_mut().unwrap();
        last.extend(leading);
        last.push(base.unwrap());
        last.extend(trailing);
        Some(self.weave(complexes.iter().map(|c| &c[..])))
    }

    // ---- weaving --------------------------------------------------------

    /// Every order in which the parents of nested selectors can combine.
    fn weave<'t>(&mut self, mut complexes: impl Iterator<Item = &'t [u32]>) -> Vec<Tokens> {
        let mut prefixes = vec![complexes.next().unwrap().to_vec()];
        for complex in complexes {
            // The last compound, with the combinators after it.
            let trail = complex.iter().rev().take_while(|&&t| is_comb(t)).count();
            let (complex, target) = complex.split_at(complex.len().saturating_sub(trail + 1));
            if complex.iter().all(|&t| is_comb(t)) {
                // Only the combinators that it starts with are left.
                for p in &mut prefixes {
                    p.extend_from_slice(complex);
                    p.extend_from_slice(target);
                }
                continue;
            }
            let mut next = Vec::new();
            for prefix in &prefixes {
                for mut woven in self.weave_parents(prefix, complex).unwrap_or_default() {
                    woven.extend_from_slice(target);
                    next.push(woven);
                }
            }
            prefixes = next;
        }
        prefixes
    }

    fn weave_parents(&mut self, one: &[u32], two: &[u32]) -> Option<Vec<Tokens>> {
        let lead = |t: &[u32]| t.iter().take_while(|&&t| is_comb(t)).count();
        let (lead_one, lead_two) = (lead(one), lead(two));
        let initial = merge_runs(&one[..lead_one], &two[..lead_two]);
        let mut one = one[lead_one..].to_vec();
        let mut two = two[lead_two..].to_vec();
        let last = self.final_combinators(&mut one, &mut two)?;

        match (self.root(&one), self.root(&two)) {
            (Some(a), Some(b)) => {
                let root = self.unify_ids(a, b)?;
                one[0] = root;
                two[0] = root;
            }
            // With the combinators after it.
            (Some(_), None) => drop(two.splice(..0, one[..=lead(&one[1..])].iter().copied())),
            (None, Some(_)) => drop(one.splice(..0, two[..=lead(&two[1..])].iter().copied())),
            (None, None) => {}
        }

        let mut one = groups(&one);
        let mut two = groups(&two);
        let shared = common(two.make_contiguous(), one.make_contiguous(), |a, b| {
            if self.parent_super(a, b) {
                return Some(b.clone());
            }
            if self.parent_super(b, a) {
                return Some(a.clone());
            }
            if !self.must_unify(a, b) {
                return None;
            }
            let mut unified = self.unify_complex(vec![a.clone(), b.clone()])?;
            if unified.len() == 1 { unified.pop() } else { None }
        });

        let mut choices: Vec<Vec<Tokens>> = vec![vec![initial]];
        for group in shared {
            let mut fails = false;
            choices.push(chunks(&mut one, &mut two, |queue| {
                fails |= queue.is_empty();
                queue.front().is_none_or(|front| self.parent_super(front, &group))
            }));
            self.fails |= fails;
            choices.push(vec![group]);
            one.pop_front();
            two.pop_front();
        }
        choices.push(chunks(&mut one, &mut two, VecDeque::is_empty));
        choices.extend(last);
        self.work = self.work.saturating_add(size(&choices));
        if self.work > MOST_WORK {
            return None;
        }
        choices.retain(|c| !c.is_empty());
        let (mut path, mut all) = (vec![0; choices.len()], Vec::with_capacity(choices.iter().map(Vec::len).product()));
        loop {
            let parts = path.iter().zip(&choices).flat_map(|(&i, choice)| &choice[i]);
            all.push(parts.copied().collect());
            if !next_path(&mut path, &choices) {
                return Some(all);
            }
        }
    }

    /// Takes the trailing combinators off both, with the compounds they
    /// follow, and returns the ways to combine them.
    fn final_combinators(&mut self, one: &mut Tokens, two: &mut Tokens) -> Option<Vec<Vec<Tokens>>> {
        let mut result = Vec::new();
        loop {
            let trail = |t: &Tokens| t.iter().rev().take_while(|&&t| is_comb(t)).count();
            let (n_one, n_two) = (trail(one), trail(two));
            if n_one == 0 && n_two == 0 {
                break;
            }
            let a = one.split_off(one.len() - n_one);
            let b = two.split_off(two.len() - n_two);
            if n_one > 1 || n_two > 1 {
                result.push(vec![merge_runs(&a, &b)]);
                break;
            }
            let (a, b) = (a.first().copied(), b.first().copied());
            let choice = match (a, b) {
                (Some(a), Some(b)) => {
                    let (c1, c2) = (one.pop()?, two.pop()?);
                    match (a, b) {
                        (FOLLOWING, FOLLOWING) => {
                            if self.covers(c1, c2) {
                                vec![vec![c2, FOLLOWING]]
                            } else if self.covers(c2, c1) {
                                vec![vec![c1, FOLLOWING]]
                            } else {
                                let mut all =
                                    vec![vec![c1, FOLLOWING, c2, FOLLOWING], vec![c2, FOLLOWING, c1, FOLLOWING]];
                                all.extend(self.unify_ids(c1, c2).map(|u| vec![u, FOLLOWING]));
                                all
                            }
                        }
                        (FOLLOWING, NEXT) | (NEXT, FOLLOWING) => {
                            let (following, next) = if a == FOLLOWING { (c1, c2) } else { (c2, c1) };
                            if self.covers(following, next) {
                                vec![vec![next, NEXT]]
                            } else {
                                let mut all = vec![vec![following, FOLLOWING, next, NEXT]];
                                all.extend(self.unify_ids(following, next).map(|u| vec![u, NEXT]));
                                all
                            }
                        }
                        (CHILD, NEXT | FOLLOWING) => {
                            one.extend([c1, CHILD]);
                            vec![vec![c2, b]]
                        }
                        (NEXT | FOLLOWING, CHILD) => {
                            two.extend([c2, CHILD]);
                            vec![vec![c1, a]]
                        }
                        _ => vec![vec![self.unify_ids(c1, c2)?, a]],
                    }
                }
                (Some(a), None) => {
                    let c1 = one.pop()?;
                    if a == CHILD && two.last().is_some_and(|&c2| self.covers(c2, c1)) {
                        two.pop();
                    }
                    vec![vec![c1, a]]
                }
                (None, Some(b)) => {
                    let c2 = two.pop()?;
                    if b == CHILD && one.last().is_some_and(|&c1| self.covers(c1, c2)) {
                        one.pop();
                    }
                    vec![vec![c2, b]]
                }
                (None, None) => break,
            };
            result.push(choice);
        }
        result.reverse();
        Some(result)
    }

    /// The first compound if it matches the root of a document.
    fn root(&self, tokens: &[u32]) -> Option<u32> {
        let first = *tokens.first()?;
        let is_root = !is_comb(first)
            && self.compounds.get(first).iter().any(|&s| {
                self.kind(s) == SimpleKind::PseudoClass
                    && matches!(unvendor(self.name(s)), "root" | "host" | "host-context" | "scope")
            });
        is_root.then_some(first)
    }

    /// Both contain the same id or pseudo-element, so they mean one element.
    fn must_unify(&self, one: &[u32], two: &[u32]) -> bool {
        let unique = |tokens: &[u32]| -> Vec<u32> {
            let compounds = tokens.iter().filter(|&&t| !is_comb(t));
            compounds
                .flat_map(|&t| self.compounds.get(t))
                .copied()
                .filter(|&s| matches!(self.kind(s), SimpleKind::Id | SimpleKind::PseudoElement))
                .collect()
        };
        let one = unique(one);
        !one.is_empty() && unique(two).iter().any(|&s| self.has(&one, s))
    }

    // ---- superselectors -------------------------------------------------

    /// Whether compound `one` matches everything `two` matches.
    fn covers(&self, one: u32, two: u32) -> bool {
        self.compound_super(self.compounds.get(one), self.compounds.get(two), &[])
    }

    fn compound_super(&self, one: &[u32], two: &[u32], parents: &[u32]) -> bool {
        let element = |c: &[u32]| c.iter().position(|&s| self.kind(s) == SimpleKind::PseudoElement);
        match (element(one), element(two)) {
            // Dart Sass compares lengths first, so `.a.a` does not match `.a`.
            (None, None) if one.len() > two.len() && !one.iter().chain(two).any(|&s| self.has_argument_list(s)) => {
                false
            }
            (None, None) => one.iter().all(|&s| {
                if self.has_argument_list(s) { self.pseudo_super(s, two, parents) } else { self.simple_super(s, two) }
            }),
            (Some(a), Some(b)) => {
                let same = self.same(one[a], two[b])
                    || self.has_argument_list(one[a]) && self.pseudo_super(one[a], &two[b..=b], parents);
                same && self.part_super(&one[..a], &two[..b], parents)
                    && self.part_super(&one[a + 1..], &two[b + 1..], parents)
            }
            _ => false,
        }
    }

    /// One side of a pseudo-element. No selector at all means `*`.
    fn part_super(&self, one: &[u32], two: &[u32], parents: &[u32]) -> bool {
        one.is_empty()
            || if two.is_empty() {
                one.iter().all(|&s| self.kind(s) == SimpleKind::Universal)
            } else {
                self.compound_super(one, two, parents)
            }
    }

    fn simple_super(&self, s: u32, compound: &[u32]) -> bool {
        let named = matches!(self.kind(s), SimpleKind::Universal | SimpleKind::Type);
        compound.iter().any(|&other| {
            if self.same(other, s) || named && self.name_super(s, other) {
                return true;
            }
            let Some(list) = self.argument(other) else { return false };
            // `.a` matches everything that `:is(.a.b, .a.c)` matches.
            matches!(unvendor(self.name(other)), "is" | "matches" | "where" | "any" | "nth-child" | "nth-last-child")
                && list.iter().all(|c| match *self.complexes.get(c.id) {
                    [.., last] => !is_comb(last) && self.simple_super(s, self.compounds.get(last)),
                    _ => false,
                })
        })
    }

    /// Whether a type or universal selector matches everything `other` does, if
    /// the names are enough to tell.
    fn name_super(&self, s: u32, other: u32) -> bool {
        let universal = self.kind(s) == SimpleKind::Universal;
        let (namespace, name) = self.qualified(s);
        if matches!(self.kind(other), SimpleKind::Universal | SimpleKind::Type) {
            let other = self.qualified(other);
            return (universal || name == other.1) && (namespace == Some("*") || namespace == other.0);
        }
        universal && matches!(namespace, None | Some("*"))
    }

    fn pseudo_super(&self, s: u32, compound: &[u32], parents: &[u32]) -> bool {
        let name = self.name(s);
        let list = &self.places[s as usize].inner;
        let same_name = |kind: SimpleKind| {
            compound
                .iter()
                .filter(move |&&o| self.kind(o) == kind && self.name(o) == name)
                .filter_map(|&o| self.argument(o))
        };
        match unvendor(name) {
            "matches" | "is" | "any" | "where" => {
                same_name(SimpleKind::PseudoClass).any(|other| self.list_super(list, other))
                    || list.iter().any(|c| {
                        let tokens = self.complexes.get(c.id);
                        let Some((&last, init)) = tokens.split_last() else { return false };
                        !is_comb(last) && self.complex_super(init, self.compounds.get(last), parents, compound)
                    })
            }
            "has" | "host" | "host-context" => {
                same_name(SimpleKind::PseudoClass).any(|other| self.list_super(list, other))
            }
            "slotted" => same_name(SimpleKind::PseudoElement).any(|other| self.list_super(list, other)),
            "not" => list.iter().all(|&c| {
                let last = *self.complexes.get(c.id).last().unwrap();
                let last = if is_comb(last) { &[][..] } else { self.compounds.get(last) };
                compound.iter().any(|&o| match self.kind(o) {
                    kind @ (SimpleKind::Type | SimpleKind::Id) => {
                        last.iter().any(|&s| self.kind(s) == kind && !self.same(s, o))
                    }
                    _ => {
                        self.name_of_pseudo(o) == Some(name)
                            && self.argument(o).is_some_and(|other| self.list_super(other, &[c]))
                    }
                })
            }),
            "current" => same_name(self.kind(s)).any(|other| {
                other.len() == list.len() && other.iter().zip(list).all(|(&a, &b)| self.same_complex(a, b))
            }),
            "nth-child" | "nth-last-child" => compound.iter().any(|&o| {
                self.is_pseudo(o)
                    && self.argument(o).is_some_and(|other| {
                        before_selectors(self.text(o)) == before_selectors(self.text(s)) && self.list_super(list, other)
                    })
            }),
            _ => false,
        }
    }

    fn name_of_pseudo(&self, simple: u32) -> Option<&'a str> {
        self.is_pseudo(simple).then(|| self.name(simple))
    }

    fn list_super(&self, one: &[Cx], two: &[Cx]) -> bool {
        two.iter().all(|b| one.iter().any(|a| self.super_ids(a.id, b.id)))
    }

    fn super_ids(&self, one: u32, two: u32) -> bool {
        if self.facts[one as usize].needs & !self.facts[two as usize].has != 0 {
            return false;
        }
        let (Some((&a, one)), Some((&b, two))) =
            (self.complexes.get(one).split_last(), self.complexes.get(two).split_last())
        else {
            return false;
        };
        !is_comb(a) && !is_comb(b) && self.complex_super(one, self.compounds.get(a), two, self.compounds.get(b))
    }

    /// Whether `one` as a parent matches every parent that `two` matches.
    fn parent_super(&self, one: &[u32], two: &[u32]) -> bool {
        !is_comb(one[0])
            && !is_comb(two[0])
            && one.len() <= two.len()
            && self.complex_super(one, &self.base, two, &self.base)
    }

    /// Each selector is given as its tokens before the last compound, and
    /// that compound.
    fn complex_super(&self, one: &[u32], one_last: &[u32], two: &[u32], two_last: &[u32]) -> bool {
        if adjacent_combinators(two) {
            return false;
        }
        let (mut i, mut j) = (0, 0);
        let mut previous = None;
        loop {
            let (left_one, left_two) = (one.len() + 1 - i, two.len() + 1 - j);
            if left_one > left_two {
                return false;
            }
            if left_one == 1 {
                return !two.get(j).is_some_and(|&t| is_comb(t))
                    && fits(previous, &two[j..])
                    && self.compound_super(one_last, two_last, &two[j..]);
            }
            if is_comb(one[i]) || j < two.len() && is_comb(two[j]) {
                return false;
            }
            let compound = self.compounds.get(one[i]);
            // The first compound of `two` that this one covers.
            let mut end = j + 1;
            loop {
                if end > two.len() {
                    return false;
                }
                let t = two[end - 1];
                let parents = &two[j..end - 1];
                if !is_comb(t) && self.compound_super(compound, self.compounds.get(t), parents) {
                    break;
                }
                end += 1;
            }
            if !fits(previous, &two[j..end - 1]) {
                return false;
            }
            let after_one = one.get(i + 1).copied().filter(|&t| is_comb(t));
            let after_two = two.get(end).copied().filter(|&t| is_comb(t));
            previous = after_one;
            match (after_one, after_two) {
                (Some(_), None) => return false,
                (Some(a), Some(b)) => {
                    if a == FOLLOWING && b == CHILD || a != FOLLOWING && a != b {
                        return false;
                    }
                    i += 2;
                    j = end + 1;
                }
                (None, Some(b)) => {
                    if b != CHILD {
                        return false;
                    }
                    i += 1;
                    j = end + 1;
                }
                (None, None) => {
                    i += 1;
                    j = end;
                }
            }
        }
    }

    // ---- extending ------------------------------------------------------

    /// What stands for these simple selectors themselves.
    fn itself(&mut self, simples: &[u32]) -> Ext {
        let compound = self.compound(simples);
        // It is new wherever it goes.
        let extender = Cx { id: self.complex(&[compound]), line_break: false, me: NONE };
        Ext { extender, media: NONE, optional: true, origin: NONE, by: NONE, itself: true }
    }

    fn extend_list(&mut self, list: &[Cx], new: &Sources, media: u32) -> R<Option<Vec<Cx>>> {
        let mut changed = false;
        let mut all = Vec::new();
        for &complex in list {
            match self.extend_complex(complex, new, media)? {
                Some(result) => {
                    changed = true;
                    all.extend(result);
                }
                None => all.push(complex),
            }
        }
        Ok(changed.then(|| self.trim(all, true, Self::is_original)))
    }

    fn hidden(&self, complex: u32) -> bool {
        self.compounds.simples_in(self.complexes.get(complex)).any(|&s| {
            self.kind(s) == SimpleKind::Placeholder
                || self.name_of_pseudo(s).is_some_and(|n| n != "not")
                    && self.argument(s).is_some_and(|l| l.iter().all(|c| self.hidden(c.id)))
        })
    }

    /// Applies the extensions in `new`. None if that changes nothing.
    fn extend_complex(&mut self, complex: Cx, new: &Sources, media: u32) -> R<Option<Vec<Cx>>> {
        let tokens = self.complexes.get(complex.id);
        // A selector can also change in an argument.
        let changes = |&s: &u32| self.has_argument_list(s) || new.contains_key(&self.key(s));
        if self.work > MOST_WORK || !self.compounds.simples_in(tokens).any(changes) {
            return Ok(None);
        }
        if let &[only] = tokens {
            return self.extend_only(complex, only, new, media);
        }
        let tokens = tokens.to_vec();
        let in_original = self.is_original(complex);
        let mut extended = false;
        let mut options: Vec<Vec<(Tokens, bool, u32)>> = Vec::new();
        for (i, &t) in tokens.iter().enumerate() {
            let followed = tokens.get(i + 1).is_some_and(|&t| is_comb(t));
            let ways = if is_comb(t) { None } else { self.extend_compound(t, new, media, in_original, followed)? };
            let Some(ways) = ways else {
                options.push(vec![(vec![t], false, NONE)]);
                continue;
            };
            let first = !std::mem::replace(&mut extended, true);
            let of = |c: &Cx| (self.complexes.get(c.id).to_vec(), c.line_break, c.me);
            let mut ways: Vec<_> = ways.iter().map(of).collect();
            if first && i > 0 && tokens[..i].iter().all(|&t| is_comb(t)) {
                // What the selector starts with is not something to weave.
                options.clear();
                ways.retain_mut(|(way, line_break, me)| {
                    let rest = if is_comb(way[0]) { way.strip_prefix(&tokens[..i]) } else { Some(&way[..]) };
                    let Some(rest) = rest.filter(|rest| rest.first().is_some_and(|&t| !is_comb(t))) else {
                        return false;
                    };
                    (*way, *me) = ([&tokens[..i], rest].concat(), NONE);
                    *line_break |= complex.line_break;
                    true
                });
            }
            options.push(ways);
        }
        self.work = self.work.saturating_add(size(&options));
        if !extended || self.work > MOST_WORK {
            return Ok(None);
        }
        let mut result = Vec::new();
        let mut first = true;
        let mut at = vec![0; options.len()];
        let mut more = !options.iter().any(Vec::is_empty);
        while std::mem::replace(&mut more, false) {
            let path: Vec<&(Tokens, bool, u32)> = at.iter().zip(&options).map(|(&i, choice)| &choice[i]).collect();
            let line_break = complex.line_break || path.iter().any(|p| p.1);
            // A lone part goes into the result as it is, unless it needs another
            // line break. With combinators after it only the place stays.
            let combinators = path[1..].iter().all(|p| is_comb(p.0[0]));
            let lone = Some(path[0]).filter(|p| combinators && (p.1 || !complex.line_break) && !is_comb(p.0[0]));
            let (kept, from) = match lone {
                Some(&(_, _, me)) if me != NONE => (if path.len() == 1 { me } else { NONE }, self.next(me)),
                // This is the extended selector itself.
                Some(_) => (NONE, self.next_first(complex.me, Extent::FirstAlone)),
                None => (NONE, complex.me),
            };
            for tokens in self.weave(path.iter().map(|p| &p.0[..])) {
                let me = if kept == NONE { self.next(from) } else { kept };
                if first && in_original {
                    self.born[me as usize].1 = self.module;
                }
                if first || !adjacent_combinators(&tokens) {
                    result.push(Cx { id: self.complex(&tokens), line_break, me });
                }
                first = false;
            }
            more = next_path(&mut at, &options);
        }
        Ok(Some(result))
    }

    /// The same for one that is a single compound or combinator, as most are.
    fn extend_only(&mut self, complex: Cx, token: u32, new: &Sources, media: u32) -> R<Option<Vec<Cx>>> {
        let in_original = self.is_original(complex);
        let ways = if is_comb(token) { None } else { self.extend_compound(token, new, media, in_original, false)? };
        let Some(mut ways) = ways else { return Ok(None) };
        self.work = self.work.saturating_add(ways.len());
        if self.work > MOST_WORK {
            return Ok(None);
        }
        for (i, way) in ways.iter_mut().enumerate() {
            let lone = (way.line_break || !complex.line_break) && !is_comb(self.complexes.get(way.id)[0]);
            way.me = match way.me {
                _ if !lone => self.next(complex.me),
                // This is the extended selector itself.
                NONE => self.next_first(complex.me, Extent::FirstAlone),
                me => me,
            };
            way.line_break |= complex.line_break;
            if i == 0 && in_original {
                self.born[way.me as usize].1 = self.module;
            }
        }
        let mut first = true;
        ways.retain(|way| std::mem::take(&mut first) || !adjacent_combinators(self.complexes.get(way.id)));
        Ok(Some(ways))
    }

    /// `followed` says whether a combinator comes after the compound.
    fn extend_compound(
        &mut self,
        compound: u32,
        new: &Sources,
        media: u32,
        in_original: bool,
        followed: bool,
    ) -> R<Option<Vec<Cx>>> {
        let simples = self.compounds.get(compound).to_vec();
        let mut options: Vec<Vec<Ext>> = Vec::new();
        let mut used = Vec::new();
        // Those before the first that changes stay together.
        let mut before = Some(0);
        for (i, &s) in simples.iter().enumerate() {
            let extended = self.extend_simple(s, new, media, &mut used)?;
            if extended.is_empty() {
                if before.is_none() {
                    options.push(vec![self.itself(&[s])]);
                }
                continue;
            }
            if before.take().is_some() && i > 0 {
                options.push(vec![self.itself(&simples[..i])]);
            }
            options.extend(extended);
        }
        // A single target may also be in the argument of a pseudo selector.
        let all_used = self.mode == Mode::Normal || new.len() == 1 || new.keys().all(|target| used.contains(target));
        if options.is_empty() || !all_used {
            return Ok(None);
        }
        let other_media = |e: &&Ext| e.media != NONE && e.media != media;
        if let [only] = &options[..] {
            if let Some(&ext) = only.iter().find(other_media) {
                return self.media_clash(ext);
            }
            let all = only.iter().map(|e| e.extender);
            let all: Vec<Cx> = all.filter(|c| !self.is_useless(self.complexes.get(c.id))).collect();
            return Ok(Some(all).filter(|all| !all.is_empty()));
        }
        let mut unified: Vec<Cx> = Vec::new();
        let (mut path, mut more, mut own) = (vec![0; options.len()], !options.iter().any(Vec::is_empty), Vec::new());
        while std::mem::replace(&mut more, false) {
            let original = path.iter().all(|&i| i == 0) && self.mode != Mode::Replace;
            let chosen = || path.iter().zip(&options).map(|(&i, choice)| &choice[i]);
            own.clear();
            let mut others: Vec<Tokens> = Vec::new();
            for e in chosen() {
                let tokens = self.complexes.get(e.extender.id);
                if original || e.itself {
                    own.extend_from_slice(self.compounds.get(tokens[tokens.len() - 1]));
                } else {
                    others.push(tokens.to_vec());
                }
            }
            if !own.is_empty() {
                others.insert(0, vec![self.compound(&own)]);
            }
            if let Some(complexes) = self.unify_complex(others) {
                if let Some(&ext) = chosen().find(other_media) {
                    return self.media_clash(ext);
                }
                let line_break = chosen().any(|e| e.extender.line_break);
                for tokens in complexes {
                    if original || !self.is_useless(&tokens) {
                        unified.push(Cx { id: self.complex(&tokens), line_break, me: NONE });
                    }
                }
            }
            more = next_path(&mut path, &options);
        }
        let first = unified.first().copied().filter(|_| in_original && self.mode != Mode::Replace);
        Ok(Some(self.trim(unified, !followed, |x, c| first.is_some_and(|f| x.same_complex(f, c)))))
    }

    /// Whether two combinators stand together, or any is in a wrong place in the
    /// argument of a pseudo selector. Dart Sass does not add such results.
    fn is_useless(&self, complex: &[u32]) -> bool {
        adjacent_combinators(complex) || self.compounds.simples_in(complex).any(|&s| self.simple(s).bogus)
    }

    /// The alternatives for one simple selector, or nothing if it has none.
    /// Adds the targets it found to `used`.
    fn extend_simple(&mut self, s: u32, new: &Sources, media: u32, used: &mut Vec<u32>) -> R<Vec<Vec<Ext>>> {
        let pseudos = if self.has_argument_list(s) { self.extend_pseudo(s, new, media)? } else { None };
        let changed = pseudos.is_some();
        let mut all = Vec::new();
        for s in pseudos.unwrap_or_else(|| vec![s]) {
            let extenders = new.get(&self.key(s));
            if extenders.is_none() && !changed {
                continue;
            }
            let mut ways = Vec::new();
            if self.mode != Mode::Replace || extenders.is_none() {
                ways.push(self.itself(&[s]));
            }
            if let Some(extenders) = extenders {
                used.push(self.key(s));
                ways.extend_from_slice(extenders);
            }
            all.push(ways);
        }
        Ok(all)
    }

    /// Extends the argument of `:not()` and similar.
    fn extend_pseudo(&mut self, s: u32, new: &Sources, media: u32) -> R<Option<Vec<u32>>> {
        let list = self.places[s as usize].inner.clone();
        let Some(mut extended) = self.extend_list(&list, new, media)? else { return Ok(None) };
        let not = unvendor(self.name(s)) == "not";
        let len = |c: &Cx| self.complexes.get(c.id).iter().filter(|&&t| !is_comb(t)).count();
        // `:not(.a .b)` is not valid everywhere, so drop such results if the
        // source did not use the form and something simpler remains.
        if not && list.iter().all(|c| len(c) <= 1) && extended.iter().any(|c| len(c) == 1) {
            extended.retain(|c| len(c) <= 1);
        }
        let mut complexes: Vec<Cx> = Vec::with_capacity(extended.len());
        for c in extended {
            let nested = match *self.complexes.get(c.id) {
                [only] if !is_comb(only) => match *self.compounds.get(only) {
                    [simple] if self.has_argument_list(simple) => simple,
                    _ => NONE,
                },
                _ => NONE,
            };
            if nested == NONE || matches!(unvendor(self.name(s)), "has" | "host" | "host-context" | "slotted") {
                complexes.push(c);
            } else if if not {
                matches!(unvendor(self.name(nested)), "matches" | "is" | "where")
            } else {
                before_selectors(self.text(nested)) == before_selectors(self.text(s))
            } {
                complexes.extend_from_slice(&self.places[nested as usize].inner);
            }
        }
        if not && list.len() == 1 {
            let all: Vec<u32> = complexes.into_iter().map(|c| self.place_with(s, vec![c])).collect();
            return Ok(Some(all).filter(|all| !all.is_empty()));
        }
        // Dart Sass crashes at a selector without anything in it.
        self.fails |= complexes.is_empty();
        Ok(Some(vec![self.place_with(s, complexes)]))
    }

    /// Drops selectors that another one in the list makes redundant. Without
    /// `compare` it only drops repeated originals: to Dart Sass, a selector
    /// that ends with a combinator is never redundant.
    fn trim(&mut self, list: Vec<Cx>, compare: bool, original: impl Fn(&Self, Cx) -> bool) -> Vec<Cx> {
        if list.len() > 100 {
            return list;
        }
        let mut result: VecDeque<Cx> = VecDeque::with_capacity(list.len());
        let mut originals = 0;
        for (i, &c) in list.iter().enumerate().rev() {
            if original(self, c) {
                let known = result.iter().take(originals).position(|&r| self.same_complex(r, c));
                originals += usize::from(known.is_none());
                let c = known.and_then(|at| result.remove(at)).unwrap_or(c);
                result.push_front(c);
                continue;
            }
            let source = |s: &u32| self.store.source_specificity.get(s).copied().unwrap_or(0);
            let least = self.compounds.simples_in(self.complexes.get(c.id)).map(source).max().unwrap_or(0);
            let covers =
                |other: &Cx| self.facts[other.id as usize].specificity >= least && self.super_ids(other.id, c.id);
            if !compare || !result.iter().chain(&list[..i]).any(covers) {
                result.push_front(c);
            }
        }
        result.into()
    }

    // ---- replay ---------------------------------------------------------

    /// All simple selectors, also those in arguments.
    fn each_simple(&self, c: Cx, f: &mut impl FnMut(u32)) {
        for &s in self.compounds.simples_in(self.complexes.get(c.id)) {
            f(s);
            self.places[s as usize].inner.iter().for_each(|&c| self.each_simple(c, f));
        }
    }

    /// Notes which extended selectors a rule contains.
    fn register(&mut self, rule: u32) {
        let mut found = Vec::new();
        for &c in &self.store.rules[rule as usize].selector {
            self.each_simple(c, &mut |s| {
                let s = self.key(s);
                if self.targets.get(s as usize) == Some(&true) {
                    found.push(s);
                }
            });
        }
        for s in found {
            let rules = self.store.containing.entry(s).or_default();
            if !rules.contains(&rule) {
                rules.push(rule);
            }
        }
    }

    fn media_clash<T>(&mut self, ext: Ext) -> R<T> {
        let against = match self.changing {
            Changing::Rule(node) => Against::Rule(node, None),
            Changing::Extender(me, by) => {
                let Born { node, part, .. } = self.born[me as usize].0;
                Against::Rule(node, Some((part, by)))
            }
        };
        self.clash("You may not @extend selectors across media queries.", ext.by, against)
    }

    fn clash<T>(&self, message: &str, about: u32, against: Against) -> R<T> {
        error(message).map_err(|mut e: Box<Error>| {
            e.clash = Some(Clash { at: self.step, about, against });
            e
        })
    }

    fn add_rule(&mut self, node: u32) -> R<()> {
        self.step = Some(Step::Rule(node));
        let selector = self.written_at(node)?;
        let media = self.out.media(node).map_or(NONE, |n| n.a);
        let rule = store(&mut self.store.rules, Rule { node, selector, media, changed: false });
        let new = std::mem::take(&mut self.store.extensions);
        let extended = self.extend_rules(&[rule], &new);
        self.store.extensions = new;
        self.register(rule);
        extended
    }

    /// Adds an extension. One of the same target that has this extender already
    /// is merged with it. Also returns whether there was none.
    #[inline(always)]
    fn add(&mut self, target: u32, ext: Ext) -> R<(Ext, bool)> {
        let Store { extensions, targets, places, .. } = &mut self.store;
        let list = extensions.entry(target).or_default();
        if list.is_empty() {
            targets.push(target);
        }
        let place = (target, self.complexes.same[ext.extender.id as usize]);
        let i = *places.entry(place).or_insert(list.len());
        let Some(&known) = list.get(i) else {
            list.push(ext);
            return Ok((ext, true));
        };
        let merged = self.merge(known, ext)?;
        self.store.extensions.get_mut(&target).unwrap()[i] = merged;
        Ok((merged, false))
    }

    /// Merges two extensions with the same extender and target. Like Dart Sass,
    /// it forgets one that counts as optional, and with it the rules behind it.
    fn merge(&mut self, old: Ext, new: Ext) -> R<Ext> {
        if old.media != NONE && new.media != NONE && old.media != new.media {
            let message = "You may not @extend the same selector from within different media queries.";
            return self.clash(message, new.by, Against::Extend(old.by));
        }
        if new.optional && new.media == NONE {
            return Ok(old);
        }
        if old.optional && old.media == NONE {
            return Ok(new);
        }
        let origin = match (old.origin, new.origin) {
            (one, NONE) | (NONE, one) => one,
            (one, other) if one == other => one,
            pair => store(&mut self.origins, pair),
        };
        let media = if old.media == NONE { new.media } else { old.media };
        Ok(Ext { media, optional: true, origin, ..old })
    }

    /// Adds an extension to `list`, or puts it in the place of the one with the
    /// same extender.
    fn put(&self, list: &mut Vec<Ext>, ext: Ext) {
        match list.iter_mut().find(|e| self.same_complex(e.extender, ext.extender)) {
            Some(old) => *old = ext,
            None => list.push(ext),
        }
    }

    fn new_origin(&mut self, optional: bool, by: u32) -> u32 {
        if optional {
            return NONE;
        }
        store(&mut self.origins, (NONE, by))
    }

    /// The single rules behind the extensions of a target.
    fn origins_of(&self, target: u32) -> Vec<u32> {
        let mut found = Vec::new();
        for ext in self.store.extensions.get(&target).into_iter().flatten() {
            let mut open = vec![ext.origin];
            while let Some(origin) = open.pop().filter(|&o| o != NONE) {
                match self.origins[origin as usize] {
                    (NONE, _) => found.push(origin),
                    (one, other) => open.extend([other, one]),
                }
            }
        }
        found
    }

    fn add_extension(&mut self, extend: Extend, extenders: &[Cx]) -> R<()> {
        let (target, by) = (self.sels.simple_at(extend.target).same, extend.number);
        self.step = Some(Step::Extend(by));
        let rules = self.store.containing.get(&target).cloned();
        let had_extensions = self.store.by_extender.contains_key(&target);
        let mut new: Vec<Ext> = Vec::new();
        for &extender in extenders {
            let origin = self.new_origin(extend.optional, by);
            let media = extend.media.map_or(NONE, |m| m.0);
            let ext = Ext { extender, media, optional: extend.optional, origin, by, itself: false };
            if !self.add(target, ext)?.1 {
                continue;
            }
            let mut simples = Vec::new();
            self.each_simple(extender, &mut |s| simples.push(s));
            for s in simples {
                self.store.by_extender.entry(self.key(s)).or_default().push((target, ext));
                self.store.source_specificity.entry(s).or_insert(self.facts[extender.id as usize].specificity);
            }
            new.push(ext);
        }
        if new.is_empty() || rules.is_none() && !had_extensions {
            return Ok(());
        }
        let mut new = Sources::from_iter([(target, new)]);
        if had_extensions {
            let list = self.store.by_extender[&target].clone();
            for (of, ext) in self.extend_extensions(list, &new)? {
                if of == target {
                    self.put(new.get_mut(&target).unwrap(), ext);
                }
            }
        }
        self.extend_rules(&rules.unwrap_or_default(), &new)
    }

    fn extend_rules(&mut self, rules: &[u32], new: &Sources) -> R<()> {
        for &rule in rules {
            let r = &self.store.rules[rule as usize];
            self.changing = Changing::Rule(r.node);
            let (selector, media) = (r.selector.clone(), r.media);
            let Some(selector) = self.extend_list(&selector, new, media)? else { continue };
            let r = &mut self.store.rules[rule as usize];
            (r.selector, r.changed) = (selector, true);
            self.register(rule);
        }
        Ok(())
    }

    /// Applies new extensions to the extenders in `list`, which are of the
    /// given targets. Returns the extensions this adds.
    fn extend_extensions(&mut self, list: Vec<(u32, Ext)>, new: &Sources) -> R<Vec<(u32, Ext)>> {
        let mut more = Vec::new();
        for (of, ext) in list {
            self.changing = Changing::Extender(ext.extender.me, ext.by);
            let Some(selectors) = self.extend_complex(ext.extender, new, ext.media)? else { continue };
            self.fails |= selectors.is_empty();
            let skip = usize::from(selectors.first().is_some_and(|&c| self.same_complex(c, ext.extender)));
            for &extender in &selectors[skip..] {
                let ext = Ext { extender, origin: self.new_origin(ext.optional, ext.by), ..ext };
                if !self.add(of, ext)?.1 {
                    continue;
                }
                let simples = self.compounds.simples_in(self.complexes.get(extender.id));
                for s in simples.map(|&s| self.key(s)).collect::<Tokens>() {
                    self.store.by_extender.entry(s).or_default().push((of, ext));
                }
                more.push((of, ext));
            }
        }
        Ok(more)
    }

    // ---- modules --------------------------------------------------------

    fn switch(&mut self, module: u32) {
        if self.module != module {
            std::mem::swap(&mut self.store, &mut self.stores[self.module as usize]);
            std::mem::swap(&mut self.store, &mut self.stores[module as usize]);
            self.module = module;
        }
    }

    /// Adds the extensions of modules that use this one.
    fn add_extensions(&mut self, users: &[usize]) -> R<()> {
        let mut new = Sources::default();
        let mut extenders = Vec::new();
        let mut rules: Vec<u32> = Vec::new();
        for &user in users {
            let from = std::mem::take(&mut self.stores[user]);
            for (&s, &specificity) in &from.source_specificity {
                let known = self.store.source_specificity.entry(s).or_insert(specificity);
                *known = specificity.max(*known);
            }
            for &target in &from.targets {
                let private = self.sels.simple_at(target).kind == SimpleKind::Placeholder;
                if private && self.sels.simple_text(self.v, target).trim_start_matches('%').starts_with(['-', '_']) {
                    continue;
                }
                let (known, containing) = (self.store.by_extender.get(&target), self.store.containing.get(&target));
                let matters = known.is_some() || containing.is_some();
                extenders.extend(known.into_iter().flatten());
                for &r in containing.into_iter().flatten() {
                    if !rules.contains(&r) {
                        rules.push(r);
                    }
                }
                for &ext in &from.extensions[&target] {
                    // It can have got media queries by now.
                    let ext = self.add(target, ext)?.0;
                    if matters {
                        self.put(new.entry(target).or_default(), ext);
                    }
                }
            }
            self.stores[user] = from;
        }
        self.extend_extensions(extenders, &new)?;
        self.extend_rules(&rules, &new)
    }

    /// Carries every extension to the modules it reaches. Fails if one matches
    /// nothing.
    fn cross_modules(&mut self, modules: &ModuleGraph, all: &[Extend]) -> R<()> {
        let mut users: Vec<Vec<usize>> = vec![Vec::new(); self.stores.len()];
        let mut unmatched: Vec<(u32, u32)> = Vec::new();
        for &module in &modules.users_first {
            self.switch(module as u32);
            for &target in self.store.targets.iter().filter(|t| !self.store.containing.contains_key(t)) {
                unmatched.extend(self.origins_of(target).iter().map(|&o| (target, o)));
            }
            let mut own: Vec<u32> = unmatched.iter().map(|u| u.0).collect();
            own.retain(|t| self.store.containing.contains_key(t));
            own.dedup();
            self.add_extensions(&users[module])?;
            for target in own {
                let found = self.origins_of(target);
                unmatched.retain(|(_, origin)| !found.contains(origin));
            }
            if !self.store.extensions.is_empty() {
                modules.upstream[module].iter().for_each(|&up| users[up as usize].push(module));
            }
        }
        if let Some(&(target, origin)) = unmatched.first().filter(|_| !modules.so_far) {
            let target = self.sels.simple_text(self.v, target);
            let message =
                format!("The target selector was not found.\nUse \"@extend {target} !optional\" to avoid this error.");
            return error_at(message, Marks::at(all[self.origins[origin as usize].1 as usize].span));
        }
        Ok(())
    }
}

/// Whether the compounds between two matches agree with the combinator
/// before them.
fn fits(previous: Option<u32>, between: &[u32]) -> bool {
    if between.is_empty() {
        return true;
    }
    match previous {
        None => true,
        Some(FOLLOWING) => between
            .chunks(2)
            .all(|pair| matches!(*pair, [compound, comb] if !is_comb(compound) && (comb == FOLLOWING || comb == NEXT))),
        Some(_) => false,
    }
}

/// Two runs of combinators as one, if one contains the other.
fn merge_runs(one: &[u32], two: &[u32]) -> Tokens {
    if one.is_empty() { two } else { one }.to_vec()
}

/// Where an `@extend` stands.
pub struct Site {
    /// Node of the rule around it.
    pub node: u32,
    /// Text of the media queries around it, and their block.
    pub media: Option<(u32, Span)>,
    pub module: u32,
    pub span: Span,
}

/// The `@extend`s of a compile, in the order they ran.
#[derive(Default)]
pub struct Extends {
    all: Vec<Extend>,
    nested: Vec<Nested>,
    /// Whether some rule with an `@extend` has combinators in wrong places.
    pub bogus: bool,
}

impl Extends {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn len(&self) -> u32 {
        self.all.len() as u32
    }

    pub fn place(&self, i: u32) -> (Span, Option<Span>) {
        let Extend { span, media, .. } = self.all[i as usize];
        (span, media.map(|m| m.1))
    }

    pub fn target<'a>(&self, v: &Values<'a>, sels: &Sels, i: u32) -> &'a str {
        sels.simple_text(v, self.all[i as usize].target)
    }

    /// Notes that the rule `node` is nested in the rule `parent`.
    pub fn nested(&mut self, node: u32, selector: u32, parent: u32, implicit: bool) {
        self.nested.push(Nested { node, selector, parent, implicit });
    }

    /// The rule that `node` is nested in, if any: what was written, the node of
    /// the other one, and whether it goes before a selector without `&`.
    pub fn around(&self, node: u32) -> Option<(u32, u32, bool)> {
        let i = self.nested.binary_search_by_key(&node, |n| n.node).ok()?;
        let Nested { selector, parent, implicit, .. } = self.nested[i];
        Some((selector, parent, implicit))
    }

    pub fn add(&mut self, v: &mut Values, sels: &mut Sels, out: &Out, text: u32, optional: bool, site: Site) -> R<()> {
        let Site { node, media, module, span } = site;
        let n = &out.nodes[node as usize];
        let rule = if n.b == NONE { node } else { n.b };
        self.bogus |= sels.bogus(out.nodes[rule as usize].a) != Bogus::No;
        let list = sels.parse_with(v, text, Allow { parents: true, plain: false })?;
        for (n, &c) in sels.complexes_of(list).iter().enumerate() {
            let parent =
                sels.tokens_of(c).iter().find(|&&t| !is_comb(t) && sels.simple_at(t).kind == SimpleKind::Parent);
            if let Some(&parent) = parent {
                let text = v.text(text);
                let (start, _, end) = selector_part(text, n);
                let start = start + text[start..end].find('&').unwrap_or(0);
                let end = start + sels.simple_text(v, parent).len();
                return error_in(text, start, end, "Parent selectors aren't allowed here.");
            }
        }
        for (n, &c) in sels.complexes_of(list).iter().enumerate() {
            let tokens = sels.tokens_of(c);
            if tokens.iter().any(|&t| is_comb(t)) {
                let text = v.text(text);
                let (start, _, end) = selector_part(text, n);
                return error_in(text, start, end, "complex selectors may not be extended.");
            }
            let &[target] = tokens else {
                let text = v.text(text);
                let (start, end, _) = selector_part(text, n);
                let simples: Vec<&str> = tokens.iter().map(|&t| sels.simple_text(v, t)).collect();
                let message = format!(
                    "compound selectors may no longer be extended.\nConsider `@extend {}` instead.\nSee \
                     https://sass-lang.com/d/extend-compound for details.\n",
                    simples.join(", ")
                );
                return error_in(text, start, end, message);
            };
            self.all.push(Extend {
                number: self.all.len() as u32,
                at: out.nodes.len() as u32,
                module,
                rule,
                target,
                optional,
                media,
                span,
            });
        }
        Ok(())
    }

    /// Where each part of the selector of `rule` was written.
    pub fn born(&self, v: &mut Values, sels: &mut Sels, out: &Out, rule: u32) -> R<Vec<Born>> {
        let mut x = Extender::new(v, sels, out, &self.nested, Mode::Normal);
        let written = x.written_at(rule)?;
        Ok(written.iter().map(|c| x.born[c.me as usize].0).collect())
    }

    /// The rules that an `@extend` of these modules could change, and these
    /// `@extend`s, in the order of the program. Only these `pieces` count.
    pub fn steps(&self, sels: &Sels, out: &Out, pieces: &[Piece], modules: &ModuleGraph) -> Steps {
        let mut takes_part = vec![false; modules.upstream.len()];
        modules.users_first.iter().for_each(|&m| takes_part[m] = true);
        // Which selector lists mention a target: 0 not yet known, 1 no, 2 yes.
        let (simples, lists) = sels.counts();
        let mut known: Vec<u8> = vec![0; lists];
        let mut targets = vec![false; simples];
        let of = |piece: &Piece| {
            let all = self.all[piece.extends.start as usize..piece.extends.end as usize].iter();
            all.filter(|e| takes_part[e.module as usize])
        };
        pieces.iter().flat_map(of).for_each(|e| targets[sels.simple_at(e.target).same as usize] = true);
        let mut all = Vec::new();
        for piece in pieces {
            let mut next = piece.nodes.start;
            let mark = modules.marks.partition_point(|m| m.0 <= next);
            let mut module = modules.marks[..mark].last().map_or(0, |m| m.1);
            let mut marks = modules.marks[mark..].iter().peekable();
            let mut extends = of(piece);
            loop {
                let extend = extends.next();
                let until = extend.map_or(piece.nodes.end, |e| e.at);
                while next < until {
                    while let Some(&(_, now)) = marks.next_if(|m| m.0 <= next) {
                        module = now;
                    }
                    let n = out.nodes[next as usize];
                    if takes_part[module as usize]
                        && n.kind == Kind::Rule
                        && n.b == NONE
                        && mentions(sels, n.a, &targets, &mut known)
                    {
                        all.push(One::Rule { node: next, module });
                    }
                    next += 1;
                }
                let Some(&extend) = extend else { break };
                all.push(One::Extend(extend));
            }
        }
        Steps { all, targets }
    }

    /// All that `run` goes by, in numbers that are the same after an edit. Rules
    /// are numbered in the order in which they come up.
    pub fn describe(&self, out: &Out, steps: &Steps, modules: &ModuleGraph) -> Vec<u32> {
        let mut all = Vec::with_capacity(steps.all.len() * 8);
        for &module in &modules.users_first {
            all.extend([module as u32, modules.upstream[module].len() as u32]);
            all.extend(modules.upstream[module]);
        }
        let mut numbers: Table<u32, u32> = Table::default();
        for one in &steps.all {
            let mut node = match *one {
                One::Rule { node, module } => {
                    all.extend([NONE, module, out.media(node).map_or(NONE, |n| n.a)]);
                    node
                }
                One::Extend(Extend { rule, module, target, optional, media, .. }) => {
                    all.extend([u32::from(optional), module, media.map_or(NONE, |m| m.0), target]);
                    rule
                }
            };
            loop {
                let new = numbers.len() as u32;
                let number = *numbers.entry(node).or_insert(new);
                all.push(number);
                if number != new {
                    break;
                }
                let Some((selector, parent, implicit)) = self.around(node) else {
                    all.extend([out.nodes[node as usize].a, NONE]);
                    break;
                };
                all.extend([selector, u32::from(implicit)]);
                node = parent;
            }
        }
        all
    }

    /// The final selector of every rule that these modules extend. Replays their
    /// `steps`. If `asked` is one of these rules, also returns the same as `born`
    /// for its new selector.
    pub fn run(
        &self,
        v: &mut Values,
        sels: &mut Sels,
        out: &Out,
        steps: Steps,
        modules: &ModuleGraph,
        asked: u32,
    ) -> R<(Changed, Vec<Born>)> {
        let mut x = Extender::new(v, sels, out, &self.nested, Mode::Normal);
        x.stores = modules.upstream.iter().map(|_| Store::default()).collect();
        x.targets = steps.targets;
        let mut index: Table<u32, u32> = Table::default();
        for one in steps.all {
            let done = match one {
                One::Rule { node, module } => {
                    x.switch(module);
                    index.insert(node, x.store.rules.len() as u32);
                    x.add_rule(node)
                }
                One::Extend(extend) => {
                    x.switch(extend.module);
                    let extenders = match index.get(&extend.rule) {
                        Some(&r) => x.store.rules[r as usize].selector.clone(),
                        None => x.written_at(extend.rule)?,
                    };
                    x.add_extension(extend, &extenders)
                }
            };
            done.or_else(|e| x.done(Err(e)))?;
        }
        x.step = None;
        let crossed = x.cross_modules(modules, &self.all);
        x.done(crossed)?;
        x.switch(0);
        std::mem::swap(&mut x.store, &mut x.stores[0]);
        let (mut changed, mut born) = (Changed::default(), Vec::new());
        for store in std::mem::take(&mut x.stores) {
            for rule in store.rules.iter().filter(|r| r.changed) {
                changed.insert(rule.node, x.add_list(&rule.selector));
                if rule.node == asked {
                    born = rule.selector.iter().map(|c| x.born[c.me as usize].0).collect();
                }
            }
        }
        Ok((changed, born))
    }
}

/// `selector.is-superselector()`.
pub fn is_super(v: &mut Values, sels: &mut Sels, out: &Out, one: u32, two: u32) -> bool {
    let mut x = Extender::new(v, sels, out, &[], Mode::Normal);
    let (one, two) = (x.write(one, NONE), x.write(two, NONE));
    x.list_super(&one, &two)
}

/// `selector.unify()`. None if nothing matches both.
pub fn unify(v: &mut Values, sels: &mut Sels, out: &Out, one: u32, two: u32) -> R<Option<u32>> {
    let mut x = Extender::new(v, sels, out, &[], Mode::Normal);
    let (one, two) = (x.write(one, NONE), x.write(two, NONE));
    let mut all = Vec::new();
    for a in &one {
        for b in &two {
            let both = [a, b].map(|c| x.complexes.get(c.id).to_vec());
            for tokens in x.unify_complex(both.into()).unwrap_or_default() {
                all.push(Cx { id: x.complex(&tokens), line_break: false, me: NONE });
            }
        }
    }
    let unified = if all.is_empty() { None } else { Some(x.add_list(&all)) };
    x.done(Ok(unified))
}

/// `selector.extend()` and `selector.replace()`, which take a selector, the
/// targets and what extends them.
pub fn extend(v: &mut Values, sels: &mut Sels, out: &Out, [sel, targets, by]: [u32; 3], mode: Mode) -> R<u32> {
    let mut x = Extender::new(v, sels, out, &[], mode);
    let mut list = x.write(sel, NONE);
    x.keep(&list);
    let mut sources = Vec::new();
    for extender in x.write(by, NONE) {
        let ext = Ext { extender, itself: false, ..x.itself(&[]) };
        x.put(&mut sources, ext);
    }
    for c in x.sels.complexes_of(targets).to_vec() {
        let tokens = x.sels.tokens_of(c);
        if tokens.iter().any(|&t| is_comb(t)) {
            let mut text = String::new();
            x.sels.write_complex(x.v, &mut text, c, Layout::Shown);
            return error(format!("Can't extend complex selector {text}."));
        }
        let new: Sources = tokens.iter().map(|&t| (x.sels.simple_at(t).same, sources.clone())).collect();
        if let Some(extended) = x.extend_list(&list, &new, NONE)? {
            list = extended;
        }
    }
    let list = x.add_list(&list);
    x.done(Ok(list))
}

fn mentions(sels: &Sels, list: u32, targets: &[bool], known: &mut [u8]) -> bool {
    if known[list as usize] == 0 {
        let found = sels.complexes_of(list).iter().any(|&c| {
            sels.tokens_of(c).iter().any(|&t| {
                !is_comb(t) && {
                    let Simple { inner, same, .. } = sels.simple_at(t);
                    targets.get(same as usize) == Some(&true) || inner != NONE && mentions(sels, inner, targets, known)
                }
            })
        });
        known[list as usize] = 1 + u8::from(found);
    }
    known[list as usize] == 2
}
