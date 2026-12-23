//! `@extend`, replayed at the end over the rules that can change.
//!
//! While the stylesheet runs, `@extend` only writes a log entry. At the end
//! the log and the rules are replayed in source order, but only for rules
//! that mention an extended selector; no other rule can be affected.
//!
//! Compound selectors and complex selectors are interned, so comparing two of
//! them compares ids. A complex selector here is a list of compound ids and
//! combinator tokens; two compounds in a row mean the descendant combinator.
//!
//! Dart Sass goes by where a selector was written in some decisions: nested
//! rules share the simple selectors of the rule around them, and each of them
//! has the specificity of the selector that first extended something with it.
//! That rarely matters. So this runs without places first, with ids that equal
//! selectors share, and starts again with an id for each place (`exact`) when a
//! decision could depend on them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};

use super::modules::ModuleGraph;
use super::out::{Kind, Out};
use super::sel::*;
use crate::values::*;

#[derive(Default)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    fn write(&mut self, bytes: &[u8]) {
        self.0 = mix(self.0, hash_bytes(bytes));
    }
    fn write_u32(&mut self, i: u32) {
        self.0 = mix(self.0, u64::from(i));
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

type Ids<T> = HashMap<u32, T, BuildHasherDefault<IdHasher>>;
/// New selectors by the first node of a rule.
pub type Changed = Ids<u32>;
type Pairs = HashSet<(u32, u32), BuildHasherDefault<IdHasher>>;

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

/// A complex selector with what the algorithm needs to know about its origin.
#[derive(Clone, Copy)]
struct Cx {
    id: u32,
    line_break: bool,
    /// Its number. Copies have the same one, but not equal selectors.
    me: u32,
}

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

/// Interned slices of ids.
#[derive(Default)]
struct Slices {
    data: Vec<u32>,
    spans: Vec<(u32, u32)>,
    by_hash: HashMap<u64, u32, BuildHasherDefault<IdHasher>>,
}

impl Slices {
    fn get(&self, id: u32) -> &[u32] {
        let (start, end) = self.spans[id as usize];
        &self.data[start as usize..end as usize]
    }

    fn intern(&mut self, ids: &[u32]) -> (u32, bool) {
        let id = self.spans.len() as u32;
        let mut hash = ids.iter().fold(ids.len() as u64, |h, &i| mix(h, u64::from(i)));
        loop {
            let known = *self.by_hash.entry(hash).or_insert(id);
            if known == id {
                break;
            }
            if self.get(known) == ids {
                return (known, false);
            }
            // Another one has the same hash.
            hash = hash.wrapping_add(1);
        }
        let start = self.data.len() as u32;
        self.data.extend_from_slice(ids);
        self.spans.push((start, self.data.len() as u32));
        (id, true)
    }
}

/// Extensions of one target in the order they were added.
type Sources = Vec<Ext>;

struct Rule {
    nodes: u32,
    selector: Vec<Cx>,
    media: u32,
    changed: bool,
}

/// A few selectors that extend each other can give more results than anyone can
/// wait for. Dart Sass then runs on or crashes. Bulma needs 584.
const MOST_WORK: usize = 100_000;
const FAILS: &str = "an @extend that Dart Sass fails at";
const TOO_MUCH: &str = "an @extend that gives this many selectors";

/// A selector as it was written, with a token for each simple selector.
#[derive(Clone)]
struct Written {
    tokens: Tokens,
    line_break: bool,
    me: u32,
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
    /// The modules each module uses.
    upstream: &'e [&'e [u32]],
    /// Every `@extend`, and every nested rule.
    all: &'e [Extend],
    nested: &'e [Nested],
    mode: Mode,
    /// Whether simple selectors have an id for each place, and these.
    exact: bool,
    simples: Vec<u32>,
    /// Set when the result is only certain with `exact`.
    uncertain: bool,
    /// By node, what was written there. Only with `exact`.
    written: Ids<Vec<Written>>,
    compounds: Slices,
    complexes: Slices,
    /// Ids that equal ones share, and what they stand for. Only with `exact`.
    same_compounds: (Vec<u32>, Slices),
    same_complexes: (Vec<u32>, Slices),
    /// By complex id.
    specificity: Vec<i64>,
    /// By complex id, what `super_ids` can rule out without a closer look.
    contents: Vec<Contents>,
    /// Where each complex selector was written, by its number.
    born: Vec<Born>,
    /// Every extended simple selector.
    targets: HashSet<u32, BuildHasherDefault<IdHasher>>,
    /// Simple selector to its selector argument.
    inner: Ids<Vec<Cx>>,
    /// The rules and extensions of the module at hand, and of the others.
    store: Store,
    stores: Vec<Store>,
    /// One `@extend` as `(NONE, its number)`, or two of these that were merged.
    origins: Vec<(u32, u32)>,
    /// What runs now, or None at the end, and what it changes: a rule, or
    /// the extender with this number. It is for the message about a clash.
    step: Option<Step>,
    changing: Changing,
    module: usize,
    /// Set when Dart Sass fails with an error of its own.
    fails: bool,
    /// How many ways to combine selectors were tried.
    work: usize,
    /// A compound that nothing else equals.
    base: [u32; 1],
}

/// Two sets of plain simple selectors, with one of 64 bits for each. One bit
/// can stand for several, so a set only tells what is certainly missing.
#[derive(Clone, Copy)]
struct Contents {
    /// Those that a selector must contain for this one to match all it does.
    needs: u64,
    /// Those it contains. An argument like that of `:is()` can match as any.
    has: u64,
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
    extensions: Ids<Sources>,
    /// The targets, oldest first.
    targets: Vec<u32>,
    /// Simple selector to the extensions whose extender contains it.
    by_extender: Ids<Vec<(u32, Ext)>>,
    /// The specificity of the first extender that contains a simple selector,
    /// or without `exact` the highest.
    source_specificity: Ids<i64>,
    /// Numbers of the complex selectors that trimming must keep, because they
    /// were written in the source for a rule.
    originals: HashSet<u32, BuildHasherDefault<IdHasher>>,
    /// Their ids.
    original_ids: HashSet<u32, BuildHasherDefault<IdHasher>>,
    /// Extended simple selectors, and the rules that contain each.
    containing: Ids<Vec<u32>>,
    registered: Pairs,
    rules: Vec<Rule>,
}

impl Store {
    fn sources(&mut self, target: u32) -> &mut Sources {
        let targets = &mut self.targets;
        self.extensions.entry(target).or_insert_with(|| {
            targets.push(target);
            Vec::new()
        })
    }

    fn contains(&self, simple: u32) -> bool {
        self.containing.get(&simple).is_some_and(|r| !r.is_empty())
    }
}

const CHILD: u32 = COMB | b'>' as u32;
const NEXT: u32 = COMB | b'+' as u32;
const FOLLOWING: u32 = COMB | b'~' as u32;

type Tokens = Vec<u32>;
/// Which extensions to apply.
#[derive(Clone, Copy)]
enum New<'n> {
    /// All that the module has.
    All,
    /// These of one target.
    One(u32, &'n [Ext]),
    /// These, by target.
    Many(&'n Ids<Sources>),
}

fn is_comb(t: u32) -> bool {
    t >= COMB
}

fn adjacent_combinators(tokens: &[u32]) -> bool {
    tokens.windows(2).any(|w| is_comb(w[0]) && is_comb(w[1]))
}

/// Drops the descendant combinators next to others.
fn without_spare_spaces(tokens: Tokens) -> Tokens {
    let other = |i: usize| tokens.get(i).is_some_and(|&t| is_comb(t));
    let spare = |i: usize| tokens[i] == DESC && (other(i.wrapping_sub(1)) || other(i + 1));
    if (0..tokens.len()).any(spare) {
        return (0..tokens.len()).filter(|&i| !spare(i)).map(|i| tokens[i]).collect();
    }
    tokens
}

/// How many items `paths` gives for these choices.
fn size<T>(choices: &[Vec<T>]) -> usize {
    choices.iter().fold(choices.len(), |n, choice| n.saturating_mul(choice.len()))
}

/// Every way to take one item from each choice; the last choice varies slowest.
fn paths<T: Clone>(choices: &[Vec<T>]) -> Vec<Vec<T>> {
    let mut paths = vec![Vec::with_capacity(choices.len())];
    for choice in choices {
        let mut next = Vec::with_capacity(paths.len() * choice.len());
        for option in choice {
            for path in &paths {
                let mut path: Vec<T> = path.clone();
                path.push(option.clone());
                next.push(path);
            }
        }
        paths = next;
    }
    paths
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
    fn new(v: &'e mut Values<'a>, sels: &'e mut Sels, out: &'e Out, mode: Mode, exact: bool) -> Self {
        let base = sels.simple(v, "%", SimpleKind::Placeholder, NONE);
        let mut x = Extender {
            v,
            sels,
            out,
            upstream: &[],
            all: &[],
            nested: &[],
            mode,
            exact,
            simples: Vec::new(),
            uncertain: false,
            written: Ids::default(),
            compounds: Slices::default(),
            complexes: Slices::default(),
            same_compounds: Default::default(),
            same_complexes: Default::default(),
            specificity: Vec::new(),
            contents: Vec::new(),
            born: Vec::new(),
            targets: HashSet::default(),
            inner: Ids::default(),
            store: Store::default(),
            stores: Vec::new(),
            origins: Vec::new(),
            step: None,
            changing: Changing::Rule(NONE),
            module: 0,
            fails: false,
            work: 0,
            base: [base],
        };
        if exact {
            x.base = [x.place(base, None)];
        }
        x
    }

    // ---- simple selectors -----------------------------------------------

    /// The selector that an id stands for.
    fn simple(&self, simple: u32) -> Simple {
        self.sels.simple_at(self.printed(simple))
    }

    /// Its id in the table of selectors.
    fn printed(&self, simple: u32) -> u32 {
        if self.exact { self.simples[simple as usize] } else { simple }
    }

    /// The id that all equal ones share.
    fn key(&self, simple: u32) -> u32 {
        if self.exact { self.simple(simple).same } else { simple }
    }

    fn same(&self, one: u32, two: u32) -> bool {
        one == two || self.exact && self.key(one) == self.key(two)
    }

    fn has(&self, compound: &[u32], simple: u32) -> bool {
        compound.iter().any(|&s| self.same(s, simple))
    }

    fn same_compound(&self, one: u32, two: u32) -> bool {
        one == two
            || self.exact && !is_comb(one) && !is_comb(two) && {
                let same = &self.same_compounds.0;
                same[one as usize] == same[two as usize]
            }
    }

    fn same_complex(&self, one: u32, two: u32) -> bool {
        one == two
            || self.exact && {
                let same = &self.same_complexes.0;
                same[one as usize] == same[two as usize]
            }
    }

    /// The result can depend on where something was written.
    #[cold]
    fn uncertain<T>(&mut self) -> R<T> {
        self.uncertain = true;
        unsupported("an @extend result that depends on where a selector was written")
    }

    fn kind(&self, simple: u32) -> SimpleKind {
        self.simple(simple).kind
    }

    fn is_pseudo(&self, simple: u32) -> bool {
        matches!(self.kind(simple), SimpleKind::PseudoClass | SimpleKind::PseudoElement)
    }

    fn has_argument_list(&self, simple: u32) -> bool {
        self.simple(simple).inner != NONE
    }

    /// The name of a pseudo selector without colons and argument.
    fn name(&self, simple: u32) -> &'a str {
        let text = self.sels.simple_text(self.v, self.printed(simple)).trim_start_matches(':');
        text.split('(').next().unwrap()
    }

    /// The name and the argument, except for the selectors in it.
    fn before_selectors(&self, simple: u32) -> &'a str {
        before_selectors(self.sels.simple_text(self.v, self.printed(simple)))
    }

    fn is_host(&self, simple: u32) -> bool {
        self.kind(simple) == SimpleKind::PseudoClass && matches!(self.name(simple), "host" | "host-context")
    }

    fn simple_specificity(&self, simple: u32) -> i64 {
        match self.kind(simple) {
            SimpleKind::Universal => 0,
            SimpleKind::Type | SimpleKind::PseudoElement => 1,
            SimpleKind::Id => 1_000_000,
            _ => {
                let Some(list) = self.inner.get(&simple) else { return 1000 };
                match unvendor(self.name(simple)) {
                    "where" => 0,
                    "is" | "not" | "has" | "matches" => {
                        list.iter().map(|c| self.specificity[c.id as usize]).max().unwrap_or(0)
                    }
                    "nth-child" | "nth-last-child" => {
                        1000 + list.iter().map(|c| self.specificity[c.id as usize]).max().unwrap_or(0)
                    }
                    _ => 1000,
                }
            }
        }
    }

    // ---- conversion -----------------------------------------------------

    /// The next number for a complex selector. `of` is one that it was made
    /// from.
    fn next(&mut self, of: u32) -> u32 {
        self.born.push(self.born[of as usize]);
        self.born.len() as u32 - 1
    }

    /// The same for one that Dart Sass takes only the first compound of `of`
    /// for in messages.
    fn next_first(&mut self, of: u32, extent: Extent) -> u32 {
        self.born.push(Born { extent, ..self.born[of as usize] });
        self.born.len() as u32 - 1
    }

    fn compound(&mut self, simples: &[u32]) -> R<u32> {
        if !self.exact {
            for &s in simples {
                let simple = self.sels.simple_at(s);
                if simple.same != s {
                    return self.uncertain();
                }
                if simple.inner != NONE && !self.inner.contains_key(&s) {
                    let list = self.list(simple.inner)?;
                    self.inner.insert(s, list);
                }
            }
        }
        Ok(self.join(simples))
    }

    /// The compound of these simple selectors.
    fn join(&mut self, simples: &[u32]) -> u32 {
        let (id, new) = self.compounds.intern(simples);
        if new && self.exact {
            let keys: Tokens = simples.iter().map(|&s| self.key(s)).collect();
            let (ids, all) = &mut self.same_compounds;
            ids.push(all.intern(&keys).0);
        }
        id
    }

    fn complex(&mut self, tokens: &[u32]) -> u32 {
        let (id, new) = self.complexes.intern(tokens);
        if new {
            let simples = tokens.iter().filter(|&&t| !is_comb(t)).flat_map(|&t| self.compounds.get(t));
            // Repeated `:not()` can make it more than any integer holds.
            let sum = simples.clone().fold(0i64, |sum, &s| sum.saturating_add(self.simple_specificity(s)));
            self.specificity.push(sum);
            let contents = simples.fold(Contents { needs: 0, has: 0 }, |Contents { needs, has }, &s| {
                if self.has_argument_list(s) {
                    return Contents { needs, has: u64::MAX };
                }
                let bit = 1 << (mix(u64::from(self.key(s)), 0) >> 58);
                let any = self.kind(s) == SimpleKind::Universal
                    || self.kind(s) == SimpleKind::Type && self.qualified(s).0 == Some("*");
                Contents { needs: if any { needs } else { needs | bit }, has: has | bit }
            });
            self.contents.push(contents);
            if self.exact {
                let key = |&t: &u32| if is_comb(t) { t } else { self.same_compounds.0[t as usize] };
                let keys: Tokens = tokens.iter().map(key).collect();
                let (ids, all) = &mut self.same_complexes;
                ids.push(all.intern(&keys).0);
            }
        }
        id
    }

    /// A complex selector whose simple selectors are given one by one.
    fn split(&mut self, simples: &[u32], line_break: bool, me: u32) -> R<Cx> {
        let mut tokens = Vec::with_capacity(4);
        for part in simples.split_inclusive(|&t| is_comb(t)) {
            let (compound, comb) = match part.split_last() {
                Some((&last, rest)) if is_comb(last) => (rest, last),
                _ => (part, DESC),
            };
            if !compound.is_empty() {
                tokens.push(self.compound(compound)?);
            }
            if comb != DESC {
                tokens.push(comb);
            }
        }
        Ok(Cx { id: self.complex(&tokens), line_break, me })
    }

    /// A selector list. With `exact`, each has places of its own.
    fn list(&mut self, sel: u32) -> R<Vec<Cx>> {
        let written = self.write(sel, (NONE, 0))?;
        self.split_all(&written)
    }

    /// The reverse of `split`.
    fn join_tokens(&self, c: Cx) -> Written {
        let mut tokens = Vec::new();
        for &t in self.complexes.get(c.id) {
            if is_comb(t) {
                tokens.push(t);
                continue;
            }
            if tokens.last().is_some_and(|&last| !is_comb(last)) {
                tokens.push(DESC);
            }
            tokens.extend_from_slice(self.compounds.get(t));
        }
        Written { tokens, line_break: c.line_break, me: c.me }
    }

    fn split_all(&mut self, list: &[Written]) -> R<Vec<Cx>> {
        list.iter().map(|c| self.split(&c.tokens, c.line_break, c.me)).collect()
    }

    /// The selector of a rule before any `@extend`.
    fn top_list(&mut self, node: u32) -> R<Vec<Cx>> {
        if self.exact {
            let written = self.written_at(node)?;
            return self.split_all(&written);
        }
        let list = self.list(self.out.nodes[node as usize].a)?;
        self.keep(&list);
        let argument = |c: &Cx| {
            let compounds = self.complexes.get(c.id).iter().filter(|&&t| !is_comb(t));
            compounds.flat_map(|&t| self.compounds.get(t)).any(|&s| self.has_argument_list(s))
        };
        if list.iter().any(argument) {
            // The rule around it may be in an argument, as in `:is(&)`.
            if let Ok(i) = self.nested.binary_search_by_key(&node, |n| n.node) {
                let parent = self.list(self.out.nodes[self.nested[i].parent as usize].a)?;
                self.keep(&parent);
            }
        }
        Ok(list)
    }

    /// Notes that this is the selector of a rule as it was written.
    fn keep(&mut self, list: &[Cx]) {
        if !list.iter().all(|c| self.hidden(c.id)) {
            self.store.originals.extend(list.iter().map(|c| c.me));
            self.store.original_ids.extend(list.iter().map(|c| c.id));
        }
    }

    // ---- places ---------------------------------------------------------

    /// A new place for a simple selector. `inner` is its argument.
    fn place(&mut self, simple: u32, inner: Option<Vec<Cx>>) -> u32 {
        self.simples.push(simple);
        let id = self.simples.len() as u32 - 1;
        if let Some(inner) = inner {
            self.inner.insert(id, inner);
        }
        id
    }

    /// The same with the argument as it is written.
    fn write_simple(&mut self, simple: u32) -> R<u32> {
        let inner = self.sels.simple_at(simple).inner;
        let inner = if inner == NONE { None } else { Some(self.list(inner)?) };
        Ok(self.place(simple, inner))
    }

    /// Numbers the selectors in a list. `at` is the node of the rule and the
    /// place of the first one in its list.
    fn write(&mut self, sel: u32, at: (u32, u32)) -> R<Vec<Written>> {
        let complexes = self.sels.complexes_of(sel).to_vec();
        let mut list = Vec::with_capacity(complexes.len());
        for (k, c) in complexes.into_iter().enumerate() {
            let mut tokens = self.sels.tokens_of(c).to_vec();
            if self.exact {
                for t in tokens.iter_mut().filter(|t| !is_comb(**t)) {
                    *t = self.write_simple(*t)?;
                }
            }
            self.born.push(Born { node: at.0, part: at.1 + k as u32, extent: Extent::Whole });
            list.push(Written { tokens, line_break: c.line_break, me: self.born.len() as u32 - 1 });
        }
        Ok(list)
    }

    /// The selector of the rule `node` with a place for each part.
    fn written_at(&mut self, node: u32) -> R<Vec<Written>> {
        if let Some(known) = self.written.get(&node) {
            return Ok(known.clone());
        }
        let list = match self.nested.binary_search_by_key(&node, |n| n.node) {
            Ok(i) => {
                let Nested { selector, parent, implicit, .. } = self.nested[i];
                let parents = self.written_at(parent)?;
                let own = self.write(selector, (node, 0))?;
                self.nest(&own, &parents, implicit)?
            }
            Err(_) => self.write(self.out.nodes[node as usize].a, (node, 0))?,
        };
        let mut complexes = self.sels.complexes_of(self.out.nodes[node as usize].a).iter();
        let printed = |&t: &u32| if is_comb(t) { t } else { self.simples[t as usize] };
        let same = |c: &Written| {
            complexes.next().is_some_and(|&o| c.tokens.iter().map(printed).eq(self.sels.tokens_of(o).iter().copied()))
        };
        if !list.iter().all(same) {
            return unsupported("an @extend in a rule nested like this");
        }
        let split = self.split_all(&list)?;
        self.keep(&split);
        self.written.insert(node, list.clone());
        Ok(list)
    }

    /// The same as `Sels::resolve_selector`, but it follows each part: what is
    /// combined with several parents, or what several children are combined with,
    /// was still written only once.
    fn nest(&mut self, list: &[Written], parents: &[Written], implicit: bool) -> R<Vec<Written>> {
        let mut all: Vec<Vec<Written>> = Vec::new();
        for c in list {
            let (own, me) = (&c.tokens, c.me);
            let has_parent = |x: &Self, t: u32| !is_comb(t) && x.sels.has_parent(x.simples[t as usize]);
            if !own.iter().any(|&t| has_parent(self, t)) {
                if !implicit {
                    all.push(vec![c.clone()]);
                    continue;
                }
                let mut nested = Vec::with_capacity(parents.len());
                for p in parents {
                    let tokens = without_spare_spaces([&p.tokens[..], &[DESC], own].concat());
                    nested.push(Written { tokens, line_break: c.line_break || p.line_break, me: self.next(me) });
                }
                all.push(nested);
                continue;
            }
            let suffix = |x: &Self, t: u32| {
                let is_parent = !is_comb(t) && x.kind(t) == SimpleKind::Parent;
                is_parent.then(|| x.sels.simple_text(x.v, x.printed(t)).len() > 1)
            };
            if own.len() == 1 && suffix(self, own[0]) == Some(false) {
                all.push(parents.to_vec());
                continue;
            }
            let mut results = vec![Written { tokens: Vec::new(), line_break: false, me: NONE }];
            let nothing = [Written { tokens: Vec::new(), line_break: false, me }];
            for part in own.split_inclusive(|&t| is_comb(t)) {
                let first = results[0].me == NONE && part.iter().any(|&t| has_parent(self, t));
                let me = if first { self.next_first(me, Extent::First) } else { me };
                let suffixed = suffix(self, part[0]);
                let mut ways = Vec::new();
                for p in if suffixed.is_some() { parents } else { &nothing } {
                    let mut way = p.tokens.clone();
                    if suffixed == Some(true) {
                        let last = way.last_mut().unwrap();
                        let simple = self.sels.with_suffix(self.v, self.printed(*last), self.printed(part[0]), 0)?;
                        *last = self.place(simple, None);
                    }
                    for &t in &part[usize::from(suffixed.is_some())..] {
                        way.push(if has_parent(self, t) {
                            let inner: Vec<Written> = self.inner[&t].iter().map(|&c| self.join_tokens(c)).collect();
                            let inner = self.nest(&inner, parents, false)?;
                            let inner = self.split_all(&inner)?;
                            self.place_with(self.printed(t), inner)
                        } else {
                            t
                        });
                    }
                    // A message about it points at the parent if it starts with `&`.
                    let bare = suffixed == Some(false) && part[1..].iter().all(|&t| is_comb(t));
                    ways.push(Written { tokens: way, line_break: p.line_break, me: if bare { p.me } else { me } });
                }
                let follow = |r: &Written, w: &Written| Written {
                    tokens: [&r.tokens[..], &w.tokens[..]].concat(),
                    line_break: r.line_break || w.line_break,
                    me: if r.me == NONE {
                        w.me
                    } else if part.iter().any(|&t| has_parent(self, t)) {
                        r.me
                    } else {
                        me
                    },
                };
                results = results.iter().flat_map(|r| ways.iter().map(|w| follow(r, w))).collect();
            }
            for r in &mut results {
                r.tokens = without_spare_spaces(std::mem::take(&mut r.tokens));
                r.me = self.next(r.me);
            }
            all.push(results);
        }
        // The first result of each, then the second of each, and so on.
        let most = all.iter().map(Vec::len).max().unwrap_or(0);
        Ok((0..most).flat_map(|round| all.iter().filter_map(move |a| a.get(round))).cloned().collect())
    }

    /// The simple selector `s` of the table with another argument.
    fn place_with(&mut self, s: u32, list: Vec<Cx>) -> u32 {
        let inner = self.add_list(&list);
        let id = self.sels.simple_with(self.v, s, inner);
        if self.exact {
            return self.place(id, Some(list));
        }
        self.inner.entry(id).or_insert(list);
        id
    }

    /// Stores a list as a selector the output can print.
    fn add_list(&mut self, list: &[Cx]) -> u32 {
        let mut complexes = Vec::with_capacity(list.len());
        for c in list {
            let mut tokens = self.join_tokens(*c).tokens;
            tokens.iter_mut().filter(|t| !is_comb(**t)).for_each(|t| *t = self.printed(*t));
            complexes.push((tokens, c.line_break));
        }
        self.sels.build(&complexes)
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
                    None => compound.push(s),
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
                if !host && !self.has_argument_list(s) && compound.iter().any(|&c| self.is_host(c)) {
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
        namespace_and_name(self.sels.simple_text(self.v, self.printed(simple)))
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
        Some(if self.exact { self.place(unified, None) } else { unified })
    }

    fn unify_ids(&mut self, one: u32, two: u32) -> Option<u32> {
        let (one, two) = (self.compounds.get(one).to_vec(), self.compounds.get(two).to_vec());
        let unified = self.unify(&one, &two)?;
        Some(self.join(&unified))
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
                if trailing.is_some_and(|t| t != last) {
                    return None;
                }
                trailing = Some(last);
                last = complex.pop().filter(|&t| !is_comb(t))?;
            }
            base = Some(match base {
                None => last,
                Some(base) => self.unify_ids(base, last)?,
            });
            if let [only] = complex[..] {
                if is_comb(only) {
                    if leading.is_some_and(|l| l != only) {
                        return None;
                    }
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
        Some(self.weave(complexes))
    }

    // ---- weaving --------------------------------------------------------

    /// Every order in which the parents of nested selectors can combine.
    fn weave(&mut self, complexes: Vec<Tokens>) -> Vec<Tokens> {
        let mut complexes = complexes.into_iter();
        let mut prefixes = vec![complexes.next().unwrap()];
        for mut complex in complexes {
            // The last compound, with the combinators after it.
            let trail = complex.iter().rev().take_while(|&&t| is_comb(t)).count();
            let target = complex.split_off(complex.len().saturating_sub(trail + 1));
            if complex.iter().all(|&t| is_comb(t)) {
                // Only the combinators that it starts with are left.
                for p in &mut prefixes {
                    if !complex.is_empty() && p.last() == Some(&DESC) {
                        p.pop();
                    }
                    p.extend_from_slice(&complex);
                    p.extend_from_slice(&target);
                }
                continue;
            }
            let mut next = Vec::new();
            for prefix in &prefixes {
                for mut woven in self.weave_parents(prefix, &complex).unwrap_or_default() {
                    woven.extend_from_slice(&target);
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
        let initial = merge_runs(&one[..lead_one], &two[..lead_two])?;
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
            if a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| self.same_compound(a, b)) {
                return Some(a.clone());
            }
            if is_comb(a[0]) || is_comb(b[0]) {
                return None;
            }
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
        Some(paths(&choices).into_iter().map(|p| p.concat()).collect())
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
                result.push(vec![merge_runs(&a, &b)?]);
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
            let Some(list) = self.inner.get(&other) else { return false };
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
        let list = &self.inner[&s];
        let same_name = |kind: SimpleKind| {
            compound
                .iter()
                .filter(move |&&o| self.kind(o) == kind && self.name(o) == name)
                .filter_map(|o| self.inner.get(o))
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
                            && self.inner.get(&o).is_some_and(|other| self.list_super(other, &[c]))
                    }
                })
            }),
            "current" => same_name(self.kind(s)).any(|other| {
                other.len() == list.len() && other.iter().zip(list).all(|(a, b)| self.same_complex(a.id, b.id))
            }),
            "nth-child" | "nth-last-child" => compound.iter().any(|&o| {
                self.is_pseudo(o)
                    && self.inner.get(&o).is_some_and(|other| {
                        self.before_selectors(o) == self.before_selectors(s) && self.list_super(list, other)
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
        if self.contents[one as usize].needs & !self.contents[two as usize].has != 0 {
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

    fn itself(&mut self, simples: &[u32]) -> R<Ext> {
        let compound = self.compound(simples)?;
        let id = self.complex(&[compound]);
        Ok(Ext {
            // It is new wherever it goes.
            extender: Cx { id, line_break: false, me: NONE },
            media: NONE,
            optional: true,
            origin: NONE,
            by: NONE,
            itself: true,
        })
    }

    fn extend_list(&mut self, list: &[Cx], new: New, media: u32) -> R<Option<Vec<Cx>>> {
        let mut extended: Option<Vec<Cx>> = None;
        for (i, &complex) in list.iter().enumerate() {
            match (self.extend_complex(complex, new, media)?, &mut extended) {
                (Some(result), Some(all)) => all.extend(result),
                (Some(result), None) => {
                    let mut all = list[..i].to_vec();
                    all.extend(result);
                    extended = Some(all);
                }
                (None, Some(all)) => all.push(complex),
                (None, None) => {}
            }
        }
        let Some(all) = extended else { return Ok(None) };
        self.trim(all, true, |x, c| x.store.originals.contains(&c.me)).map(Some)
    }

    fn hidden(&self, complex: u32) -> bool {
        self.complexes.get(complex).iter().any(|&t| {
            !is_comb(t)
                && self.compounds.get(t).iter().any(|&s| {
                    self.kind(s) == SimpleKind::Placeholder
                        || self.name_of_pseudo(s).is_some_and(|n| n != "not")
                            && self.inner.get(&s).is_some_and(|l| l.iter().all(|c| self.hidden(c.id)))
                })
        })
    }

    fn extend_complex(&mut self, complex: Cx, new: New, media: u32) -> R<Option<Vec<Cx>>> {
        let tokens = self.complexes.get(complex.id);
        if !tokens.iter().any(|&t| !is_comb(t) && self.can_change(t, new)) {
            return Ok(None);
        }
        let tokens = tokens.to_vec();
        let single = |t: u32| (vec![t], false, NONE);
        let in_original = self.store.originals.contains(&complex.me);
        let mut options: Option<Vec<Vec<(Tokens, bool, u32)>>> = None;
        for (i, &t) in tokens.iter().enumerate() {
            let extended = if is_comb(t) {
                None
            } else {
                let followed = tokens.get(i + 1).is_some_and(|&t| is_comb(t));
                self.extend_compound(t, new, media, in_original, followed)?
            };
            if let (Some(extended), None, [_, ..]) = (&extended, &options, &tokens[..i]) {
                if tokens[..i].iter().all(|&t| is_comb(t)) {
                    // What the selector starts with is not something to weave.
                    let with_lead = |c: &Cx| {
                        let new = self.complexes.get(c.id);
                        let rest = if is_comb(new[0]) { new.strip_prefix(&tokens[..i])? } else { new };
                        let line_break = complex.line_break || c.line_break;
                        (!is_comb(rest[0])).then(|| ([&tokens[..i], rest].concat(), line_break, NONE))
                    };
                    options = Some(vec![extended.iter().filter_map(with_lead).collect()]);
                    continue;
                }
            }
            if let Some(extended) = extended {
                let all = options.get_or_insert_with(|| tokens[..i].iter().map(|&t| vec![single(t)]).collect());
                let of = |c: Cx| (self.complexes.get(c.id).to_vec(), c.line_break, c.me);
                all.push(extended.into_iter().map(of).collect());
            } else if let Some(all) = &mut options {
                all.push(vec![single(t)]);
            }
        }
        let Some(options) = options else { return Ok(None) };
        let mut result = Vec::new();
        let mut first = true;
        self.work = self.work.saturating_add(size(&options));
        if self.work > MOST_WORK {
            return unsupported(TOO_MUCH);
        }
        for path in paths(&options) {
            let line_break = complex.line_break || path.iter().any(|p| p.1);
            // A lone part goes into the result as it is, unless it needs another
            // line break. With combinators after it only the place stays.
            let combinators = path[1..].iter().all(|p| is_comb(p.0[0]));
            let lone = Some(&path[0]).filter(|p| combinators && (p.1 || !complex.line_break) && !is_comb(p.0[0]));
            let (kept, from) = match lone {
                Some(&(_, _, me)) if me != NONE => (if path.len() == 1 { me } else { NONE }, self.next(me)),
                // This is the extended selector itself.
                Some((tokens, ..)) if tokens.len() == 1 && self.compounds.get(tokens[0]).len() == 1 => {
                    (NONE, self.next_first(complex.me, Extent::FirstAlone))
                }
                _ => (NONE, complex.me),
            };
            for tokens in self.weave(path.into_iter().map(|p| p.0).collect()) {
                let me = if kept == NONE { self.next(from) } else { kept };
                let id = self.complex(&tokens);
                if first && self.store.originals.contains(&complex.me) {
                    self.store.originals.insert(me);
                    self.store.original_ids.insert(id);
                }
                if first || !adjacent_combinators(&tokens) {
                    result.push(Cx { id, line_break, me });
                }
                first = false;
            }
        }
        if self.work > MOST_WORK {
            return unsupported(TOO_MUCH);
        }
        if self.fails {
            return unsupported(FAILS);
        }
        Ok(Some(result))
    }

    /// Whether a compound has an extended selector, or an argument that may.
    fn can_change(&self, compound: u32, new: New) -> bool {
        self.compounds.get(compound).iter().any(|&s| {
            self.has_argument_list(s)
                || match new {
                    New::One(target, _) => self.key(s) == target,
                    New::Many(all) => all.contains_key(&self.key(s)),
                    New::All => self.store.extensions.contains_key(&self.key(s)),
                }
        })
    }

    /// `followed` says whether a combinator comes after the compound.
    fn extend_compound(
        &mut self,
        compound: u32,
        new: New,
        media: u32,
        in_original: bool,
        followed: bool,
    ) -> R<Option<Vec<Cx>>> {
        if !self.can_change(compound, new) {
            return Ok(None);
        }
        let simples = self.compounds.get(compound).to_vec();
        let mut options: Option<Vec<Vec<Ext>>> = None;
        let mut used = Vec::new();
        for (i, &s) in simples.iter().enumerate() {
            let extended = self.extend_simple(s, new, media, &mut used)?;
            if options.is_none() && !extended.is_empty() {
                options = Some(if i > 0 { vec![vec![self.itself(&simples[..i])?]] } else { Vec::new() });
            }
            if let Some(options) = &mut options {
                if extended.is_empty() {
                    options.push(vec![self.itself(&[s])?]);
                } else {
                    options.extend(extended);
                }
            }
        }
        let Some(options) = options else { return Ok(None) };
        if let (Mode::AllTargets | Mode::Replace, New::Many(all)) = (self.mode, new) {
            // A single one may also be in the argument of a pseudo selector.
            if all.len() > 1 && !all.keys().all(|target| used.contains(target)) {
                return Ok(None);
            }
        }
        let other_media = |e: &&Ext| e.media != NONE && e.media != media;
        if let [only] = &options[..] {
            if let Some(&ext) = only.iter().find(other_media) {
                return self.media_clash(ext);
            }
            let all: Vec<Cx> =
                only.iter().map(|e| e.extender).filter(|c| !self.is_useless(self.complexes.get(c.id))).collect();
            return Ok(Some(all).filter(|all| !all.is_empty()));
        }
        let mut unified: Vec<Cx> = Vec::new();
        for (i, path) in paths(&options).into_iter().enumerate() {
            let original = i == 0 && self.mode != Mode::Replace;
            let mut own: Vec<u32> = Vec::new();
            let mut others: Vec<Tokens> = Vec::new();
            for e in &path {
                let tokens = self.complexes.get(e.extender.id);
                if original || e.itself {
                    own.extend_from_slice(self.compounds.get(tokens[tokens.len() - 1]));
                } else {
                    others.push(tokens.to_vec());
                }
            }
            if !own.is_empty() {
                others.insert(0, vec![self.compound(&own)?]);
            }
            let Some(complexes) = self.unify_complex(others) else { continue };
            if let Some(&ext) = path.iter().find(other_media) {
                return self.media_clash(ext);
            }
            let line_break = path.iter().any(|e| e.extender.line_break);
            for tokens in complexes {
                let id = self.complex(&tokens);
                if original || !self.is_useless(&tokens) {
                    unified.push(Cx { id, line_break, me: NONE });
                }
            }
        }
        let first = unified.first().map(|c| c.id).filter(|_| self.mode != Mode::Replace);
        self.trim(unified, !followed, |x, c| in_original && first.is_some_and(|f| x.same_complex(f, c.id))).map(Some)
    }

    /// Whether two combinators stand together, or any is in a wrong place in the
    /// argument of a pseudo selector. Dart Sass does not add such results.
    fn is_useless(&self, complex: &[u32]) -> bool {
        let mut compounds = complex.iter().filter(|&&t| !is_comb(t));
        adjacent_combinators(complex) || compounds.any(|&t| self.compounds.get(t).iter().any(|&s| self.simple(s).bogus))
    }

    /// The alternatives for one simple selector, or nothing if it has none.
    /// Adds the targets it found to `used`.
    fn extend_simple(&mut self, s: u32, new: New, media: u32, used: &mut Vec<u32>) -> R<Vec<Vec<Ext>>> {
        if self.has_argument_list(s) {
            if let Some(pseudos) = self.extend_pseudo(s, new, media)? {
                let mut all = Vec::with_capacity(pseudos.len());
                for p in pseudos {
                    all.push(match self.alternatives(p, new, used)? {
                        Some(a) => a,
                        None => vec![self.itself(&[p])?],
                    });
                }
                return Ok(all);
            }
        }
        Ok(self.alternatives(s, new, used)?.into_iter().collect())
    }

    fn alternatives(&mut self, s: u32, new: New, used: &mut Vec<u32>) -> R<Option<Vec<Ext>>> {
        let key = self.key(s);
        let extenders = match new {
            New::One(target, list) if target == key => list,
            New::One(..) => return Ok(None),
            New::Many(all) => match all.get(&key) {
                Some(list) => &list[..],
                None => return Ok(None),
            },
            New::All => match self.store.extensions.get(&key) {
                Some(list) => &list[..],
                None => return Ok(None),
            },
        };
        let mut all = Vec::with_capacity(extenders.len() + 1);
        all.extend_from_slice(extenders);
        if self.mode != Mode::Normal {
            used.push(key);
        }
        if self.mode != Mode::Replace {
            all.insert(0, self.itself(&[s])?);
        }
        Ok(Some(all))
    }

    /// Extends the argument of `:not()` and similar.
    fn extend_pseudo(&mut self, s: u32, new: New, media: u32) -> R<Option<Vec<u32>>> {
        let list = self.inner[&s].clone();
        let Some(extended) = self.extend_list(&list, new, media)? else { return Ok(None) };
        // What `&` or an `@extend` put there can count as original.
        if !self.exact && list.iter().any(|c| self.store.original_ids.contains(&c.id)) {
            return self.uncertain();
        }
        let name = self.name(s);
        let plain = unvendor(name);
        let len = |e: &Self, id: u32| e.complexes.get(id).iter().filter(|&&t| !is_comb(t)).count();
        // `:not(.a .b)` is not valid everywhere, so drop such results if the
        // source did not use the form and something simpler remains.
        let simpler = plain == "not"
            && list.iter().all(|c| len(self, c.id) <= 1)
            && extended.iter().any(|c| len(self, c.id) == 1);
        let mut complexes: Vec<Cx> = Vec::with_capacity(extended.len());
        for c in extended {
            if simpler && len(self, c.id) > 1 {
                continue;
            }
            let nested = match *self.complexes.get(c.id) {
                [only] if !is_comb(only) => match *self.compounds.get(only) {
                    [simple] if self.has_argument_list(simple) => Some(simple),
                    _ => None,
                },
                _ => None,
            };
            let Some(nested) = nested else {
                complexes.push(c);
                continue;
            };
            let flatten = match plain {
                "not" => matches!(unvendor(self.name(nested)), "matches" | "is" | "where"),
                "has" | "host" | "host-context" | "slotted" => {
                    complexes.push(c);
                    continue;
                }
                _ => self.before_selectors(nested) == self.before_selectors(s),
            };
            if flatten {
                complexes.extend_from_slice(&self.inner[&nested]);
            }
        }
        if plain == "not" && list.len() == 1 {
            if complexes.is_empty() {
                return Ok(None);
            }
            let mut all = Vec::with_capacity(complexes.len());
            for c in complexes {
                all.push(self.place_with(self.printed(s), vec![c]));
            }
            return Ok(Some(all));
        }
        if complexes.is_empty() {
            return unsupported("a selector that makes Dart Sass crash");
        }
        Ok(Some(vec![self.place_with(self.printed(s), complexes)]))
    }

    fn compound_source(&self, compound: u32) -> i64 {
        let of = |s: &u32| self.store.source_specificity.get(s).copied().unwrap_or(0);
        self.compounds.get(compound).iter().map(of).max().unwrap_or(0)
    }

    /// Drops selectors that another one in the list makes redundant. Without
    /// `compare` it only drops repeated originals: to Dart Sass, a selector
    /// that ends with a combinator is never redundant.
    fn trim(&mut self, list: Vec<Cx>, compare: bool, original: impl Fn(&Self, &Cx) -> bool) -> R<Vec<Cx>> {
        if list.len() > 100 {
            return Ok(list);
        }
        let mut result: VecDeque<Cx> = VecDeque::with_capacity(list.len());
        let mut originals = 0;
        for (i, &c) in list.iter().enumerate().rev() {
            if original(self, &c) {
                match result.iter().take(originals).position(|r| self.same_complex(r.id, c.id)) {
                    Some(at) => {
                        let kept = result.remove(at).unwrap();
                        result.push_front(kept);
                    }
                    None => {
                        originals += 1;
                        result.push_front(c);
                    }
                }
                continue;
            }
            if !compare {
                result.push_front(c);
                continue;
            }
            let compounds = self.complexes.get(c.id).iter().filter(|&&t| !is_comb(t));
            let source = compounds.map(|&t| self.compound_source(t)).max().unwrap_or(0);
            let mut too_weak = false;
            let covers = |other: &Cx| {
                let strong = self.specificity[other.id as usize] >= source;
                let covers = (strong || !self.exact) && self.super_ids(other.id, c.id);
                too_weak |= covers && !strong;
                covers && strong
            };
            if result.iter().chain(&list[..i]).any(covers) {
                continue;
            }
            if too_weak {
                return self.uncertain();
            }
            result.push_front(c);
        }
        Ok(result.into())
    }

    // ---- replay ---------------------------------------------------------

    fn each_simple(&self, complex: u32, f: &mut impl FnMut(u32)) {
        for &t in self.complexes.get(complex).iter().filter(|&&t| !is_comb(t)) {
            for &s in self.compounds.get(t) {
                f(s);
                if let Some(list) = self.inner.get(&s) {
                    list.iter().for_each(|c| self.each_simple(c.id, f));
                }
            }
        }
    }

    fn register(&mut self, rule: u32) {
        let mut found = Vec::new();
        for c in &self.store.rules[rule as usize].selector {
            self.each_simple(c.id, &mut |s| {
                let s = self.key(s);
                if self.targets.contains(&s) {
                    found.push(s);
                }
            });
        }
        for s in found {
            if self.store.registered.insert((s, rule)) {
                self.store.containing.entry(s).or_default().push(rule);
            }
        }
    }

    #[cold]
    fn media_clash<T>(&mut self, ext: Ext) -> R<T> {
        let against = match self.changing {
            Changing::Rule(node) => Against::Rule(node, None),
            Changing::Extender(..) if !self.exact => return self.uncertain(),
            Changing::Extender(me, by) => {
                let Born { node, part, .. } = self.born[me as usize];
                Against::Rule(node, Some((part, by)))
            }
        };
        let clash = Clash { at: self.step, about: ext.by, against };
        error("You may not @extend selectors across media queries.").map_err(|e| with_clash(e, clash))
    }

    fn add_rule(&mut self, node: u32) -> R<()> {
        self.step = Some(Step::Rule(node));
        self.changing = Changing::Rule(node);
        let mut selector = self.top_list(node)?;
        let media = self.out.media(node).map_or(NONE, |n| n.a);
        let mut changed = false;
        if !self.store.extensions.is_empty() {
            if let Some(extended) = self.extend_list(&selector, New::All, media)? {
                selector = extended;
                changed = true;
            }
        }
        self.store.rules.push(Rule { nodes: node, selector, media, changed });
        self.register(self.store.rules.len() as u32 - 1);
        Ok(())
    }

    /// Merges two extensions with the same extender and target. Like Dart Sass,
    /// it forgets one that counts as optional, and with it the rules behind it.
    fn merge(at: Option<Step>, origins: &mut Vec<(u32, u32)>, old: Ext, new: Ext) -> R<Ext> {
        if old.media != NONE && new.media != NONE && old.media != new.media {
            let clash = Clash { at, about: new.by, against: Against::Extend(old.by) };
            return error("You may not @extend the same selector from within different media queries.")
                .map_err(|e| with_clash(e, clash));
        }
        Ok(if new.optional && new.media == NONE {
            old
        } else if old.optional && old.media == NONE {
            new
        } else {
            Ext {
                media: if old.media == NONE { new.media } else { old.media },
                optional: true,
                origin: match (old.origin, new.origin) {
                    (one, NONE) | (NONE, one) => one,
                    (one, other) if one == other => one,
                    pair => {
                        origins.push(pair);
                        origins.len() as u32 - 1
                    }
                },
                ..old
            }
        })
    }

    /// The place of the extension of `target` that has this extender already.
    fn extension_of(&self, target: u32, extender: Cx) -> Option<usize> {
        self.store.extensions.get(&target)?.iter().position(|e| self.same_complex(e.extender.id, extender.id))
    }

    fn new_origin(&mut self, optional: bool, by: u32) -> u32 {
        if optional {
            return NONE;
        }
        self.origins.push((NONE, by));
        self.origins.len() as u32 - 1
    }

    /// The single rules behind the extensions of a target.
    fn origins_of(&self, target: u32) -> Vec<u32> {
        let mut found = Vec::new();
        for ext in self.store.extensions.get(&target).map_or(&[][..], |s| s) {
            let mut open = vec![ext.origin];
            while let Some(origin) = open.pop() {
                if origin == NONE {
                    continue;
                }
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
        if !self.exact && target != extend.target {
            return self.uncertain();
        }
        self.step = Some(Step::Extend(by));
        let rules = self.store.containing.get(&target).cloned();
        let had_extensions = self.store.by_extender.contains_key(&target);
        let mut new: Vec<Ext> = Vec::new();
        for &extender in extenders {
            let origin = self.new_origin(extend.optional, by);
            let ext = Ext {
                extender,
                media: extend.media.map_or(NONE, |m| m.0),
                optional: extend.optional,
                origin,
                by,
                itself: false,
            };
            if let Some(i) = self.extension_of(target, extender) {
                let old = &mut self.store.sources(target)[i];
                *old = Self::merge(self.step, &mut self.origins, *old, ext)?;
                continue;
            }
            self.store.sources(target).push(ext);
            let mut simples = Vec::new();
            self.each_simple(extender.id, &mut |s| simples.push(s));
            let specificity = self.specificity[extender.id as usize];
            for s in simples {
                let key = self.key(s);
                self.store.by_extender.entry(key).or_default().push((target, ext));
                let known = self.store.source_specificity.entry(s).or_insert(specificity);
                if !self.exact {
                    *known = specificity.max(*known);
                }
            }
            if rules.is_some() || had_extensions {
                new.push(ext);
            }
        }
        if new.is_empty() {
            return Ok(());
        }
        if had_extensions {
            let list = self.store.by_extender[&target].clone();
            for (of, ext) in self.extend_extensions(list, New::One(target, &new))? {
                if of != target {
                    continue;
                }
                match new.iter_mut().find(|e| self.same_complex(e.extender.id, ext.extender.id)) {
                    Some(old) => *old = ext,
                    None => new.push(ext),
                }
            }
        }
        self.extend_rules(&rules.unwrap_or_default(), New::One(target, &new))
    }

    fn extend_rules(&mut self, rules: &[u32], new: New) -> R<()> {
        for &rule in rules {
            let r = &self.store.rules[rule as usize];
            self.changing = Changing::Rule(r.nodes);
            let (selector, media) = (r.selector.clone(), r.media);
            let Some(extended) = self.extend_list(&selector, new, media)? else { continue };
            let r = &mut self.store.rules[rule as usize];
            r.selector = extended;
            r.changed = true;
            self.register(rule);
        }
        Ok(())
    }

    /// Applies new extensions to the extenders in `list`, which are of the
    /// given targets. Returns the extensions this adds.
    fn extend_extensions(&mut self, list: Vec<(u32, Ext)>, new: New) -> R<Vec<(u32, Ext)>> {
        let mut more = Vec::new();
        for (of, ext) in list {
            self.changing = Changing::Extender(ext.extender.me, ext.by);
            let Some(selectors) = self.extend_complex(ext.extender, new, ext.media)? else {
                continue;
            };
            if selectors.is_empty() {
                return unsupported(FAILS);
            }
            let skip = usize::from(selectors.first().is_some_and(|c| self.same_complex(c.id, ext.extender.id)));
            for &extender in &selectors[skip..] {
                let ext = Ext { extender, origin: self.new_origin(ext.optional, ext.by), ..ext };
                if let Some(i) = self.extension_of(of, extender) {
                    let old = &mut self.store.sources(of)[i];
                    *old = Self::merge(self.step, &mut self.origins, *old, ext)?;
                    continue;
                }
                self.store.sources(of).push(ext);
                let compounds = self.complexes.get(extender.id).iter().filter(|&&t| !is_comb(t));
                let simples: Tokens = compounds.flat_map(|&t| self.compounds.get(t)).map(|&s| self.key(s)).collect();
                for s in simples {
                    self.store.by_extender.entry(s).or_default().push((of, ext));
                }
                more.push((of, ext));
            }
        }
        Ok(more)
    }

    // ---- modules --------------------------------------------------------

    /// Replays these `@extend`s and the rules of the modules that take part.
    fn replay(
        &mut self,
        extends: &[Extend],
        modules: &ModuleGraph,
        takes_part: &[bool],
        asked: u32,
    ) -> R<(Changed, Vec<Born>)> {
        let mut marks = modules.marks.iter().peekable();
        let mut now = 0;
        let mut index: Ids<u32> = Ids::default();
        // Which selector lists mention a target: 0 not yet known, 1 no, 2 yes.
        let (simples, lists) = self.sels.counts();
        let mut known: Vec<u8> = vec![0; lists];
        let mut targets = vec![false; simples];
        self.targets.iter().for_each(|&t| targets[t as usize] = true);
        let mut next = 0;
        let end = self.out.nodes.len() as u32;
        for i in 0..=extends.len() {
            let until = extends.get(i).map_or(end, |e| e.at);
            while next < until {
                while let Some(&(_, module)) = marks.next_if(|m| m.0 <= next) {
                    now = module as usize;
                }
                if !takes_part[now] {
                    next = marks.peek().map_or(end, |m| m.0).min(until);
                    continue;
                }
                let n = self.out.nodes[next as usize];
                if n.kind == Kind::Rule && n.b == NONE && mentions(self.sels, n.a, &targets, &mut known) {
                    if self.module != now {
                        self.switch(now);
                    }
                    index.insert(next, self.store.rules.len() as u32);
                    self.add_rule(next)?;
                }
                next += 1;
            }
            let Some(&extend) = extends.get(i) else { break };
            if self.module != extend.module as usize {
                self.switch(extend.module as usize);
            }
            let extenders = match index.get(&extend.rule) {
                Some(&r) => self.store.rules[r as usize].selector.clone(),
                None => self.top_list(extend.rule)?,
            };
            self.add_extension(extend, &extenders)?;
        }
        self.step = None;
        self.cross_modules(&modules.users_first, modules.so_far)?;
        self.switch(0);
        let (mut changed, mut born) = (Changed::default(), Vec::new());
        std::mem::swap(&mut self.store, &mut self.stores[0]);
        for store in std::mem::take(&mut self.stores) {
            for rule in store.rules.iter().filter(|r| r.changed) {
                changed.insert(rule.nodes, self.add_list(&rule.selector));
                if rule.nodes == asked {
                    born = rule.selector.iter().map(|c| self.born[c.me as usize]).collect();
                }
            }
        }
        if self.work > MOST_WORK {
            return unsupported(TOO_MUCH);
        }
        Ok((changed, born))
    }

    fn switch(&mut self, module: usize) {
        std::mem::swap(&mut self.store, &mut self.stores[self.module]);
        std::mem::swap(&mut self.store, &mut self.stores[module]);
        self.module = module;
    }

    /// Adds the extensions of modules that use this one.
    fn add_extensions(&mut self, users: &[usize]) -> R<()> {
        let mut new: Ids<Sources> = Ids::default();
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
                let known = self.store.by_extender.get(&target);
                extenders.extend_from_slice(known.map_or(&[], |k| k));
                let containing = self.store.containing.get(&target);
                for &r in containing.map_or(&[][..], |c| c) {
                    if !rules.contains(&r) {
                        rules.push(r);
                    }
                }
                let matters = known.is_some() || containing.is_some();
                for &ext in &from.extensions[&target] {
                    let mut ext = ext;
                    match self.extension_of(target, ext.extender) {
                        Some(i) => {
                            let old = &mut self.store.sources(target)[i];
                            ext = Self::merge(self.step, &mut self.origins, *old, ext)?;
                            *old = ext;
                        }
                        None => self.store.sources(target).push(ext),
                    }
                    if matters {
                        let new = new.entry(target).or_default();
                        match new.iter_mut().find(|e| self.same_complex(e.extender.id, ext.extender.id)) {
                            // It can have got media queries by now.
                            Some(known) => *known = Ext { extender: known.extender, ..ext },
                            None => new.push(ext),
                        }
                    }
                }
            }
            self.stores[user] = from;
        }
        if new.is_empty() {
            return Ok(());
        }
        self.extend_extensions(extenders, New::Many(&new))?;
        self.extend_rules(&rules, New::Many(&new))
    }

    /// Carries every extension to the modules it reaches. `order` lists the
    /// modules, each before the ones it uses. Fails if one matches nothing, but
    /// not `so_far`.
    fn cross_modules(&mut self, order: &[usize], so_far: bool) -> R<()> {
        let mut users: Vec<Vec<usize>> = vec![Vec::new(); self.stores.len()];
        let mut unmatched: Vec<(u32, u32)> = Vec::new();
        for &module in order {
            self.switch(module);
            for &target in &self.store.targets {
                if !self.store.contains(target) {
                    unmatched.extend(self.origins_of(target).iter().map(|&o| (target, o)));
                }
            }
            let mut own: Vec<u32> = unmatched.iter().map(|u| u.0).filter(|&t| self.store.contains(t)).collect();
            own.dedup();
            self.add_extensions(&users[module])?;
            for target in own {
                let found = self.origins_of(target);
                unmatched.retain(|(_, origin)| !found.contains(origin));
            }
            if !self.store.extensions.is_empty() {
                for &up in self.upstream[module] {
                    users[up as usize].push(module);
                }
            }
        }
        if let Some(&(target, origin)) = unmatched.first().filter(|_| !so_far) {
            let target = self.sels.simple_text(self.v, target);
            let message =
                format!("The target selector was not found.\nUse \"@extend {target} !optional\" to avoid this error.");
            return error_at(message, Marks::at(self.all[self.origins[origin as usize].1 as usize].span));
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
fn merge_runs(one: &[u32], two: &[u32]) -> Option<Tokens> {
    let shared = common(one, two, |a, b| (a == b).then_some(*a));
    if shared == one {
        Some(two.to_vec())
    } else if shared == two {
        Some(one.to_vec())
    } else {
        None
    }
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

#[cold]
fn with_clash(mut e: Box<Error>, clash: Clash) -> Box<Error> {
    e.clash = Some(clash);
    e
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

    pub fn place(&self, i: u32) -> (Span, Option<(Span, u32)>) {
        let Extend { span, media, at, .. } = self.all[i as usize];
        (span, media.map(|m| (m.1, at)))
    }

    pub fn target<'a>(&self, v: &Values<'a>, sels: &Sels, i: u32) -> &'a str {
        sels.simple_text(v, self.all[i as usize].target)
    }

    /// Notes that the rule `node` is nested in the rule `parent`.
    #[inline(always)]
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

    /// When a step was, as the number of the next node.
    pub fn when(&self, step: Step) -> u32 {
        match step {
            Step::Extend(i) => self.all[i as usize].at,
            Step::Rule(node) => node,
        }
    }

    /// Whether an `@extend` so far has a target in this selector.
    pub fn change(&self, sels: &Sels, sel: u32, module: u32) -> bool {
        let most = self.all.iter().map(|e| sels.simple_at(e.target).same as usize + 1).max().unwrap_or(0);
        let mut targets = vec![false; most];
        let own = self.all.iter().filter(|e| e.module == module);
        own.for_each(|e| targets[sels.simple_at(e.target).same as usize] = true);
        mentions(sels, sel, &targets, &mut vec![0; sel as usize + 1])
    }

    pub fn add(&mut self, v: &mut Values, sels: &mut Sels, out: &Out, text: u32, optional: bool, site: Site) -> R<()> {
        let Site { node, media, module, span } = site;
        let n = &out.nodes[node as usize];
        let rule = if n.b == NONE { node } else { n.b };
        self.bogus |= sels.bogus(out.nodes[rule as usize].a).1 != Bogus::No;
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

    /// The final selector of every rule that these modules extend.
    pub fn run(&self, v: &mut Values, sels: &mut Sels, out: &Out, modules: &ModuleGraph) -> R<Changed> {
        self.run_for(v, sels, out, modules, NONE).map(|done| done.0)
    }

    /// Where each part of the selector of `rule` was written.
    pub fn born(&self, v: &mut Values, sels: &mut Sels, out: &Out, rule: u32) -> R<Vec<Born>> {
        let mut x = Extender::new(v, sels, out, Mode::Normal, true);
        x.nested = &self.nested;
        let written = x.written_at(rule)?;
        Ok(written.iter().map(|c| x.born[c.me as usize]).collect())
    }

    /// The same as `run`, and as `born` if there is a `rule` that it changes.
    pub fn run_for(
        &self,
        v: &mut Values,
        sels: &mut Sels,
        out: &Out,
        modules: &ModuleGraph,
        rule: u32,
    ) -> R<(Changed, Vec<Born>)> {
        let mut takes_part = vec![false; modules.upstream.len()];
        modules.users_first.iter().for_each(|&m| takes_part[m] = true);
        let some;
        let mut extends = &self.all;
        if modules.users_first.len() < takes_part.len() {
            some = extends.iter().filter(|e| takes_part[e.module as usize]).copied().collect();
            extends = &some;
        }
        let mut exact = rule != NONE;
        loop {
            let mut x = Extender::new(v, sels, out, Mode::Normal, exact);
            x.targets = extends.iter().map(|e| x.sels.simple_at(e.target).same).collect();
            x.upstream = &modules.upstream;
            x.all = &self.all;
            x.nested = &self.nested;
            x.stores = modules.upstream.iter().map(|_| Store::default()).collect();
            let result = x.replay(extends, modules, &takes_part, rule);
            if !x.uncertain {
                return result;
            }
            exact = true;
        }
    }
}

/// `selector.is-superselector()`.
pub fn is_super(v: &mut Values, sels: &mut Sels, out: &Out, one: u32, two: u32) -> R<bool> {
    let mut x = Extender::new(v, sels, out, Mode::Normal, true);
    let (one, two) = (x.list(one)?, x.list(two)?);
    Ok(x.list_super(&one, &two))
}

/// `selector.unify()`. None if nothing matches both.
pub fn unify(v: &mut Values, sels: &mut Sels, out: &Out, one: u32, two: u32) -> R<Option<u32>> {
    let mut x = Extender::new(v, sels, out, Mode::Normal, true);
    let (one, two) = (x.list(one)?, x.list(two)?);
    let mut all = Vec::new();
    for a in &one {
        for b in &two {
            let both = [a, b].map(|c| x.complexes.get(c.id).to_vec());
            for tokens in x.unify_complex(both.into()).unwrap_or_default() {
                all.push(Cx { id: x.complex(&tokens), line_break: false, me: NONE });
            }
        }
    }
    Ok(if all.is_empty() { None } else { Some(x.add_list(&all)) })
}

/// `selector.extend()` and `selector.replace()`, which take a selector, the
/// targets and what extends them.
pub fn extend(v: &mut Values, sels: &mut Sels, out: &Out, [sel, targets, by]: [u32; 3], mode: Mode) -> R<u32> {
    let mut x = Extender::new(v, sels, out, mode, true);
    let mut list = x.list(sel)?;
    x.keep(&list);
    let mut sources = Sources::new();
    for extender in x.list(by)? {
        if !sources.iter().any(|e| x.same_complex(e.extender.id, extender.id)) {
            sources.push(Ext { extender, media: NONE, optional: true, origin: NONE, by: NONE, itself: false });
        }
    }
    for c in x.sels.complexes_of(targets).to_vec() {
        let tokens = x.sels.tokens_of(c);
        if tokens.iter().any(|&t| is_comb(t)) {
            let mut text = Vec::new();
            x.sels.write_complex(x.v, &mut text, c, Layout::Shown);
            return error(format!("Can't extend complex selector {}.", String::from_utf8(text).unwrap()));
        }
        let new: Ids<Sources> = tokens.iter().map(|&t| (x.sels.simple_at(t).same, sources.clone())).collect();
        if let Some(extended) = x.extend_list(&list, New::Many(&new), NONE)? {
            list = extended;
        }
    }
    Ok(x.add_list(&list))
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
