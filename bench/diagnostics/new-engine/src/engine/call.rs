//! Arguments of a call: collected into a list, and put where the parameters of
//! a built-in function are.

use crate::values::builtins::{Builtin, Does, UPDATE};
use crate::values::*;

/// Arguments collected the slow way: positional values and (name, value,
/// origin).
#[derive(Default)]
pub struct ArgList {
    pub pos: Vec<V>,
    /// Of each in `pos`, for `Engine::origin_of`.
    pub origins: Vec<u32>,
    pub named: Vec<(u32, V, u32)>,
    /// The separator of the list they came from.
    pub sep: Option<Sep>,
}

impl ArgList {
    /// Adds the values of `$rest...`.
    pub fn spread(&mut self, v: &mut Values, rest: V, origin: u32) -> R<()> {
        match rest.k() {
            K::Map(m) => self.spread_map(v, v.map_at(m), rest, origin),
            K::List(l) => {
                let l = v.list_at(l);
                self.sep = (l.sep != Sep::Undecided).then_some(l.sep);
                self.pos.extend(l.items().iter().map(|&item| v.unslash(item)));
                self.origins.resize(self.pos.len(), origin);
                if l.is_args() && l.keywords != NO_KEYWORDS {
                    v.keywords_read.push(l.keywords);
                    self.spread_map(v, v.map_at(l.keywords), rest, origin)?;
                }
                Ok(())
            }
            _ => {
                self.pos.push(v.unslash(rest));
                self.origins.push(origin);
                Ok(())
            }
        }
    }

    /// Adds a map of keyword arguments, which is the value `whole`.
    pub fn spread_map(&mut self, v: &mut Values, map: Map, whole: V, origin: u32) -> R<()> {
        for e in map.entries() {
            v.say_keyword(e.key);
            let K::Str(_, key) = e.key.k() else {
                let (key, map) = (v.show(e.key), v.show(whole));
                return error(format!(
                    "Variable keyword argument map must have string keys.\n{key} is not a string in {map}."
                ));
            };
            let sym = v.symbol_of(key);
            let value = v.unslash(e.value);
            match self.named.iter_mut().find(|n| n.0 == sym) {
                Some(named) => (named.1, named.2) = (value, origin),
                None => self.named.push((sym, value, origin)),
            }
        }
        Ok(())
    }
}

/// Fails because the arguments do not fit a built-in function. Only the
/// caller knows enough to say why.
#[cold]
pub fn misfit<T>(b: &Builtin) -> R<T> {
    unsupported(format!("these arguments of {}()", b.name))
}

/// Where the arguments called `names` go, after `count` others: the usual form
/// of the color functions. None if the call is not this simple.
pub fn simple_places<'n>(b: &Builtin, count: usize, names: impl ExactSizeIterator<Item = &'n str>) -> Option<[usize; 4]> {
    let mut places = [0; 4];
    let special = matches!(b.name, "rgb" | "rgba" | "hsl" | "hsla" | "saturate");
    if names.len() > 4 || count > b.params.len() || b.rest || b.params.len() > 12 || special || matches!(b.does, Does::Nothing) {
        return None;
    }
    for (i, name) in names.enumerate() {
        let at = b.params.iter().position(|p| *p == name)?;
        if at < count || places[..i].contains(&at) {
            return None;
        }
        places[i] = at;
    }
    Some(places)
}

/// Fails if the function takes `count` arguments only by name.
pub fn check_positional(b: &Builtin, count: usize) -> R<()> {
    if count > 1 && b.params.len() == UPDATE.len() {
        return error("Only one positional argument is allowed. All other arguments must be passed by name.");
    }
    Ok(())
}

/// A value for each parameter, undefined where none is given.
pub fn place(v: &Values, b: &Builtin, mut list: ArgList) -> R<Vec<V>> {
    if matches!(b.does, Does::Nothing) {
        return unsupported(format!("{}()", b.name));
    }
    let mut values = list.pos;
    let mut given = values.len();
    if given == 1 && list.named.len() == 1 && matches!(b.name, "rgb" | "rgba") && v.text(list.named[0].0) == "alpha" {
        // The form that takes a color.
        values.push(list.named.pop().unwrap().1);
        given = 2;
    }
    if given > b.params.len() && !b.rest {
        return misfit(b);
    }
    if values.len() < b.params.len() {
        values.resize(b.params.len(), V::Undef);
    }
    for (sym, value, _) in list.named {
        let name = v.text(sym);
        let Some(at) = b.params.iter().position(|p| *p == name) else {
            let color = b.params.first().is_some_and(|p| *p == "color") || matches!(b.name, "rgb" | "rgba" | "hsl" | "hsla");
            if color || b.name == "map-merge" || b.calc.is_some() || b.rest && !b.params.is_empty() {
                return unsupported(format!("{}() with an argument named ${name}", b.name));
            }
            return misfit(b);
        };
        if at < given {
            return misfit(b);
        }
        values[at] = value;
    }
    if b.params[..b.min.min(b.params.len())].iter().zip(&values).any(|(_, v)| v.is_undef())
        || values.len() < b.min
    {
        if b.name == "saturate" {
            return unsupported("saturate() with a named argument");
        }
        return misfit(b);
    }
    check_positional(b, given)?;
    Ok(values)
}
