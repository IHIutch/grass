//! `calc()` and the other calculation functions.

use super::base::*;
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
    pub fn new_calc(&mut self, name: u32, args: &[V]) -> V {
        let ptr = self.strs.bump.alloc(std::mem::size_of_val(args), 8).cast::<V>();
        // SAFETY: freshly allocated for exactly these items.
        let kept: &'a [V] = unsafe {
            std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len());
            std::slice::from_raw_parts(ptr, args.len())
        };
        self.calcs.push(Calc { name, args: kept });
        V::Calc(self.calcs.len() as u32 - 1)
    }

    pub fn calc_simplify(&mut self, v: V) -> R<V> {
        let K::Calc(c) = v.k() else { return Ok(v) };
        let (name, arg) = (self.calcs[c as usize].name, self.calcs[c as usize].args[0]);
        if self.strs.get(name) != "calc" {
            return Ok(v);
        }
        if let K::Str(false, id) = arg.k() {
            let s = self.strs.get(id);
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

    pub fn calc_operate(&mut self, op: Op, a: V, b: V, legacy: bool) -> R<V> {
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
                _ if legacy => self.unit_compatible(u1, u2),
                _ => u1 == u2 || self.unit_factor(u1, u2).is_some(),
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
                return error(format!("Number {} isn't compatible with CSS calculations.", self.inspect(v)));
            }
        }
        for (i, &a) in args.iter().enumerate() {
            let K::Num(u1, _) = a.k() else { continue };
            for &b in &args[i + 1..] {
                let K::Num(u2, _) = b.k() else { continue };
                if self.never_compatible(u1, u2) {
                    return error(format!("{} and {} are incompatible.", self.inspect(a), self.inspect(b)));
                }
            }
        }
        Ok(())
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
            match self.strs.get(u).to_ascii_lowercase().as_str() {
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

    pub fn write_calc_num(&self, out: &mut Vec<u8>, unit: u32, n: f64, inspect: bool) -> R<()> {
        if unit >= UNIT_COMPLEX {
            return unsupported("writing a number with several units");
        }
        if n.is_finite() {
            if inspect { write_exact(out, n) } else { write_f64(out, n) }
            self.write_unit(out, unit);
            return Ok(());
        }
        out.extend_from_slice(if n.is_nan() {
            b"NaN"
        } else if n < 0.0 {
            b"-infinity"
        } else {
            b"infinity"
        });
        if unit != 0 {
            out.extend_from_slice(b" * 1");
            self.write_unit(out, unit);
        }
        Ok(())
    }

    pub fn write_calc_arg(&self, out: &mut Vec<u8>, v: V, inspect: bool) -> R<()> {
        match v.k() {
            K::Num(u, n) => self.write_calc_num(out, u, n, inspect),
            K::CalcOp(id) => {
                let op = self.calc_ops[id as usize];
                let level = |o: u8| if matches!(o, b'+' | b'-') { 1 } else { 2 };
                let inner = |v: V| match v.k() {
                    K::CalcOp(i) => Some(self.calc_ops[i as usize].op),
                    _ => None,
                };
                let left = inner(op.left).is_some_and(|o| level(o) < level(op.op));
                self.write_parens(out, op.left, left, inspect)?;
                out.push(b' ');
                out.push(op.op);
                out.push(b' ');
                let right = match (inner(op.right), op.op) {
                    (Some(_), b'/') => true,
                    (Some(_), b'+') => false,
                    (Some(o), _) => level(o) == 1,
                    (None, b'/') => matches!(op.right.k(), K::Num(u, n) if !n.is_finite() && u != 0),
                    _ => false,
                };
                self.write_parens(out, op.right, right, inspect)
            }
            _ => self.write(out, v, inspect, true),
        }
    }

    pub fn write_parens(&self, out: &mut Vec<u8>, v: V, parens: bool, inspect: bool) -> R<()> {
        if parens {
            out.push(b'(');
        }
        self.write_calc_arg(out, v, inspect)?;
        if parens {
            out.push(b')');
        }
        Ok(())
    }
}
