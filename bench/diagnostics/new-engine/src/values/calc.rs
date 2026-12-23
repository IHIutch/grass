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
    Hypot,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Sqrt,
    Exp,
    Sign,
    Mod,
    Rem,
    /// Its arguments come as they are, because Dart Sass prints them so.
    Pow,
    Log,
    CalcSize,
}

impl CalcKind {
    /// Also a plain Sass function, which takes over when the arguments could
    /// not appear in a calculation.
    pub fn legacy(self) -> bool {
        matches!(self, CalcKind::Min | CalcKind::Max | CalcKind::Round | CalcKind::Abs)
    }

    /// Fails if it does not take this many arguments.
    pub fn check_count(self, count: usize) -> R<()> {
        let most = match self {
            CalcKind::Min | CalcKind::Max | CalcKind::Hypot => usize::MAX,
            CalcKind::Clamp | CalcKind::Round => 3,
            CalcKind::Atan2 | CalcKind::Mod | CalcKind::Rem | CalcKind::Pow | CalcKind::Log | CalcKind::CalcSize => 2,
            _ => 1,
        };
        match count {
            0 => error("Missing argument."),
            n if n > most => error(super::signatures::too_many(most, n, false)),
            _ => Ok(()),
        }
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
        let mut symbol = calc_symbol(op);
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
        Ok(self.calc_operation(symbol, a, b))
    }

    /// An operation that stays one.
    pub fn calc_operation(&mut self, op: u8, left: V, right: V) -> V {
        self.calc_ops.push(CalcOp { op, left, right });
        V::CalcOp(self.calc_ops.len() as u32 - 1)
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
                }
                self.calc_verify(values)?;
                enough(values, 3)?;
                whole(self, values)
            }
            CalcKind::Round if values.len() > 1 => self.round_to(plain, values),
            CalcKind::Round if is_strategy(self, values[0]) => {
                error("Number to round and step arguments are required.")
            }
            CalcKind::Round => match values[0].k() {
                // Dart Sass crashes.
                K::Num(_, n) if !n.is_finite() => unsupported("rounding a number that is not finite"),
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
            CalcKind::Sin | CalcKind::Cos | CalcKind::Tan => {
                let K::Num(u, n) = values[0].k() else { return whole(self, values) };
                let n = n * if u == 0 { 1.0 } else { self.angle_in(u, "rad", values[0])? };
                let function = match kind {
                    CalcKind::Sin => f64::sin,
                    CalcKind::Cos => f64::cos,
                    _ => f64::tan,
                };
                Ok(V::Num(0, function(n)))
            }
            CalcKind::Asin | CalcKind::Acos | CalcKind::Atan => {
                let K::Num(..) = values[0].k() else { return whole(self, values) };
                let n = self.without_unit(values[0])?;
                let radians = match kind {
                    CalcKind::Asin => n.asin(),
                    CalcKind::Acos => n.acos(),
                    _ => n.atan(),
                };
                Ok(self.degrees(radians))
            }
            CalcKind::Sqrt | CalcKind::Exp => {
                let K::Num(..) = values[0].k() else { return whole(self, values) };
                let n = self.without_unit(values[0])?;
                Ok(V::Num(0, if kind == CalcKind::Sqrt { n.sqrt() } else { std::f64::consts::E.powf(n) }))
            }
            CalcKind::Sign => match values[0].k() {
                K::Num(_, n) if n.is_nan() || n == 0.0 => Ok(values[0]),
                K::Num(u, n) if u != PERCENT => Ok(V::Num(u, n.signum())),
                _ => Ok(self.new_calc(plain, values)),
            },
            CalcKind::Hypot => {
                self.calc_verify(values)?;
                let K::Num(unit, _) = values[0].k() else { return whole(self, values) };
                let mut sum = 0.0;
                for v in values {
                    let factor = match v.k() {
                        K::Num(u, _) if unit != PERCENT => self.unit_factor(u, unit),
                        _ => None,
                    };
                    let (K::Num(_, n), Some(factor)) = (v.k(), factor) else { return whole(self, values) };
                    sum += n * factor * (n * factor);
                }
                Ok(V::Num(unit, sum.sqrt()))
            }
            CalcKind::Pow => {
                enough(values, 2)?;
                let simple = values.iter().map(|&v| self.calc_simplify(v)).collect::<R<Vec<_>>>()?;
                if !simple.iter().all(|v| matches!(v.k(), K::Num(..))) || simple.len() < 2 {
                    return Ok(self.new_calc(plain, values));
                }
                let (base, exponent) = (self.without_unit(simple[0])?, self.without_unit(simple[1])?);
                Ok(V::Num(0, base.powf(exponent)))
            }
            CalcKind::Log => {
                if !values.iter().all(|v| matches!(v.k(), K::Num(..))) {
                    return Ok(self.new_calc(plain, values));
                }
                let n = self.without_unit(values[0])?.ln();
                let Some(&base) = values.get(1) else { return Ok(V::Num(0, n)) };
                Ok(V::Num(0, n / self.without_unit(base)?.ln()))
            }
            CalcKind::CalcSize => {
                enough(values, 2)?;
                Ok(self.new_calc(plain, values))
            }
            CalcKind::Atan2 | CalcKind::Mod | CalcKind::Rem => {
                enough(values, 2)?;
                self.calc_verify(values)?;
                let [K::Num(u, a), K::Num(other, b)] = [values[0].k(), values.last().unwrap().k()] else {
                    return Ok(self.new_calc(plain, values));
                };
                let factor = self.unit_factor(other, u).filter(|_| values.len() == 2);
                let Some(b) = factor.filter(|_| kind != CalcKind::Atan2 || u != PERCENT).map(|f| b * f) else {
                    return Ok(self.new_calc(plain, values));
                };
                if kind == CalcKind::Atan2 {
                    return Ok(self.degrees(a.atan2(b)));
                }
                let result = modulo(a, b);
                let same_sign = a.is_sign_negative() == b.is_sign_negative() && !a.is_nan() && !b.is_nan();
                if kind == CalcKind::Mod || same_sign {
                    return Ok(V::Num(u, result));
                }
                if b.is_infinite() {
                    return Ok(values[0]);
                }
                Ok(V::Num(u, if result == 0.0 { -result } else { result - b }))
            }
        }
    }

    /// `round()` with a step, a strategy or both.
    fn round_to(&mut self, name: u32, values: &[V]) -> R<V> {
        let strategy = is_strategy(self, values[0]);
        let numbers = if strategy || values.len() == 3 { &values[1..] } else { values };
        if let (true, &[K::Num(u, n), K::Num(su, step)]) =
            (strategy || values.len() == 2, &numbers.iter().map(|v| v.k()).collect::<Vec<_>>()[..])
        {
            self.calc_verify(numbers)?;
            let Some(factor) = self.unit_factor(su, u) else { return Ok(self.new_calc(name, values)) };
            let how = match values[0].k() {
                K::Str(_, id) if strategy => self.text(id),
                _ => "nearest",
            };
            return Ok(V::Num(u, round_with_step(how, n, step, step * factor)));
        }
        if strategy && values.len() == 2 && !matches!(values[1].k(), K::Str(..)) {
            return error("If strategy is not null, step is required.");
        }
        let var = matches!(values[0].k(), K::Str(_, id) if self.text(id).to_ascii_lowercase().starts_with("var("));
        if values.len() == 3 && !strategy && !var {
            return error(format!("{} must be either nearest, up, down or to-zero.", self.show(values[0])));
        }
        Ok(self.new_calc(name, values))
    }

    fn without_unit(&self, v: V) -> R<f64> {
        match v.k() {
            K::Num(0, n) => Ok(n),
            _ => error(format!("Expected {} to have no units.", self.show(v))),
        }
    }

    /// What a number with the unit `u` must be multiplied with to be in that
    /// unit for angles.
    fn angle_in(&mut self, u: u32, unit: &'static str, v: V) -> R<f64> {
        let wanted = self.intern(unit);
        match self.unit_factor(u, wanted) {
            Some(factor) => Ok(factor),
            None => error(format!("$number: Expected {} to have an angle unit (deg, grad, rad, turn).", self.show(v))),
        }
    }

    pub(super) fn degrees(&mut self, radians: f64) -> V {
        V::Num(self.intern("deg"), radians * (180.0 / std::f64::consts::PI))
    }
}

pub fn calc_symbol(op: Op) -> u8 {
    match op {
        Op::Add => b'+',
        Op::Sub => b'-',
        Op::Mul => b'*',
        _ => b'/',
    }
}

fn is_strategy(e: &Values, v: V) -> bool {
    matches!(v.k(), K::Str(_, id) if matches!(e.text(id), "nearest" | "up" | "down" | "to-zero"))
}

/// Fails if arguments are missing, unless text may stand for several.
fn enough(values: &[V], wanted: usize) -> R<()> {
    if values.len() == wanted || values.iter().any(|v| matches!(v.k(), K::Str(..))) {
        return Ok(());
    }
    let were = if values.len() == 1 { "was" } else { "were" };
    error(format!("{wanted} arguments required, but only {} {were} passed.", values.len()))
}

/// Rounds `n` to a multiple of `step`, which is `own` in its own unit.
fn round_with_step(how: &str, n: f64, own: f64, step: f64) -> f64 {
    if n.is_infinite() && own.is_infinite() || own == 0.0 || n.is_nan() || own.is_nan() {
        return f64::NAN;
    }
    if n.is_infinite() || own.is_infinite() && n == 0.0 {
        return n;
    }
    if own.is_infinite() {
        return match how {
            "up" if n > 0.0 => f64::INFINITY,
            "down" if n < 0.0 => f64::NEG_INFINITY,
            "nearest" | "to-zero" if n > 0.0 => 0.0,
            "down" => 0.0,
            _ => -0.0,
        };
    }
    let steps = n / step;
    let up = match how {
        "nearest" => return steps.round() * step,
        "up" => own >= 0.0,
        "down" => own < 0.0,
        _ => n < 0.0,
    };
    (if up { steps.ceil() } else { steps.floor() }) * step
}
