//! The functions of `sass:selector`.

use super::extend::{extend, is_super, unify, Mode};
use super::out::Out;
use super::sel::{find_name, namespace_and_name, Allow, Bogus, Layout, Sels, SimpleKind, Written, COMB, DESC};
use crate::values::builtins::OfSelectors;
use crate::values::*;

impl Sels {
    /// `out` is what the program has printed.
    pub fn call(&mut self, v: &mut Values, out: &Out, function: OfSelectors, a: &[V]) -> R<V> {
        match function {
            OfSelectors::Parse => {
                let sel = self.argument(v, a[0], "$selector: ", false)?;
                Ok(self.selector_value(v, sel))
            }
            OfSelectors::Simple => {
                let text = argument_text(v, a[0], "$selector: ")?;
                let tokens = self.parse_compound(v, text).map_err(|e| about("$selector: ", e))?;
                let shown = |&t: &u32| {
                    let mut text = Vec::new();
                    let alone = self.build(&[(vec![t], false)]);
                    self.write_selector(v, &mut text, alone, Layout::Shown);
                    // `:not(%a)` says nothing, but a whole selector must.
                    if text == b"*" && self.simple_at(t).kind != SimpleKind::Universal {
                        text.clear();
                    }
                    V::Str(false, v.intern(std::str::from_utf8(&text).unwrap()))
                };
                let simples: Vec<V> = tokens.iter().map(shown).collect();
                Ok(v.list(&simples, Sep::Comma, false))
            }
            OfSelectors::Nest | OfSelectors::Append if a.is_empty() => {
                error("$selectors: At least one selector must be passed.")
            }
            OfSelectors::Nest => {
                let mut all = a.iter().map(|&v_| self.argument(v, v_, "", true)).collect::<R<Vec<_>>>()?.into_iter();
                let first = all.next().unwrap();
                let text = selector_text(v, a[0]).unwrap();
                self.stands_alone(v, first, &text, Some(""))?;
                let mut steps = vec![(first, first)];
                for child in all {
                    let sel = self.resolve_selector(v, child, steps[steps.len() - 1].1, true);
                    let sel = sel.map_err(|e| self.misplaced(v, a, &steps, true, e))?;
                    steps.push((child, sel));
                }
                Ok(self.selector_value(v, steps[steps.len() - 1].1))
            }
            OfSelectors::Append => {
                let mut all = a.iter().map(|&v_| self.argument(v, v_, "", false)).collect::<R<Vec<_>>>()?.into_iter();
                let first = all.next().unwrap();
                let mut steps = vec![(first, first)];
                for child in all {
                    let parent = steps[steps.len() - 1].1;
                    let child = self.with_parent(v, parent, child)?;
                    let sel = self.resolve_selector(v, child, parent, true);
                    let sel = sel.map_err(|e| self.misplaced(v, a, &steps, false, e))?;
                    steps.push((child, sel));
                }
                Ok(self.selector_value(v, steps[steps.len() - 1].1))
            }
            OfSelectors::IsSuper => {
                let [one, other] = self.valid_arguments(v, a, ["super", "sub"])?;
                Ok(V::Bool(is_super(v, self, out, one, other)?))
            }
            OfSelectors::Unify => {
                let [one, other] = self.valid_arguments(v, a, ["selector1", "selector2"])?;
                let unified = unify(v, self, out, one, other)?;
                Ok(unified.map_or(V::Null, |sel| self.selector_value(v, sel)))
            }
            OfSelectors::Extend | OfSelectors::Replace => {
                let (mode, names) = if function == OfSelectors::Extend {
                    (Mode::AllTargets, ["selector", "extendee", "extender"])
                } else {
                    (Mode::Replace, ["selector", "original", "replacement"])
                };
                let sels = self.valid_arguments(v, a, names)?;
                let sel = extend(v, self, out, sels, mode)?;
                Ok(self.selector_value(v, sel))
            }
        }
    }

    /// The selector that an argument is. `name` stands before a message.
    fn argument(&mut self, v: &mut Values, value: V, name: &str, parents: bool) -> R<u32> {
        let text = argument_text(v, value, name)?;
        self.parse_with(v, text, Allow { parents, plain: false }).map_err(|e| about(name, e))
    }

    /// The same for all of them, with a warning about each that has combinators
    /// in wrong places.
    fn valid_arguments<const N: usize>(&mut self, v: &mut Values, a: &[V], names: [&str; N]) -> R<[u32; N]> {
        let mut sels = [NONE; N];
        for (i, name) in names.iter().enumerate() {
            sels[i] = self.argument(v, a[i], &format!("${name}: "), false)?;
            if self.bogus(sels[i]).1 != Bogus::No {
                let mut text = Vec::new();
                self.write_selector(v, &mut text, sels[i], Layout::Shown);
                v.say_bogus_argument(name, std::str::from_utf8(&text).unwrap());
            }
        }
        Ok(sels)
    }

    /// Fails if a selector in no other one has a `&` that cannot stay. Its text
    /// and the name of that are only for the message.
    pub fn stands_alone(&self, v: &Values, sel: u32, text: &str, name: Option<&'static str>) -> R<()> {
        let Some(parent) = self.first_parent(v, sel).filter(|&parent| parent != "&") else { return Ok(()) };
        let start = find_name(text, parent);
        let message = "A top-level selector may not contain a parent selector with a suffix.";
        let place = Place::Text { name, text: text.to_owned(), start, end: start + parent.len() };
        error_at(message, Marks { place, label: None, others: Vec::new() })
    }

    /// The first `&` in a selector, with its suffix.
    fn first_parent<'a>(&self, v: &Values<'a>, sel: u32) -> Option<&'a str> {
        self.complexes_of(sel).iter().flat_map(|&c| self.tokens_of(c)).filter(|&&t| t < COMB).find_map(|&t| {
            let simple = self.simple_at(t);
            match simple.kind {
                SimpleKind::Parent => Some(v.text(simple.text)),
                _ if simple.inner != NONE => self.first_parent(v, simple.inner),
                _ => None,
            }
        })
    }

    /// Finds the places for an error about a parent that cannot take what the
    /// next argument has behind `&`. `steps` has each argument so far as it was
    /// resolved, and the result. The places are in the texts of the arguments
    /// `a`, but if they are not `nested`, `&` stands for the whole call.
    #[cold]
    fn misplaced(&mut self, v: &mut Values, a: &[V], steps: &[(u32, u32)], nested: bool, mut e: Box<Error>) -> Box<Error> {
        let Some(misfit) = e.misfit.take() else { return e };
        let (mut step, mut part) = (steps.len() - 1, misfit.parent);
        while step > 0 {
            let parents = self.complexes_of(steps[step - 1].1).len();
            match self.written_parts(steps[step].0, parents, true).map(|parts| parts[part]) {
                Ok(Written::Parent(i)) => (step, part) = (step - 1, i),
                Ok(Written::Own(i)) => {
                    part = i;
                    break;
                }
                Err(e) => return e,
            }
        }
        let outer = selector_text(v, a[step]).unwrap();
        let id = v.intern(&outer);
        let places = match self.places(v, id, false) {
            Ok(places) => places[part],
            Err(e) => return e,
        };
        let place = own_text(outer, if misfit.simple { places.simple } else { places.compound });
        let mut marks = Marks { place, label: Some("outer selector".to_owned()), others: Vec::new() };
        let label = "parent selector";
        if nested {
            let text = selector_text(v, a[steps.len()]).unwrap();
            let child = v.text(misfit.child);
            let start = find_name(&text, child);
            marks.others.push((own_text(text, (start, start + child.len())), label.to_owned()));
        } else {
            e.others = Some((label, Vec::new()));
        }
        e.marks = Some(marks);
        e
    }

    /// `child` with `&` before each part, to be put right behind those of
    /// `parent`.
    fn with_parent(&mut self, v: &mut Values, parent: u32, child: u32) -> R<u32> {
        let mut all = Vec::new();
        for c in self.complexes_of(child).to_vec() {
            let mut tokens = self.tokens_of(c).to_vec();
            let first = tokens[0];
            let kind = if first >= COMB { SimpleKind::Universal } else { self.simple_at(first).kind };
            let namespace = || namespace_and_name(self.simple_text(v, first)).0.is_some();
            match kind {
                _ if kind == SimpleKind::Universal || kind == SimpleKind::Type && namespace() => {
                    let (mut one, mut other) = (Vec::new(), Vec::new());
                    let start = self.build(&[(tokens, false)]);
                    self.write_selector(v, &mut one, start, Layout::Shown);
                    self.write_selector(v, &mut other, parent, Layout::Shown);
                    let [one, other] = [one, other].map(|text| String::from_utf8(text).unwrap());
                    return error(format!("Can't append {one} to {other}."));
                }
                SimpleKind::Type => {
                    let text = format!("&{}", self.simple_text(v, first));
                    tokens[0] = self.simple(v, &text, SimpleKind::Parent, NONE);
                }
                _ => {
                    let bare = self.bare(v);
                    tokens.insert(0, bare);
                }
            }
            debug_assert!(tokens[0] != DESC);
            all.push((tokens, false));
        }
        Ok(self.build(&all))
    }
}

/// A place in the text of an argument.
fn own_text(text: String, (start, end): (usize, usize)) -> Place {
    Place::Text { name: Some(""), text, start, end }
}

/// Puts the name of an argument before a message about it.
fn about(name: &str, mut e: Box<Error>) -> Box<Error> {
    e.message.insert_str(0, name);
    e
}

/// The text of an argument that is a selector.
fn argument_text(v: &mut Values, value: V, name: &str) -> R<u32> {
    match selector_text(v, value) {
        Some(text) => Ok(v.intern(&text)),
        None => error(format!(
            "{name}{} is not a valid selector: it must be a string,\na list of strings, or a list of lists of strings.",
            v.show(value)
        )),
    }
}

/// The text of a value that stands for a selector.
fn selector_text(v: &mut Values, value: V) -> Option<String> {
    let list = match value.k() {
        K::Str(_, id) => return Some(v.text(id).to_owned()),
        K::List(l) => v.list_at(l),
        _ => return None,
    };
    let (between, parts) = match list.sep {
        _ if list.items().is_empty() => return None,
        Sep::Slash => return None,
        Sep::Comma => (", ", true),
        _ => (" ", false),
    };
    let texts = list.items().iter().map(|&item| match item.k() {
        K::Str(_, id) => Some(v.text(id).to_owned()),
        K::List(l) if parts && v.list_at(l).sep == Sep::Space => selector_text(v, item),
        _ => None,
    });
    Some(texts.collect::<Option<Vec<_>>>()?.join(between))
}
