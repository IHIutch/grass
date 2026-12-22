//! Calls built-in functions, and answers what they ask about the program.

use super::eval::ArgList;
use super::Engine;
use crate::program::Args;
use crate::values::builtins::{calc_only, name_of, string, Ask, Builtin, Does, BUILTINS, UPDATE};
use crate::values::*;

impl Engine<'_> {
    #[inline(always)]
    fn run_builtin(&mut self, b: &Builtin, values: &[V]) -> R<V> {
        match b.does {
            Does::Compute(f) => f(&mut self.v, values),
            Does::Ask(ask) => self.answer(ask, values),
            Does::Nothing => unsupported(format!("{}()", b.name)),
        }
    }

    #[cold]
    #[inline(never)]
    fn answer(&mut self, ask: Ask, a: &[V]) -> R<V> {
        let module = if ask == Ask::GetFunction { 2 } else { 1 };
        if a.get(module).is_some_and(|v| !v.is_unset()) {
            return unsupported("the $module argument");
        }
        if ask == Ask::GetFunction {
            let (_, id) = string(&self.v, a[0], "name")?;
            if !a[1].is_undef() && truthy(a[1]) {
                return Ok(V::Func(PLAIN | id));
            }
            let sym = name_of(&mut self.v, a[0])?;
            return match self.find_function(sym)? {
                Some(f) if calc_only(f) => unsupported("a reference to a calculation function"),
                Some(f) => Ok(V::Func(f)),
                None => error(format!("Function not found: {}", self.v.strs.get(id))),
            };
        }
        self.vars.impure();
        let sym = name_of(&mut self.v, a[0])?;
        Ok(V::Bool(match ask {
            Ask::Variable => self.global_exists(sym)?,
            Ask::Function => self.find_function(sym)?.is_some_and(|f| !calc_only(f)),
            _ => self.mixin_exists(sym)?,
        }))
    }

    pub fn call_builtin(&mut self, index: u32, args: &Args) -> R<V> {
        let b = &BUILTINS[index as usize];
        let count = args.len as usize;
        if args.named_len > 0 && args.rest == NONE && count >= 1 && count >= b.min {
            if let Some(v) = self.call_named(b, args)? {
                return Ok(v);
            }
        }
        if args.named_len > 0 || args.rest != NONE || count > 8 || b.params.len() > 8 || matches!(b.does, Does::Nothing) {
            let list = self.arg_list_of(args)?;
            return self.call_builtin_list(index, list);
        }
        let mut values = [V::Undef; 8];
        for i in 0..count {
            let v = self.operand(self.ast.extra[args.start as usize + i])?;
            values[i] = self.v.unslash(v);
        }
        if count > b.params.len() && !b.rest || count < b.min {
            return self.wrong_count(b, count);
        }
        self.run_builtin(b, &values[..b.params.len().max(count)])
    }

    /// Every required argument by position and others by name, the usual form
    /// of the color functions. None, before it evaluates anything, if it is not this
    /// simple.
    fn call_named(&mut self, b: &Builtin, args: &Args) -> R<Option<V>> {
        if matches!(b.does, Does::Nothing) {
            return Ok(None);
        }
        let named = args.named as usize;
        let count = args.len as usize;
        let mut places = [0; 4];
        if args.named_len > 4 || count > b.params.len() || b.rest || b.params.len() > 12 || matches!(b.name, "rgb" | "rgba" | "hsl" | "hsla" | "saturate") {
            return Ok(None);
        }
        for i in 0..args.named_len as usize {
            let name = self.v.strs.get(self.ast.extra[named + i * 2]);
            match b.params.iter().position(|p| *p == name) {
                Some(at) if at >= count && !places[..i].contains(&at) => places[i] = at,
                _ => return Ok(None),
            }
        }
        let mut values = [V::Undef; 12];
        for i in 0..count {
            let v = self.operand(self.ast.extra[args.start as usize + i])?;
            values[i] = self.v.unslash(v);
        }
        for i in 0..args.named_len as usize {
            let v = self.operand(self.ast.extra[named + i * 2 + 1])?;
            values[places[i]] = self.v.unslash(v);
        }
        if count > 1 && b.params.len() == UPDATE.len() {
            return error("Only one positional argument is allowed. All other arguments must be passed by name.");
        }
        self.run_builtin(b, &values[..b.params.len()]).map(Some)
    }

    fn wrong_count(&self, b: &Builtin, count: usize) -> R<V> {
        if matches!(b.does, Does::Nothing) {
            return unsupported(format!("{}()", b.name));
        }
        if count < b.min {
            return error(format!("Missing argument in {}().", b.name));
        }
        error(format!("Only {} arguments allowed, but {count} were passed.", b.params.len()))
    }

    pub fn call_builtin_list(&mut self, index: u32, mut list: ArgList) -> R<V> {
        let b = &BUILTINS[index as usize];
        if b.name == "call" {
            if list.pos.is_empty() {
                return unsupported("call() with a named function argument");
            }
            let f = list.pos.remove(0);
            return match f.k() {
                K::Func(f) => self.call_value(f, list),
                _ => unsupported(format!("call() with {}", self.v.inspect(f))),
            };
        }
        if matches!(b.does, Does::Nothing) {
            return unsupported(format!("{}()", b.name));
        }
        let mut values = list.pos;
        let mut given = values.len();
        if given == 1 && list.named.len() == 1 && matches!(b.name, "rgb" | "rgba") && self.v.strs.get(list.named[0].0) == "alpha" {
            // The form that takes a color.
            values.push(list.named.pop().unwrap().1);
            given = 2;
        }
        if given > b.params.len() && !b.rest {
            return self.wrong_count(b, given);
        }
        if values.len() < b.params.len() {
            values.resize(b.params.len(), V::Undef);
        }
        for (sym, v) in list.named {
            let name = self.v.strs.get(sym);
            let Some(at) = b.params.iter().position(|p| *p == name) else {
                let color = b.params.first().is_some_and(|p| *p == "color") || matches!(b.name, "rgb" | "rgba" | "hsl" | "hsla");
                if color || b.name == "map-merge" || b.rest {
                    return unsupported(format!("{}() with an argument named ${name}", b.name));
                }
                return error(format!("No parameter named ${name}."));
            };
            if at < given {
                return error(format!("Argument ${name} was passed both by position and by name."));
            }
            values[at] = v;
        }
        if b.params[..b.min.min(b.params.len())].iter().zip(&values).any(|(_, v)| v.is_undef())
            || values.len() < b.min
        {
            if b.name == "saturate" {
                return unsupported("saturate() with a named argument");
            }
            return self.wrong_count(b, 0);
        }
        if given > 1 && b.params.len() == UPDATE.len() {
            return error("Only one positional argument is allowed. All other arguments must be passed by name.");
        }
        self.run_builtin(b, &values)
    }
}
