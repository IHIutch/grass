//! `@extend`, replayed at the end over the rules that can change.
//!
//! While the stylesheet runs, `@extend` only writes a log entry. At the end
//! the log and the rules are replayed in source order, but only for rules
//! that mention an extended selector; no other rule can be affected.
//!
//! Compound selectors and complex selectors are interned, so comparing two of
//! them compares ids. A complex selector here is a list of compound ids and
//! combinator tokens; two compounds in a row mean the descendant combinator.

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
    /// Text of the media queries around it, or NONE.
    media: u32,
    span: Span,
}

/// A complex selector with what the algorithm needs to know about its origin.
#[derive(Clone, Copy)]
struct Cx {
    id: u32,
    line_break: bool,
    /// Written in the source for this rule, so trimming must keep it.
    original: bool,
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
    by_hash: HashMap<u64, Vec<u32>, BuildHasherDefault<IdHasher>>,
}

impl Slices {
    fn get(&self, id: u32) -> &[u32] {
        let (start, end) = self.spans[id as usize];
        &self.data[start as usize..end as usize]
    }

    fn intern(&mut self, ids: &[u32]) -> (u32, bool) {
        let hash = ids.iter().fold(ids.len() as u64, |h, &i| mix(h, u64::from(i)));
        let known = self.by_hash.entry(hash).or_default();
        for &id in known.iter() {
            let (start, end) = self.spans[id as usize];
            if self.data[start as usize..end as usize] == *ids {
                return (id, false);
            }
        }
        let id = self.spans.len() as u32;
        known.push(id);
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
const TOO_MUCH: &str = "an @extend that gives this many selectors";

struct Extender<'e, 'a> {
    v: &'e mut Values<'a>,
    sels: &'e mut Sels,
    out: &'e Out,
    /// The modules each module uses.
    upstream: &'e [&'e [u32]],
    /// Every `@extend`.
    all: &'e [Extend],
    compounds: Slices,
    complexes: Slices,
    /// Lowest and highest specificity by complex id.
    specificity: Vec<(i32, i32)>,
    /// Every extended simple selector.
    targets: HashSet<u32, BuildHasherDefault<IdHasher>>,
    /// Simple selector to the complex ids of its selector argument.
    inner: Ids<Vec<u32>>,
    /// Simple selectors whose argument holds a complex marked as original.
    inner_original: HashSet<u32, BuildHasherDefault<IdHasher>>,
    /// The rules and extensions of the module at hand, and of the others.
    store: Store,
    stores: Vec<Store>,
    /// One `@extend` as `(NONE, its number)`, or two of these that were merged.
    origins: Vec<(u32, u32)>,
    /// What runs now, and the rule it changes, for the message about a clash.
    step: Option<(Step, u32)>,
    module: usize,
    /// How many ways to combine selectors were tried.
    work: usize,
    /// A compound that nothing else equals.
    base: [u32; 1],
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
    /// The highest specificity of an extender that contains a simple selector.
    /// Dart Sass knows it for each place a simple selector was written.
    source_specificity: Ids<i32>,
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

impl<'a> Extender<'_, 'a> {
    // ---- simple selectors -----------------------------------------------

    fn kind(&self, simple: u32) -> SimpleKind {
        self.sels.simple_at(simple).kind
    }

    fn is_pseudo(&self, simple: u32) -> bool {
        matches!(self.kind(simple), SimpleKind::PseudoClass | SimpleKind::PseudoElement)
    }

    fn has_argument_list(&self, simple: u32) -> bool {
        self.sels.simple_at(simple).inner != NONE
    }

    /// The name of a pseudo selector without colons and argument.
    fn name(&self, simple: u32) -> &'a str {
        let text = self.sels.simple_text(self.v, simple).trim_start_matches(':');
        text.split('(').next().unwrap()
    }

    fn is_host(&self, simple: u32) -> bool {
        self.kind(simple) == SimpleKind::PseudoClass && matches!(self.name(simple), "host" | "host-context")
    }

    fn simple_specificity(&self, simple: u32) -> (i32, i32) {
        match self.kind(simple) {
            SimpleKind::Universal => (0, 0),
            SimpleKind::Type | SimpleKind::PseudoElement => (1, 1),
            SimpleKind::Id => (1_000_000, 1_000_000),
            _ => match self.inner.get(&simple) {
                None => (1000, 1000),
                Some(list) => {
                    let all = list.iter().map(|&c| self.specificity[c as usize]);
                    let highest = all.clone().map(|s| s.0).fold(0, i32::max);
                    if self.name(simple) == "not" {
                        (all.map(|s| s.1).fold(0, i32::max), highest)
                    } else {
                        (all.map(|s| s.1).fold(1_000_000_000, i32::min), highest)
                    }
                }
            },
        }
    }

    // ---- conversion -----------------------------------------------------

    fn compound(&mut self, simples: &[u32]) -> R<u32> {
        for &s in simples {
            let simple = self.sels.simple_at(s);
            if simple.kind == SimpleKind::PseudoElement {
                // `:before` equals `::before` but has another id here.
                let text = self.v.text(simple.text);
                if !text.starts_with("::") {
                    let modern = self.v.intern(&format!(":{text}"));
                    if self.sels.has_simple(modern) {
                        return unsupported("@extend with both :before and ::before");
                    }
                }
            }
            if simple.inner != NONE && !self.inner.contains_key(&s) {
                let list = self.list(simple.inner)?;
                self.inner.insert(s, list.iter().map(|c| c.id).collect());
            }
        }
        Ok(self.compounds.intern(simples).0)
    }

    fn complex(&mut self, tokens: &[u32]) -> u32 {
        let (id, new) = self.complexes.intern(tokens);
        if new {
            let (mut low, mut high) = (0, 0);
            for &t in tokens.iter().filter(|&&t| !is_comb(t)) {
                for &s in self.compounds.get(t) {
                    let (l, h) = self.simple_specificity(s);
                    low += l;
                    high += h;
                }
            }
            self.specificity.push((low, high));
        }
        id
    }

    fn list(&mut self, sel: u32) -> R<Vec<Cx>> {
        let complexes = self.sels.complexes_of(sel).to_vec();
        let mut list = Vec::with_capacity(complexes.len());
        for c in complexes {
            let simples = self.sels.tokens_of(c).to_vec();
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
            list.push(Cx { id: self.complex(&tokens), line_break: c.line_break, original: false });
        }
        Ok(list)
    }

    fn top_list(&mut self, sel: u32) -> R<Vec<Cx>> {
        let mut list = self.list(sel)?;
        if !list.iter().all(|c| self.hidden(c.id)) {
            list.iter_mut().for_each(|c| c.original = true);
        }
        Ok(list)
    }

    /// Stores a list as a selector the output can print.
    fn add_list(&mut self, list: &[Cx]) -> u32 {
        let mut complexes = Vec::with_capacity(list.len());
        for c in list {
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
            complexes.push((tokens, c.line_break));
        }
        self.sels.build(&complexes)
    }

    // ---- unification ----------------------------------------------------

    /// The compound that matches what both match, if any.
    fn unify(&self, one: &[u32], two: &[u32]) -> Option<Tokens> {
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

    fn unify_simple(&self, s: u32, mut compound: Tokens) -> Option<Tokens> {
        let kind = self.kind(s);
        let first = compound.first().map(|&f| self.kind(f));
        let lone_host = compound.len() == 1 && self.is_host(compound[0]);
        match kind {
            SimpleKind::Type | SimpleKind::Universal => {
                match first {
                    Some(SimpleKind::Universal) => compound[0] = s,
                    Some(SimpleKind::Type) if kind == SimpleKind::Type && compound[0] != s => return None,
                    Some(SimpleKind::Type) => {}
                    _ if lone_host => return None,
                    None => compound.push(s),
                    _ if kind == SimpleKind::Type => compound.insert(0, s),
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
                if compound.contains(&s) {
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
                if kind == SimpleKind::Id && compound.iter().any(|&c| c != s && self.kind(c) == SimpleKind::Id) {
                    return None;
                }
                if compound.len() == 1 && (first == Some(SimpleKind::Universal) || lone_host) {
                    return self.unify_simple(compound[0], vec![s]);
                }
                if !compound.contains(&s) {
                    let at = compound.iter().position(|&c| self.is_pseudo(c)).unwrap_or(compound.len());
                    compound.insert(at, s);
                }
                Some(compound)
            }
        }
    }

    fn unify_ids(&mut self, one: u32, two: u32) -> Option<u32> {
        let unified = self.unify(self.compounds.get(one), self.compounds.get(two))?;
        Some(self.compounds.intern(&unified).0)
    }

    /// Complex selectors that match what all of `complexes` match.
    fn unify_complex(&mut self, mut complexes: Vec<Tokens>) -> Option<Vec<Tokens>> {
        if complexes.len() == 1 {
            return Some(complexes);
        }
        let mut base: Option<u32> = None;
        let mut trailing = None;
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
        }
        let last = complexes.last_mut().unwrap();
        last.push(base.unwrap());
        last.extend(trailing);
        let mut woven = self.weave(complexes);
        woven.retain(|w| !adjacent_combinators(w));
        Some(woven)
    }

    // ---- weaving --------------------------------------------------------

    /// Every order in which the parents of nested selectors can combine.
    fn weave(&mut self, complexes: Vec<Tokens>) -> Vec<Tokens> {
        let mut complexes = complexes.into_iter();
        let mut prefixes = vec![complexes.next().unwrap()];
        for mut complex in complexes {
            let Some(target) = complex.pop() else { continue };
            if complex.is_empty() {
                prefixes.iter_mut().for_each(|p| p.push(target));
                continue;
            }
            let mut next = Vec::new();
            for prefix in &prefixes {
                for mut woven in self.weave_parents(prefix, &complex).unwrap_or_default() {
                    woven.push(target);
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
            (Some(a), None) => two.insert(0, a),
            (None, Some(b)) => one.insert(0, b),
            (None, None) => {}
        }

        let mut one = groups(&one);
        let mut two = groups(&two);
        let shared = common(two.make_contiguous(), one.make_contiguous(), |a, b| {
            if a == b {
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
            if unified.len() == 1 {
                unified.pop()
            } else {
                None
            }
        });

        let mut choices: Vec<Vec<Tokens>> = vec![vec![initial]];
        for group in shared {
            choices.push(chunks(&mut one, &mut two, |queue| {
                queue.front().is_none_or(|front| self.parent_super(front, &group))
            }));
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
        !one.is_empty() && unique(two).iter().any(|s| one.contains(s))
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
            (None, None)
                if one.len() > two.len() && !one.iter().chain(two).any(|&s| self.has_argument_list(s)) =>
            {
                false
            }
            (None, None) => one.iter().all(|&s| {
                if self.has_argument_list(s) {
                    self.pseudo_super(s, two, parents)
                } else {
                    self.simple_super(s, two)
                }
            }),
            (Some(a), Some(b)) => {
                let same = if self.has_argument_list(one[a]) {
                    self.pseudo_super(one[a], &two[b..=b], parents)
                } else {
                    one[a] == two[b]
                };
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
        self.kind(s) == SimpleKind::Universal
            || compound.iter().any(|&other| {
                if other == s {
                    return true;
                }
                let Some(list) = self.inner.get(&other) else { return false };
                // `.a` matches everything that `:is(.a.b, .a.c)` matches.
                matches!(unvendor(self.name(other)), "is" | "matches" | "where" | "any")
                    && list.iter().all(|&c| match *self.complexes.get(c) {
                        [only] => !is_comb(only) && self.compounds.get(only).contains(&s),
                        _ => false,
                    })
            })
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
                    || list.iter().any(|&c| {
                        let tokens = self.complexes.get(c);
                        let Some((&last, init)) = tokens.split_last() else { return false };
                        !is_comb(last) && self.complex_super(init, self.compounds.get(last), parents, compound)
                    })
            }
            "has" | "host" | "host-context" => {
                same_name(SimpleKind::PseudoClass).any(|other| self.list_super(list, other))
            }
            "slotted" => same_name(SimpleKind::PseudoElement).any(|other| self.list_super(list, other)),
            "not" => list.iter().all(|&c| {
                let last = *self.complexes.get(c).last().unwrap();
                let last = if is_comb(last) { &[][..] } else { self.compounds.get(last) };
                compound.iter().any(|&o| match self.kind(o) {
                    kind @ (SimpleKind::Type | SimpleKind::Id) => {
                        last.iter().any(|&s| s != o && self.kind(s) == kind)
                    }
                    _ => {
                        self.name_of_pseudo(o) == Some(name)
                            && self.inner.get(&o).is_some_and(|other| self.list_super(other, &[c]))
                    }
                })
            }),
            "current" => same_name(self.kind(s)).any(|other| other == list),
            _ => false,
        }
    }

    fn name_of_pseudo(&self, simple: u32) -> Option<&'a str> {
        self.is_pseudo(simple).then(|| self.name(simple))
    }

    fn list_super(&self, one: &[u32], two: &[u32]) -> bool {
        two.iter().all(|&b| one.iter().any(|&a| self.super_ids(a, b)))
    }

    fn super_ids(&self, one: u32, two: u32) -> bool {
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
            extender: Cx { id, line_break: false, original: false },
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
        extended.map(|all| self.trim(all, true, |c| c.original)).transpose()
    }

    fn hidden(&self, complex: u32) -> bool {
        self.complexes.get(complex).iter().any(|&t| {
            !is_comb(t)
                && self.compounds.get(t).iter().any(|&s| {
                    self.kind(s) == SimpleKind::Placeholder
                        || self.name_of_pseudo(s).is_some_and(|n| n != "not")
                            && self.inner.get(&s).is_some_and(|l| l.iter().all(|&c| self.hidden(c)))
                })
        })
    }

    fn extend_complex(&mut self, complex: Cx, new: New, media: u32) -> R<Option<Vec<Cx>>> {
        let tokens = self.complexes.get(complex.id);
        if !tokens.iter().any(|&t| !is_comb(t) && self.can_change(t, new)) {
            return Ok(None);
        }
        let tokens = tokens.to_vec();
        let single = |t: u32| (vec![t], false, false);
        let mut options: Option<Vec<Vec<(Tokens, bool, bool)>>> = None;
        for (i, &t) in tokens.iter().enumerate() {
            let extended = if is_comb(t) {
                None
            } else {
                let followed = tokens.get(i + 1).is_some_and(|&t| is_comb(t));
                self.extend_compound(t, new, media, complex.original, followed)?
            };
            if let Some(extended) = extended {
                let all = options.get_or_insert_with(|| tokens[..i].iter().map(|&t| vec![single(t)]).collect());
                let of = |c: Cx| (self.complexes.get(c.id).to_vec(), c.line_break, c.original);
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
            // A lone part goes into the result as it is, so what was written in
            // the source stays that way, unless it needs another line break.
            let keeps = matches!(&path[..], [(_, broken, true)] if *broken || !complex.line_break);
            for tokens in self.weave(path.into_iter().map(|p| p.0).collect()) {
                let original = keeps || first && complex.original;
                if first || !adjacent_combinators(&tokens) {
                    result.push(Cx { id: self.complex(&tokens), line_break, original });
                }
                first = false;
            }
        }
        if self.work > MOST_WORK {
            return unsupported(TOO_MUCH);
        }
        Ok(Some(result))
    }

    /// Whether a compound has an extended selector, or an argument that may.
    fn can_change(&self, compound: u32, new: New) -> bool {
        self.compounds.get(compound).iter().any(|&s| {
            self.has_argument_list(s)
                || match new {
                    New::One(target, _) => s == target,
                    New::Many(all) => all.contains_key(&s),
                    New::All => self.store.extensions.contains_key(&s),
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
        for (i, &s) in simples.iter().enumerate() {
            let extended = self.extend_simple(s, new, media)?;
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
        let other_media = |e: &&Ext| e.media != NONE && e.media != media;
        if let [only] = &options[..] {
            if let Some(ext) = only.iter().find(other_media) {
                return self.media_clash(ext);
            }
            return Ok(Some(only.iter().map(|e| e.extender).collect()));
        }
        let mut unified: Vec<Cx> = Vec::new();
        for (i, path) in paths(&options).into_iter().enumerate() {
            let mut own: Vec<u32> = Vec::new();
            let mut others: Vec<Tokens> = Vec::new();
            for e in &path {
                let tokens = self.complexes.get(e.extender.id);
                if i == 0 || e.itself {
                    own.extend_from_slice(self.compounds.get(tokens[tokens.len() - 1]));
                } else {
                    others.push(tokens.to_vec());
                }
            }
            if !own.is_empty() {
                others.insert(0, vec![self.compound(&own)?]);
            }
            let Some(complexes) = self.unify_complex(others) else { continue };
            if let Some(ext) = path.iter().find(other_media) {
                return self.media_clash(ext);
            }
            let line_break = path.iter().any(|e| e.extender.line_break);
            for tokens in complexes {
                unified.push(Cx { id: self.complex(&tokens), line_break, original: false });
            }
        }
        let first = unified.first().map(|c| c.id);
        self.trim(unified, !followed, |c| in_original && Some(c.id) == first).map(Some)
    }

    /// The alternatives for one simple selector, or nothing if it has none.
    fn extend_simple(&mut self, s: u32, new: New, media: u32) -> R<Vec<Vec<Ext>>> {
        if self.has_argument_list(s) {
            if let Some(pseudos) = self.extend_pseudo(s, new, media)? {
                let mut all = Vec::with_capacity(pseudos.len());
                for p in pseudos {
                    all.push(match self.alternatives(p, new)? {
                        Some(a) => a,
                        None => vec![self.itself(&[p])?],
                    });
                }
                return Ok(all);
            }
        }
        Ok(self.alternatives(s, new)?.into_iter().collect())
    }

    fn alternatives(&mut self, s: u32, new: New) -> R<Option<Vec<Ext>>> {
        let extenders = match new {
            New::One(target, list) if target == s => list,
            New::One(..) => return Ok(None),
            New::Many(all) => match all.get(&s) {
                Some(list) => &list[..],
                None => return Ok(None),
            },
            New::All => match self.store.extensions.get(&s) {
                Some(list) => &list[..],
                None => return Ok(None),
            },
        };
        let mut all = Vec::with_capacity(extenders.len() + 1);
        all.extend_from_slice(extenders);
        all.insert(0, self.itself(&[s])?);
        Ok(Some(all))
    }

    /// Extends the argument of `:not()` and similar.
    fn extend_pseudo(&mut self, s: u32, new: New, media: u32) -> R<Option<Vec<u32>>> {
        let ids = self.inner[&s].clone();
        let list: Vec<Cx> = ids.iter().map(|&id| Cx { id, line_break: false, original: false }).collect();
        let Some(extended) = self.extend_list(&list, new, media)? else { return Ok(None) };
        if extended.iter().map(|c| c.id).eq(ids.iter().copied()) {
            return Ok(None);
        }
        if self.inner_original.contains(&s) {
            return unsupported("extending a pseudo-class argument twice");
        }
        let name = self.name(s);
        let plain = unvendor(name);
        let len = |e: &Self, id: u32| e.complexes.get(id).len();
        // `:not(.a .b)` is not valid everywhere, so drop such results if the
        // source did not use the form and something simpler remains.
        let simpler = plain == "not"
            && ids.iter().all(|&id| len(self, id) <= 1)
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
                _ => self.name(nested) == name,
            };
            if flatten {
                let inner = self.inner[&nested].iter();
                complexes.extend(inner.map(|&id| Cx { id, line_break: false, original: false }));
            }
        }
        if plain == "not" && ids.len() == 1 {
            if complexes.is_empty() {
                return Ok(None);
            }
            let mut all = Vec::with_capacity(complexes.len());
            for c in complexes {
                all.push(self.pseudo_with(s, &[c])?);
            }
            return Ok(Some(all));
        }
        Ok(Some(vec![self.pseudo_with(s, &complexes)?]))
    }

    /// The same pseudo selector with another argument.
    fn pseudo_with(&mut self, s: u32, list: &[Cx]) -> R<u32> {
        if list.iter().skip(1).any(|c| c.line_break) {
            return unsupported("a line break inside a pseudo-class argument");
        }
        let simple = self.sels.simple_at(s);
        let old = self.v.text(simple.text);
        let mut text = old.as_bytes()[..=old.find('(').unwrap()].to_vec();
        let inner = self.add_list(list);
        self.sels.write_selector(self.v, &mut text, inner, None);
        text.push(b')');
        let id = self.sels.simple(self.v, std::str::from_utf8(&text).unwrap(), simple.kind, inner);
        if list.iter().any(|c| c.original) {
            self.inner_original.insert(id);
        }
        self.inner.entry(id).or_insert_with(|| list.iter().map(|c| c.id).collect());
        Ok(id)
    }

    fn compound_source(&self, compound: u32) -> i32 {
        let of = |s: &u32| self.store.source_specificity.get(s).copied().unwrap_or(0);
        self.compounds.get(compound).iter().map(of).max().unwrap_or(0)
    }

    /// Drops selectors that another one in the list makes redundant. Without
    /// `compare` it only drops repeated originals: to Dart Sass, a selector
    /// that ends with a combinator is never redundant.
    fn trim(&self, list: Vec<Cx>, compare: bool, original: impl Fn(&Cx) -> bool) -> R<Vec<Cx>> {
        if list.len() > 100 {
            return Ok(list);
        }
        let mut result: VecDeque<Cx> = VecDeque::with_capacity(list.len());
        let mut originals = 0;
        for (i, &c) in list.iter().enumerate().rev() {
            if original(&c) {
                match result.iter().take(originals).position(|r| r.id == c.id) {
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
            let covers = |other: &Cx| self.specificity[other.id as usize].1 >= source && self.super_ids(other.id, c.id);
            if result.iter().any(covers) || list[..i].iter().any(covers) {
                continue;
            }
            // Dart Sass knows this specificity for each place a simple selector
            // was written, so it can be lower there than what is known here.
            if result.iter().chain(&list[..i]).any(|other| self.super_ids(other.id, c.id)) {
                return unsupported("an @extend result that depends on where a selector was written");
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
                    list.iter().for_each(|&c| self.each_simple(c, f));
                }
            }
        }
    }

    fn register(&mut self, rule: u32) {
        let mut found = Vec::new();
        for c in &self.store.rules[rule as usize].selector {
            self.each_simple(c.id, &mut |s| {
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
    fn media_clash<T>(&self, ext: &Ext) -> R<T> {
        let about = Step::Extend(ext.by);
        let clash = match self.step {
            None => return unsupported("an @extend across media queries that others lead to"),
            Some((at @ Step::Rule(_), _)) => Clash { at, about, from: about },
            Some((at, rule)) => Clash { at, about, from: Step::Rule(rule) },
        };
        error("You may not @extend selectors across media queries.").map_err(|e| with_clash(e, clash))
    }

    fn add_rule(&mut self, node: u32) -> R<()> {
        self.step = Some((Step::Rule(node), node));
        let n = self.out.nodes[node as usize];
        let mut selector = self.top_list(n.a)?;
        let mut media = NONE;
        let mut at = n.parent;
        while !self.out.is_root(at) {
            let up = &self.out.nodes[at as usize];
            if up.kind == Kind::Media {
                media = up.a;
                break;
            }
            at = up.parent;
        }
        let mut changed = false;
        if !self.store.extensions.is_empty() {
            if let Some(extended) = self.extend_list(&selector, New::All, media)? {
                Self::no_repeats(&selector)?;
                selector = extended;
                changed = true;
            }
        }
        self.store.rules.push(Rule { nodes: node, selector, media, changed });
        self.register(self.store.rules.len() as u32 - 1);
        Ok(())
    }

    /// Grass sometimes prints a selector twice that was written twice, where
    /// Dart Sass prints it once.
    fn no_repeats(list: &[Cx]) -> R<()> {
        let repeats = (1..list.len()).any(|i| list[..i].iter().any(|c| c.id == list[i].id));
        if repeats { unsupported("extending a rule that names a selector twice") } else { Ok(()) }
    }

    /// Merges two extensions with the same extender and target. Like Dart Sass,
    /// it forgets one that counts as optional, and with it the rules behind it.
    fn merge(origins: &mut Vec<(u32, u32)>, old: Ext, new: Ext) -> R<Ext> {
        if old.media != NONE && new.media != NONE && old.media != new.media {
            let clash = Clash { at: Step::Extend(new.by), about: Step::Extend(new.by), from: Step::Extend(old.by) };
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
        let (target, by) = (extend.target, extend.number);
        let rules = self.store.containing.get(&target).cloned();
        let had_extensions = self.store.by_extender.contains_key(&target);
        let mut new: Vec<Ext> = Vec::new();
        for &extender in extenders {
            let origin = self.new_origin(extend.optional, by);
            let ext = Ext { extender, media: extend.media, optional: extend.optional, origin, by, itself: false };
            let sources = self.store.sources(target);
            if let Some(old) = sources.iter_mut().find(|e| e.extender.id == extender.id) {
                *old = Self::merge(&mut self.origins, *old, ext)?;
                continue;
            }
            sources.push(ext);
            let mut simples = Vec::new();
            self.each_simple(extender.id, &mut |s| simples.push(s));
            let specificity = self.specificity[extender.id as usize].0;
            for s in simples {
                self.store.by_extender.entry(s).or_default().push((target, ext));
                let known = self.store.source_specificity.entry(s).or_insert(specificity);
                *known = specificity.max(*known);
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
            // `.b ~ .d { @extend .p; @extend .b }`: Dart Sass trims the results
            // in an order that this does not reproduce.
            let itself = |id: u32| new.iter().any(|e| e.extender.id == id) && self.complexes.get(id).len() > 1;
            if list.iter().any(|(of, e)| *of != target && itself(e.extender.id)) {
                return unsupported("a rule that extends itself and something else");
            }
            self.step = None;
            for (of, ext) in self.extend_extensions(list, New::One(target, &new))? {
                if of != target {
                    continue;
                }
                match new.iter_mut().find(|e| e.extender.id == ext.extender.id) {
                    Some(old) => *old = ext,
                    None => new.push(ext),
                }
            }
        }
        self.extend_rules(&rules.unwrap_or_default(), New::One(target, &new), Some(by))
    }

    /// `by` is the `@extend` that runs now, if any.
    fn extend_rules(&mut self, rules: &[u32], new: New, by: Option<u32>) -> R<()> {
        for &rule in rules {
            let r = &self.store.rules[rule as usize];
            self.step = by.map(|by| (Step::Extend(by), r.nodes));
            let (selector, media) = (r.selector.clone(), r.media);
            let Some(extended) = self.extend_list(&selector, new, media)? else { continue };
            if extended.iter().map(|c| c.id).eq(selector.iter().map(|c| c.id)) {
                continue;
            }
            Self::no_repeats(&selector)?;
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
            let Some(selectors) = self.extend_complex(ext.extender, new, ext.media)? else {
                continue;
            };
            let skip = usize::from(selectors.first().is_some_and(|c| c.id == ext.extender.id));
            for &extender in &selectors[skip..] {
                let ext = Ext { extender, origin: self.new_origin(ext.optional, ext.by), ..ext };
                let sources = self.store.sources(of);
                if let Some(old) = sources.iter_mut().find(|e| e.extender.id == extender.id) {
                    *old = Self::merge(&mut self.origins, *old, ext)?;
                    continue;
                }
                sources.push(ext);
                let compounds = self.complexes.get(extender.id).iter().filter(|&&t| !is_comb(t));
                for &s in compounds.flat_map(|&t| self.compounds.get(t)) {
                    self.store.by_extender.entry(s).or_default().push((of, ext));
                }
                more.push((of, ext));
            }
        }
        Ok(more)
    }

    // ---- modules --------------------------------------------------------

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
                if self.kind(target) == SimpleKind::Placeholder && self.name(target).trim_start_matches('%').starts_with(['-', '_']) {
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
                let sources = self.store.sources(target);
                for &ext in &from.extensions[&target] {
                    // What counts as original is up to each module.
                    let mut ext = Ext { extender: Cx { original: false, ..ext.extender }, ..ext };
                    match sources.iter_mut().find(|e| e.extender.id == ext.extender.id) {
                        Some(old) => {
                            ext = Self::merge(&mut self.origins, *old, ext)?;
                            *old = ext;
                        }
                        None => sources.push(ext),
                    }
                    if matters {
                        let new = new.entry(target).or_default();
                        if !new.iter().any(|e| e.extender.id == ext.extender.id) {
                            new.push(ext);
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
        self.extend_rules(&rules, New::Many(&new), None)
    }

    /// Carries every extension to the modules it reaches. `order` lists the
    /// modules, each before the ones it uses. Fails if one matches nothing.
    fn cross_modules(&mut self, order: &[usize]) -> R<()> {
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
        if let Some(&(target, origin)) = unmatched.first() {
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
        Some(FOLLOWING) => {
            between.chunks(2).all(|pair| {
                matches!(*pair, [compound, comb] if !is_comb(compound) && (comb == FOLLOWING || comb == NEXT))
            })
        }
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
    /// Text of the media queries around it, or NONE.
    pub media: u32,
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
pub struct Extends(Vec<Extend>);

impl Extends {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> u32 {
        self.0.len() as u32
    }

    pub fn span(&self, i: u32) -> Span {
        self.0[i as usize].span
    }

    /// When a step was, as the number of the next node.
    pub fn when(&self, step: Step) -> u32 {
        match step {
            Step::Extend(i) => self.0[i as usize].at,
            Step::Rule(node) => node,
        }
    }

    pub fn add(&mut self, v: &mut Values, sels: &mut Sels, out: &Out, text: u32, optional: bool, site: Site) -> R<()> {
        let Site { node, media, module, span } = site;
        let n = &out.nodes[node as usize];
        let rule = if n.b == NONE { node } else { n.b };
        let list = sels.parse_selector(v, text)?;
        // Where the n-th selector is, with the white space after it.
        let at = |n: usize| {
            let text = v.text(text);
            let mut depth = 0;
            let mut part = text.split(|c| {
                depth += i32::from(matches!(c, '(' | '[')) - i32::from(matches!(c, ')' | ']'));
                c == ',' && depth == 0
            });
            let part = part.nth(n).unwrap_or(text).trim_start();
            let start = part.as_ptr() as usize - text.as_ptr() as usize;
            (text, start, start + part.len(), start + part.trim_end().len())
        };
        for (n, &c) in sels.complexes_of(list).iter().enumerate() {
            let parent = sels.tokens_of(c).iter().find(|&&t| !is_comb(t) && sels.simple_at(t).kind == SimpleKind::Parent);
            if let Some(&parent) = parent {
                let (text, start, end, _) = at(n);
                let start = start + text[start..end].find('&').unwrap_or(0);
                let end = start + sels.simple_text(v, parent).len();
                return error_in(text, start, end, "Parent selectors aren't allowed here.");
            }
        }
        for (n, &c) in sels.complexes_of(list).iter().enumerate() {
            let tokens = sels.tokens_of(c);
            if tokens.iter().any(|&t| is_comb(t)) {
                let (text, start, end, _) = at(n);
                return error_in(text, start, end, "complex selectors may not be extended.");
            }
            let &[target] = tokens else {
                let (text, start, _, end) = at(n);
                let simples: Vec<&str> = tokens.iter().map(|&t| sels.simple_text(v, t)).collect();
                let message = format!(
                    "compound selectors may no longer be extended.\nConsider `@extend {}` instead.\nSee \
                     https://sass-lang.com/d/extend-compound for details.\n",
                    simples.join(", ")
                );
                return error_in(text, start, end, message);
            };
            self.0.push(Extend {
                number: self.0.len() as u32,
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
        let mut takes_part = vec![false; modules.upstream.len()];
        modules.users_first.iter().for_each(|&m| takes_part[m] = true);
        let some;
        let mut extends = &self.0;
        if modules.users_first.len() < takes_part.len() {
            some = extends.iter().filter(|e| takes_part[e.module as usize]).copied().collect();
            extends = &some;
        }
        let base = sels.simple(v, "%", SimpleKind::Placeholder, NONE);
        let stores: Vec<Store> = modules.upstream.iter().map(|_| Store::default()).collect();
        let mut marks = modules.marks.iter().peekable();
        let mut now = 0;
        let mut x = Extender {
            v,
            sels,
            out,
            upstream: &modules.upstream,
            all: &self.0,
            step: None,
            compounds: Slices::default(),
            complexes: Slices::default(),
            specificity: Vec::new(),
            inner: Ids::default(),
            inner_original: HashSet::default(),
            targets: extends.iter().map(|e| e.target).collect(),
            store: Store::default(),
            stores,
            origins: Vec::new(),
            module: 0,
            work: 0,
            base: [base],
        };
        let mut index: Ids<u32> = Ids::default();
        // Which selector lists mention a target: 0 not yet known, 1 no, 2 yes.
        let (simples, lists) = x.sels.counts();
        let mut known: Vec<u8> = vec![0; lists];
        let mut targets = vec![false; simples];
        extends.iter().for_each(|e| targets[e.target as usize] = true);
        let mut next = 0;
        let end = x.out.nodes.len() as u32;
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
                let n = x.out.nodes[next as usize];
                if n.kind == Kind::Rule && n.b == NONE && mentions(x.sels, n.a, &targets, &mut known) {
                    if x.module != now {
                        x.switch(now);
                    }
                    index.insert(next, x.store.rules.len() as u32);
                    x.add_rule(next)?;
                }
                next += 1;
            }
            let Some(&extend) = extends.get(i) else { break };
            if x.module != extend.module as usize {
                x.switch(extend.module as usize);
            }
            let extenders = match index.get(&extend.rule) {
                Some(&r) => x.store.rules[r as usize].selector.clone(),
                None => {
                    let sel = x.out.nodes[extend.rule as usize].a;
                    x.top_list(sel)?
                }
            };
            x.add_extension(extend, &extenders)?;
        }
        x.step = None;
        x.cross_modules(&modules.users_first)?;
        x.switch(0);
        let mut changed = Changed::default();
        std::mem::swap(&mut x.store, &mut x.stores[0]);
        for store in std::mem::take(&mut x.stores) {
            for rule in store.rules.iter().filter(|r| r.changed) {
                changed.insert(rule.nodes, x.add_list(&rule.selector));
            }
        }
        if x.work > MOST_WORK {
            return unsupported(TOO_MUCH);
        }
        Ok(changed)
    }
}

fn mentions(sels: &Sels, list: u32, targets: &[bool], known: &mut [u8]) -> bool {
    if known[list as usize] == 0 {
        let found = sels.complexes_of(list).iter().any(|&c| {
            sels.tokens_of(c).iter().any(|&t| {
                !is_comb(t) && {
                    let inner = sels.simple_at(t).inner;
                    targets.get(t as usize) == Some(&true) || inner != NONE && mentions(sels, inner, targets, known)
                }
            })
        });
        known[list as usize] = 1 + u8::from(found);
    }
    known[list as usize] == 2
}
