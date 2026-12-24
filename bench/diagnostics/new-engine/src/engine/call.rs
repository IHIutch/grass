//! Arguments of a call: collected into a list, and put where the parameters of
//! a built-in function are.

use crate::program::Args;
use crate::values::builtins::{Builtin, Does};
use crate::values::signatures::{self, form};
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
    /// Says that all of them come from this one place, because Dart Sass passes
    /// them on as one list.
    pub fn come_from(&mut self, origin: u32) {
        self.origins.fill(origin);
        self.named.iter_mut().for_each(|n| n.2 = origin);
    }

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
    if b.keywords {
        return error("Only one positional argument is allowed. All other arguments must be passed by name.");
    }
    unsupported(format!("these arguments of {}()", b.name))
}

/// More parameters than any function with a fixed number has.
pub const MOST_PLACES: usize = 10;

/// Where the arguments called `names` go: the usual form of the color functions
/// if there are any. None if the call is not this simple.
#[inline(always)]
pub fn simple_places<'n>(
    b: &Builtin,
    args: &Args,
    names: impl ExactSizeIterator<Item = &'n str>,
) -> Option<[usize; 4]> {
    let mut places = [0; 4];
    let count = args.len as usize;
    if args.rest != NONE || count.max(b.params.len()) > MOST_PLACES || matches!(b.does, Does::Nothing) {
        return None;
    }
    if names.len() == 0 {
        return Some(places);
    }
    let special = matches!(b.name, "rgb" | "rgba" | "hsl" | "hsla" | "saturate" | "color.hwb");
    if names.len() > 4 || count == 0 || count < b.min || count > b.params.len() || b.rest || special {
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

/// A value for each parameter, undefined where none is given.
pub fn place(v: &Values, b: &Builtin, list: ArgList) -> R<Vec<V>> {
    if matches!(b.does, Does::Nothing) {
        return unsupported(format!("{}()", b.name));
    }
    let mut values = list.pos;
    let given = values.len();
    let names: Vec<&str> = list.named.iter().map(|n| v.text(n.0)).collect();
    let form = form(b.name, given, &names);
    let params = form.as_deref().unwrap_or(b.params);
    if given > params.len() && !b.rest {
        return misfit(b);
    }
    if values.len() < params.len() {
        values.resize(params.len(), V::Undef);
    }
    for (name, &(sym, value, _)) in names.iter().zip(&list.named) {
        match params.iter().position(|p| p == name) {
            Some(at) if at >= given => values[at] = value,
            None if b.keywords => values.extend([V::Str(false, sym), value]),
            None if b.rest && signatures::misfit(b.name, given, &names).is_none() => {}
            _ => return misfit(b),
        }
    }
    let enough = if form.is_some() { 0 } else { b.min };
    if values.len() < enough || params.iter().zip(&values).take(enough).any(|(_, v)| v.is_undef()) {
        return misfit(b);
    }
    // Functions look at every parameter they have.
    if values.len() < b.params.len() {
        values.resize(b.params.len(), V::Undef);
    }
    Ok(values)
}
