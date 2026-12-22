//! Arguments of a call: collected into a list, and put where the parameters of
//! a built-in function are.

use crate::values::builtins::{Builtin, Does, UPDATE};
use crate::values::*;

/// Arguments collected the slow way: positional values and (name, value).
#[derive(Default)]
pub struct ArgList {
    pub pos: Vec<V>,
    pub named: Vec<(u32, V)>,
    /// The separator of the list they came from.
    pub sep: Option<Sep>,
}

impl ArgList {
    /// Adds the values of `$rest...`.
    pub fn spread(&mut self, v: &mut Values, rest: V) -> R<()> {
        match rest.k() {
            K::Map(m) => self.spread_map(v, v.map_at(m)),
            K::List(l) => {
                let l = v.list_at(l);
                self.sep = (l.sep != Sep::Undecided).then_some(l.sep);
                self.pos.extend(l.items().iter().map(|&item| v.unslash(item)));
                if l.is_args() && l.keywords != NO_KEYWORDS {
                    self.spread_map(v, v.map_at(l.keywords))?;
                }
                Ok(())
            }
            _ => {
                self.pos.push(v.unslash(rest));
                Ok(())
            }
        }
    }

    /// Adds a map of keyword arguments.
    pub fn spread_map(&mut self, v: &mut Values, map: Map) -> R<()> {
        for e in map.entries() {
            let K::Str(_, key) = e.key.k() else {
                return error(format!("Variable keyword argument map must have string keys: {}", v.inspect(e.key)));
            };
            let sym = v.symbol_of(key);
            if self.named.iter().any(|n| n.0 == sym) {
                return error("Duplicate argument.");
            }
            self.named.push((sym, v.unslash(e.value)));
        }
        Ok(())
    }
}

/// Why a built-in function cannot be called with `count` arguments.
pub fn wrong_count<T>(b: &Builtin, count: usize) -> R<T> {
    if matches!(b.does, Does::Nothing) {
        return unsupported(format!("{}()", b.name));
    }
    if count < b.min {
        return error(format!("Missing argument in {}().", b.name));
    }
    error(format!("Only {} arguments allowed, but {count} were passed.", b.params.len()))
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
        return wrong_count(b, given);
    }
    if values.len() < b.params.len() {
        values.resize(b.params.len(), V::Undef);
    }
    for (sym, value) in list.named {
        let name = v.text(sym);
        let Some(at) = b.params.iter().position(|p| *p == name) else {
            let color = b.params.first().is_some_and(|p| *p == "color") || matches!(b.name, "rgb" | "rgba" | "hsl" | "hsla");
            if color || b.name == "map-merge" || b.calc.is_some() || b.rest && !b.params.is_empty() {
                return unsupported(format!("{}() with an argument named ${name}", b.name));
            }
            return error(format!("No parameter named ${name}."));
        };
        if at < given {
            return error(format!("Argument ${name} was passed both by position and by name."));
        }
        values[at] = value;
    }
    if b.params[..b.min.min(b.params.len())].iter().zip(&values).any(|(_, v)| v.is_undef())
        || values.len() < b.min
    {
        if b.name == "saturate" {
            return unsupported("saturate() with a named argument");
        }
        return wrong_count(b, 0);
    }
    check_positional(b, given)?;
    Ok(values)
}
