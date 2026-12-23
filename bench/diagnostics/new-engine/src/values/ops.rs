//! Operators.

use super::base::*;
use super::number::*;
use super::value::*;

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
    /// `=` between arguments, as in `alpha(opacity=50)`.
    Assign,
}

#[inline]
pub fn truthy(v: V) -> bool {
    !v.is_falsey()
}

impl<'a> Values<'a> {
    pub fn prefixed(&mut self, op: u8, v: V) -> R<V> {
        if matches!(v.k(), K::Calc(_)) {
            return error(format!("Undefined operation \"{}{}\".", op as char, self.show(v)));
        }
        if matches!(v.k(), K::Module(..)) {
            let (open, close) = if op == b'-' { ("(", ")") } else { ("", "") };
            return error(format!("Undefined operation \"{}{open}{}{close}\".", op as char, self.show(v)));
        }
        let mut out = vec![op];
        self.write(&mut out, v, Form::Css, true)?;
        let text = String::from_utf8(out).unwrap();
        Ok(self.str(false, &text))
    }

    /// A map from alternating keys and values.
    pub fn map_from_pairs(&mut self, values: &[V]) -> R<V> {
        let mut entries: Vec<MapEntry> = Vec::with_capacity(values.len() / 2);
        let mut places = Places::for_len(values.len() / 2);
        for pair in values.chunks_exact(2) {
            let e = self.entry(self.unslash(pair[0]), pair[1]);
            if places.find(self, &entries, e.key, e.hash).is_some() {
                return error("Duplicate key.");
            }
            entries.push(e);
            places.add(&entries);
        }
        Ok(self.map(&entries))
    }

    pub fn undefined_op(&self, op: &str, a: V, b: V) -> R<V> {
        error(format!("Undefined operation \"{} {op} {}\".", self.show(a), self.show(b)))
    }

    /// Converts `b` to the unit of `a`. Returns the result's unit and `b`.
    pub fn coerce(&self, (u1, a): (u32, f64), (u2, b): (u32, f64)) -> R<(u32, f64)> {
        if u1 == u2 || u2 == 0 {
            return Ok((u1, b));
        }
        if u1 == 0 {
            return Ok((u2, b));
        }
        match self.unit_factor(u2, u1) {
            Some(f) => Ok((u1, b * f)),
            None => self.incompatible(V::Num(u1, a), V::Num(u2, b)),
        }
    }

    #[cold]
    pub fn incompatible<T>(&self, a: V, b: V) -> R<T> {
        error(format!("{} and {} have incompatible units.", self.show(a), self.show(b)))
    }

    /// Why a number cannot be converted to `unit`.
    #[cold]
    pub fn not_convertible<T>(&self, v: V, unit: u32) -> R<T> {
        let kinds = [
            ("a length", &["in", "cm", "pc", "mm", "q", "pt", "px"][..]),
            ("an angle", &["deg", "grad", "rad", "turn"]),
            ("a time", &["s", "ms"]),
            ("a frequency", &["Hz", "kHz"]),
            ("a pixel density", &["dpi", "dpcm", "dppx"]),
        ];
        let to = self.unit_string(unit);
        let wanted = match kinds.iter().find(|k| k.1.contains(&&to[..])) {
            Some((kind, units)) => format!("{kind} unit ({})", units.join(", ")),
            None => {
                let parts = self.unit_parts(unit);
                format!("{} {to}", plural("unit", parts.num.len() + parts.den.len()))
            }
        };
        error(format!("Expected {} to have {wanted}.", self.show(v)))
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
                Op::Assign => return self.joined(a, "=", b),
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
                let strict = |v: V| matches!(v.k(), K::Num(..) | K::Color(_));
                let calc = |v: V| matches!(v.k(), K::Calc(_));
                let module = |v: V| matches!(v.k(), K::Module(..));
                // Colors and numbers only join with other kinds of value.
                if strict(a) && strict(b) && (op != Op::Div || matches!(a.k(), K::Color(_)))
                    || op == Op::Sub && (calc(a) || calc(b))
                    || module(a)
                    || module(b)
                {
                    return self.undefined_op(symbol, a, b);
                }
                self.joined(if op == Op::Div { written } else { a }, symbol, b)
            }
            Op::Assign => self.joined(a, "=", b),
            Op::Mul => self.undefined_op("*", a, b),
            Op::Mod => self.undefined_op("%", a, b),
            Op::Lt => self.undefined_op("<", a, b),
            Op::Le => self.undefined_op("<=", a, b),
            Op::Gt => self.undefined_op(">", a, b),
            Op::Ge => self.undefined_op(">=", a, b),
        }
    }

    /// Both values as CSS with a symbol between them.
    fn joined(&mut self, a: V, symbol: &str, b: V) -> R<V> {
        let mut out = Vec::new();
        self.write(&mut out, a, Form::Css, true)?;
        put(&mut out, symbol.as_bytes());
        self.write(&mut out, b, Form::Css, true)?;
        let text = String::from_utf8(out).unwrap();
        Ok(self.str(false, &text))
    }

    pub fn add(&mut self, a: V, b: V) -> R<V> {
        let strict = |v: V| matches!(v.k(), K::Num(..) | K::Color(_) | K::Calc(_));
        let calc = |v: V| matches!(v.k(), K::Calc(_));
        let text = |v: V| matches!(v.k(), K::Str(..));
        let module = |v: V| matches!(v.k(), K::Module(..));
        if strict(a) && strict(b) || calc(a) && !text(b) || (calc(b) || module(b)) && !text(a) || module(a) {
            return self.undefined_op("+", a, b);
        }
        let quoted = match (a.k(), b.k()) {
            (K::Str(q, _), _) => q,
            (_, K::Str(q, _)) => q,
            _ => false,
        };
        let mark = self.draft();
        for v in [a, b] {
            match v.k() {
                K::Str(_, id) => self.draft_text(id),
                _ => self.draft_value(v, Form::Css, true)?,
            }
        }
        Ok(V::Str(quoted, self.intern_draft(mark)))
    }

    /// The unit and value of a number.
    pub fn number(&self, v: V, name: &str) -> R<(u32, f64)> {
        match self.unslash(v).k() {
            K::Num(u, n) => Ok((u, n)),
            _ => error(format!("{name}{} is not a number.", self.show(v))),
        }
    }
}
