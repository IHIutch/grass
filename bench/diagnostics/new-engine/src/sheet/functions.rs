//! The functions of `sass:selector`.

use super::sel::{Layout, Sels, SimpleKind, COMB, DESC};
use crate::values::builtins::OfSelectors;
use crate::values::*;

impl Sels {
    pub fn call(&mut self, v: &mut Values, function: OfSelectors, a: &[V]) -> R<V> {
        match function {
            OfSelectors::Parse => {
                let sel = self.argument(v, a[0], "$selector: ", false)?;
                Ok(self.selector_value(v, sel))
            }
            OfSelectors::Simple => {
                let sel = self.argument(v, a[0], "$selector: ", false)?;
                let [only] = self.complexes_of(sel) else { return unsupported("the message about this selector") };
                let tokens = self.tokens_of(*only).to_vec();
                if tokens.iter().any(|&t| t >= COMB) {
                    return unsupported("the message about this selector");
                }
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
                if !self.bare_parents(v, first) {
                    return unsupported("the message about this selector");
                }
                let sel = all.try_fold(first, |parent, child| self.resolve_selector(v, child, parent, true))?;
                Ok(self.selector_value(v, sel))
            }
            OfSelectors::Append => {
                let mut all = a.iter().map(|&v_| self.argument(v, v_, "", false)).collect::<R<Vec<_>>>()?.into_iter();
                let first = all.next().unwrap();
                let sel = all.try_fold(first, |parent, child| self.appended(v, parent, child))?;
                Ok(self.selector_value(v, sel))
            }
        }
    }

    /// The selector that an argument is. `name` stands before a message.
    fn argument(&mut self, v: &mut Values, value: V, name: &str, parents: bool) -> R<u32> {
        let Some(text) = selector_text(v, value) else {
            return error(format!(
                "{name}{} is not a valid selector: it must be a string,\na list of strings, or a list of lists of \
                 strings.",
                v.show(value)
            ));
        };
        let id = v.intern(&text);
        let Ok(sel) = self.parse_selector(v, id) else { return unsupported("the message about this selector") };
        let tokens = |c: &super::sel::Complex| self.tokens_of(*c).iter().any(|&t| self.has_parent(t));
        if !parents && self.complexes_of(sel).iter().any(tokens) {
            return unsupported("the message about this selector");
        }
        Ok(sel)
    }

    /// Whether each `&` in a selector stands alone, as in `&.a`.
    fn bare_parents(&self, v: &Values, sel: u32) -> bool {
        self.complexes_of(sel).iter().flat_map(|&c| self.tokens_of(c)).filter(|&&t| t < COMB).all(|&t| {
            let simple = self.simple_at(t);
            (simple.kind != SimpleKind::Parent || v.text(simple.text) == "&")
                && (simple.inner == NONE || self.bare_parents(v, simple.inner))
        })
    }

    /// `child` with each part put right behind those of `parent`.
    fn appended(&mut self, v: &mut Values, parent: u32, child: u32) -> R<u32> {
        let mut all = Vec::new();
        for c in self.complexes_of(child).to_vec() {
            let mut tokens = self.tokens_of(c).to_vec();
            let first = tokens[0];
            let kind = if first >= COMB { SimpleKind::Universal } else { self.simple_at(first).kind };
            match kind {
                SimpleKind::Universal => {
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
        let child = self.build(&all);
        self.resolve_selector(v, child, parent, true)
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
