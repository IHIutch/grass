//! `calc()` and the other calculation functions.

use super::base::*;
use super::number::*;
use super::ops::Op;
use super::value::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CalcKind {
    Calc,
    Clamp,
    Min,
    Max,
    Round,
    Abs,
    /// Known to be a calculation, not implemented.
    Other,
}

impl CalcKind {
    /// Also a plain Sass function, which takes over when the arguments could
    /// not appear in a calculation.
    pub fn legacy(self) -> bool {
        matches!(self, CalcKind::Min | CalcKind::Max | CalcKind::Round | CalcKind::Abs)
    }
}

impl<'a> Values<'a> {
    pub fn calc_simplify(&mut self, v: V) -> R<V> {
        let K::Calc(c) = v.k() else { return Ok(v) };
        let (name, arg) = (self.calcs[c as usize].name, self.calcs[c as usize].args[0]);
        if self.text(name) != "calc" {
            return Ok(v);
        }
        if let K::Str(false, id) = arg.k() {
            let s = self.text(id);
            let var = s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("var("));
            let parens = var
                || s.bytes().any(|b| is_space(b) || matches!(b, b'/' | b'*'))
                    && !(s.starts_with('(') && s.ends_with(')'));
            if parens {
                let text = format!("({s})");
                return Ok(self.str(false, &text));
            }
        }
        Ok(arg)
    }

    /// `legacy` is the name of the function if it is one that is not always a
    /// calculation, or `NONE`.
    pub fn calc_operate(&mut self, op: Op, a: V, b: V, legacy: u32) -> R<V> {
        let (a, mut b) = (self.calc_simplify(a)?, self.calc_simplify(b)?);
        let mut symbol = match op {
            Op::Add => b'+',
            Op::Sub => b'-',
            Op::Mul => b'*',
            _ => b'/',
        };
        if let (K::Num(u1, _), K::Num(u2, _)) = (a.k(), b.k()) {
            let compute = match op {
                Op::Mul | Op::Div => true,
                _ if u1 == u2 || self.unit_factor(u1, u2).is_some() => true,
                _ if legacy != NONE && self.unit_compatible(u1, u2) => {
                    let name = self.text(legacy).to_ascii_lowercase();
                    let problem = "doesn't allow unitless numbers to be mixed with numbers with units";
                    self.say_becomes_css(&name, "the", problem);
                    true
                }
                _ => false,
            };
            if compute {
                return self.binary(op, a, b);
            }
        }
        if matches!(op, Op::Add | Op::Sub) {
            self.calc_verify(&[a, b])?;
            if let K::Num(u, n) = b.k() {
                if fuzzy_lt(n, 0.0) {
                    b = V::Num(u, -n);
                    symbol = if symbol == b'+' { b'-' } else { b'+' };
                }
            }
        }
        self.calc_ops.push(CalcOp { op: symbol, left: a, right: b });
        Ok(V::CalcOp(self.calc_ops.len() as u32 - 1))
    }

    /// Rejects numbers whose units can never combine, such as `1px + 1s`.
    pub fn calc_verify(&self, args: &[V]) -> R<()> {
        for &v in args {
            if matches!(v.k(), K::Num(u, _) if u >= UNIT_COMPLEX) {
                return error(format!("Number {} isn't compatible with CSS calculations.", self.show(v)));
            }
        }
        for (i, &a) in args.iter().enumerate() {
            let K::Num(u1, _) = a.k() else { continue };
            for &b in &args[i + 1..] {
                let K::Num(u2, _) = b.k() else { continue };
                if self.never_compatible(u1, u2) {
                    return error(format!("{} and {} are incompatible.", self.show(a), self.show(b)));
                }
            }
        }
        Ok(())
    }

    pub fn never_compatible_values(&self, a: V, b: V) -> bool {
        matches!((a.k(), b.k()), (K::Num(a, _), K::Num(b, _)) if self.never_compatible(a, b))
    }

    pub fn never_compatible(&self, a: u32, b: u32) -> bool {
        if a == b {
            return false;
        }
        if a == 0 || b == 0 {
            return true;
        }
        // Dimensions CSS defines; a unit in none of them could be anything.
        let group = |u: u32| -> u8 {
            match self.text(u).to_ascii_lowercase().as_str() {
                "em" | "rem" | "ex" | "rex" | "cap" | "rcap" | "ch" | "rch" | "ic" | "ric" | "lh" | "rlh" | "vw"
                | "lvw" | "svw" | "dvw" | "vh" | "lvh" | "svh" | "dvh" | "vi" | "lvi" | "svi" | "dvi" | "vb"
                | "lvb" | "svb" | "dvb" | "vmin" | "lvmin" | "svmin" | "dvmin" | "vmax" | "lvmax" | "svmax"
                | "dvmax" | "cqw" | "cqh" | "cqi" | "cqb" | "cqmin" | "cqmax" | "cm" | "mm" | "q" | "in" | "pt"
                | "pc" | "px" => 2,
                "deg" | "grad" | "rad" | "turn" => 3,
                "s" | "ms" => 4,
                "hz" | "khz" => 5,
                "dpi" | "dpcm" | "dppx" => 6,
                _ => 0,
            }
        };
        let (a, b) = (group(a), group(b));
        a != 0 && b != 0 && a != b
    }

    /// The value of a calculation with these simplified arguments, of which
    /// there is at least one. `name` is how the source spells it.
    pub fn calculate(&mut self, kind: CalcKind, name: u32, values: &[V]) -> R<V> {
        let max_args = match kind {
            CalcKind::Calc | CalcKind::Abs => 1,
            CalcKind::Clamp => 3,
            CalcKind::Round if values.len() > 1 => return unsupported("round() with a step"),
            _ => usize::MAX,
        };
        if values.len() > max_args {
            return error(super::signatures::too_many(max_args, values.len(), false));
        }
        let plain = self.intern(&self.text(name).to_ascii_lowercase());
        let whole = |e: &mut Self, values: &[V]| {
            e.calc_verify(values)?;
            Ok(e.new_calc(plain, values))
        };
        match kind {
            CalcKind::Calc => match values[0].k() {
                K::Num(..) | K::Calc(_) => Ok(values[0]),
                _ => Ok(self.new_calc(plain, &[values[0]])),
            },
            CalcKind::Min | CalcKind::Max => {
                let mut best: Option<(u32, f64)> = None;
                for &v in values {
                    let K::Num(u, n) = v.k() else { return whole(self, values) };
                    let Some((bu, bn)) = best else {
                        best = Some((u, n));
                        continue;
                    };
                    if !self.unit_compatible(bu, u) {
                        return whole(self, values);
                    }
                    let other = if bu == 0 || u == 0 { n } else { n * self.unit_factor(u, bu).unwrap() };
                    let better = if kind == CalcKind::Min { fuzzy_lt(other, bn) } else { fuzzy_lt(bn, other) };
                    if better {
                        best = Some((u, n));
                    }
                }
                Ok(best.map_or(V::Null, |(u, n)| V::Num(u, n)))
            }
            CalcKind::Clamp => {
                if values.len() == 3 {
                    if let (K::Num(lu, l), K::Num(vu, v), K::Num(hu, h)) = (values[0].k(), values[1].k(), values[2].k()) {
                        if let (Some(fl), Some(fh)) = (self.unit_factor(lu, vu), self.unit_factor(hu, vu)) {
                            return Ok(if fuzzy_le(v, l * fl) {
                                values[0]
                            } else if fuzzy_le(h * fh, v) {
                                values[2]
                            } else {
                                values[1]
                            });
                        }
                    }
                } else if !values.iter().any(|v| matches!(v.k(), K::Str(..) | K::Calc(_))) {
                    let were = if values.len() == 1 { "was" } else { "were" };
                    return error(format!("3 arguments required, but only {} {were} passed.", values.len()));
                }
                whole(self, values)
            }
            CalcKind::Round => match values[0].k() {
                K::Num(u, n) => {
                    if u != 0 {
                        let problem = "requires an explicit modulus when rounding numbers with units";
                        self.say_becomes_css("round", "a", problem);
                    }
                    Ok(V::Num(u, n.round()))
                }
                _ => whole(self, values),
            },
            CalcKind::Abs => match values[0].k() {
                K::Num(u, n) => {
                    if u == PERCENT {
                        self.say_abs_percent(values[0]);
                    }
                    Ok(V::Num(u, n.abs()))
                }
                _ => whole(self, values),
            },
            CalcKind::Other => unreachable!(),
        }
    }
}
