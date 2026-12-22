//! Operators, and the text of values under construction.

use super::base::*;
use super::names::FIRST_BUILTIN;
use super::value::*;

/// Tags in a function slot and in `V::Func`; no tag means a callable id.
pub const BUILTIN: u32 = 1 << 31;
pub const PLAIN: u32 = 1 << 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[inline]
pub fn truthy(v: V) -> bool {
    !v.is_falsey()
}

impl<'a> Values<'a> {
    /// Appends a value as CSS to the scratch text.
    #[inline]
    pub fn scratch_write(&mut self, v: V, quote: bool) -> R<()> {
        let mut out = std::mem::take(&mut self.scratch);
        self.write(&mut out, v, false, quote)?;
        self.scratch = out;
        Ok(())
    }

    /// Interns the scratch text after `mark` and removes it.
    #[inline]
    pub fn scratch_done(&mut self, mark: usize) -> u32 {
        // SAFETY: only `str`s and ASCII are ever written.
        let id = self.strs.intern(unsafe { std::str::from_utf8_unchecked(&self.scratch[mark..]) });
        self.scratch.truncate(mark);
        id
    }

    pub fn prefixed(&mut self, op: u8, v: V) -> R<V> {
        if matches!(v.k(), K::Calc(_)) {
            return error(format!("Undefined operation \"{}{}\".", op as char, self.inspect(v)));
        }
        let mut out = vec![op];
        self.write(&mut out, v, false, true)?;
        let text = String::from_utf8(out).unwrap();
        Ok(self.str(false, &text))
    }

    /// A map from alternating keys and values.
    pub fn map_from_pairs(&mut self, values: &[V]) -> R<V> {
        let mut entries: Vec<MapEntry> = Vec::with_capacity(values.len() / 2);
        for pair in values.chunks_exact(2) {
            let e = self.entry(self.unslash(pair[0]), pair[1]);
            if entries.iter().any(|o| o.hash == e.hash && self.eq(o.key, e.key)) {
                return error("Duplicate key.");
            }
            entries.push(e);
        }
        Ok(self.map(&entries))
    }

    pub fn undefined_op(&self, op: &str, a: V, b: V) -> R<V> {
        error(format!("Undefined operation \"{} {op} {}\".", self.inspect(a), self.inspect(b)))
    }

    /// Converts `b` to the unit of `a`. Returns the result's unit and `b`.
    pub fn coerce(&self, (u1, _): (u32, f64), (u2, b): (u32, f64)) -> R<(u32, f64)> {
        if u1 == u2 || u2 == 0 {
            return Ok((u1, b));
        }
        if u1 == 0 {
            return Ok((u2, b));
        }
        match self.unit_factor(u2, u1) {
            Some(f) => Ok((u1, b * f)),
            None => error(format!("{} and {} have incompatible units.", self.unit_string(u1), self.unit_string(u2))),
        }
    }

    pub fn binary(&mut self, op: Op, a: V, b: V) -> R<V> {
        let written = a;
        let (a, b) = (self.unslash(a), self.unslash(b));
        if let (K::Num(u1, x), K::Num(u2, y)) = (a.k(), b.k()) {
            return Ok(match op {
                Op::Mul => self.num_mul((u1, x), (u2, y), false),
                Op::Div => self.num_mul((u1, x), (u2, y), true),
                Op::Eq => V::Bool(self.eq(a, b)),
                Op::Ne => V::Bool(!self.eq(a, b)),
                _ => {
                    let (unit, y) = self.coerce((u1, x), (u2, y))?;
                    match op {
                        Op::Add => V::Num(unit, x + y),
                        Op::Sub => V::Num(unit, x - y),
                        Op::Mod => V::Num(unit, modulo(x, y)),
                        Op::Lt => V::Bool(fuzzy_lt(x, y)),
                        Op::Le => V::Bool(fuzzy_le(x, y)),
                        Op::Gt => V::Bool(fuzzy_lt(y, x)),
                        _ => V::Bool(fuzzy_le(y, x)),
                    }
                }
            });
        }
        match op {
            Op::Eq => Ok(V::Bool(self.eq(a, b))),
            Op::Ne => Ok(V::Bool(!self.eq(a, b))),
            Op::Add => self.add(a, b),
            Op::Sub | Op::Div => {
                let symbol = if op == Op::Sub { "-" } else { "/" };
                let strict = |v: V| matches!(v.k(), K::Num(..) | K::Color(_) | K::Calc(_));
                // Colors and numbers only join with other kinds of value.
                if strict(a) && strict(b) && (op != Op::Div || matches!(a.k(), K::Color(_)))
                    || op == Op::Sub && matches!(a.k(), K::Calc(_))
                {
                    return self.undefined_op(symbol, a, b);
                }
                let mut out = Vec::new();
                self.write(&mut out, if op == Op::Div { written } else { a }, false, true)?;
                put(&mut out, symbol.as_bytes());
                self.write(&mut out, b, false, true)?;
                let text = String::from_utf8(out).unwrap();
                Ok(self.str(false, &text))
            }
            Op::Mul => self.undefined_op("*", a, b),
            Op::Mod => self.undefined_op("%", a, b),
            Op::Lt => self.undefined_op("<", a, b),
            Op::Le => self.undefined_op("<=", a, b),
            Op::Gt => self.undefined_op(">", a, b),
            Op::Ge => self.undefined_op(">=", a, b),
        }
    }

    pub fn add(&mut self, a: V, b: V) -> R<V> {
        let strict = |v: V| matches!(v.k(), K::Num(..) | K::Color(_) | K::Calc(_));
        if strict(a) && strict(b) || matches!(a.k(), K::Calc(_)) && !matches!(b.k(), K::Str(..)) {
            return self.undefined_op("+", a, b);
        }
        let quoted = match (a.k(), b.k()) {
            (K::Str(q, _), _) => q,
            (_, K::Str(q, _)) => q,
            _ => false,
        };
        let mark = self.scratch.len();
        for v in [a, b] {
            match v.k() {
                K::Str(_, id) => put(&mut self.scratch, self.strs.get(id).as_bytes()),
                _ => self.scratch_write(v, true)?,
            }
        }
        Ok(V::Str(quoted, self.scratch_done(mark)))
    }

    /// The unit and value of a number.
    pub fn number(&self, v: V, name: &str) -> R<(u32, f64)> {
        match self.unslash(v).k() {
            K::Num(u, n) => Ok((u, n)),
            _ => error(format!("{name}{} is not a number.", self.inspect(v))),
        }
    }

    /// The name of a tagged function id.
    pub fn function_name(&self, f: u32) -> &'a str {
        self.strs.get(if f & BUILTIN != 0 {
            FIRST_BUILTIN + (f & !BUILTIN)
        } else if f & PLAIN != 0 {
            f & !PLAIN
        } else {
            self.callable_names[f as usize]
        })
    }
}

/// `%` takes the sign of the right operand.
pub fn modulo(a: f64, b: f64) -> f64 {
    if a.is_infinite() {
        return f64::NAN;
    }
    if b.is_infinite() {
        return if a.is_sign_negative() == b.is_sign_negative() { a } else { f64::NAN };
    }
    if b > 0.0 {
        return a.rem_euclid(b);
    }
    if b == 0.0 {
        return f64::NAN;
    }
    let r = a.rem_euclid(b);
    if r == 0.0 { 0.0 } else { r + b }
}
