//! `calc()` and the other calculation functions.

use crate::ast::*;
use crate::base::*;
use crate::value::*;
use crate::Engine;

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
    fn legacy(self) -> bool {
        matches!(self, CalcKind::Min | CalcKind::Max | CalcKind::Round | CalcKind::Abs)
    }
}

impl<'a> Engine<'a> {
    /// Evaluates a calculation, or returns `None` if the Sass function of
    /// the same name applies instead.
    pub fn calculation(&mut self, kind: CalcKind, name: u32, args: &Args) -> R<Option<V>> {
        let simple = args.named_len == 0 && args.rest == NONE;
        if kind == CalcKind::Abs && simple && args.len == 1 {
            // A number in a variable, by far the commonest argument.
            if let Expr::Local(slot) = self.ast.exprs[self.ast.extra[args.start as usize] as usize] {
                if let K::Num(u, n) = self.local(slot).k() {
                    return Ok(Some(V::Num(u, n.abs())));
                }
            }
        }
        if kind.legacy() {
            let safe = simple
                && (args.start..args.start + args.len).all(|i| self.calc_safe(self.ast.extra[i as usize]));
            if !safe {
                return Ok(None);
            }
        } else if !simple {
            return error("Keyword and rest arguments can't be used with calculations.");
        }
        if kind == CalcKind::Other {
            return unsupported(format!("{}()", self.strs.get(name)));
        }
        if args.len == 0 {
            return error("Missing argument.");
        }
        let legacy = kind.legacy();
        let mut values = Vec::with_capacity(args.len as usize);
        for i in 0..args.len {
            let v = self.calc_operand(self.ast.extra[(args.start + i) as usize], legacy)?;
            values.push(self.calc_simplify(v)?);
        }
        let max_args = match kind {
            CalcKind::Calc | CalcKind::Abs => 1,
            CalcKind::Clamp => 3,
            CalcKind::Round if values.len() > 1 => return unsupported("round() with a step"),
            _ => usize::MAX,
        };
        if values.len() > max_args {
            return error(format!("Only {max_args} arguments allowed, but {} were passed.", values.len()));
        }
        let plain = self.strs.intern(&self.strs.get(name).to_ascii_lowercase());
        let whole = |e: &mut Self, values: &[V]| {
            e.calc_verify(values)?;
            Ok(Some(e.new_calc(plain, values)))
        };
        match kind {
            CalcKind::Calc => match values[0].k() {
                K::Num(..) | K::Calc(_) => Ok(Some(values[0])),
                _ => Ok(Some(self.new_calc(plain, &[values[0]]))),
            },
            CalcKind::Min | CalcKind::Max => {
                let mut best: Option<(u32, f64)> = None;
                for &v in &values {
                    let K::Num(u, n) = v.k() else { return whole(self, &values) };
                    let Some((bu, bn)) = best else {
                        best = Some((u, n));
                        continue;
                    };
                    if !self.unit_compatible(bu, u) {
                        return whole(self, &values);
                    }
                    let other = if bu == 0 || u == 0 { n } else { n * self.unit_factor(u, bu).unwrap() };
                    let better = if kind == CalcKind::Min { fuzzy_lt(other, bn) } else { fuzzy_lt(bn, other) };
                    if better {
                        best = Some((u, n));
                    }
                }
                Ok(best.map(|(u, n)| V::Num(u, n)))
            }
            CalcKind::Clamp => {
                if values.len() == 3 {
                    if let (K::Num(lu, l), K::Num(vu, v), K::Num(hu, h)) = (values[0].k(), values[1].k(), values[2].k()) {
                        if let (Some(fl), Some(fh)) = (self.unit_factor(lu, vu), self.unit_factor(hu, vu)) {
                            return Ok(Some(if fuzzy_le(v, l * fl) {
                                values[0]
                            } else if fuzzy_le(h * fh, v) {
                                values[2]
                            } else {
                                values[1]
                            }));
                        }
                    }
                } else if !values.iter().any(|v| matches!(v.k(), K::Str(..) | K::Calc(_))) {
                    return error("3 arguments required.");
                }
                whole(self, &values)
            }
            CalcKind::Round => match values[0].k() {
                K::Num(u, n) => Ok(Some(V::Num(u, n.round()))),
                _ => whole(self, &values),
            },
            CalcKind::Abs => match values[0].k() {
                K::Num(u, n) => Ok(Some(V::Num(u, n.abs()))),
                _ => whole(self, &values),
            },
            CalcKind::Other => unreachable!(),
        }
    }

    fn new_calc(&mut self, name: u32, args: &[V]) -> V {
        let ptr = self.strs.bump.alloc(std::mem::size_of_val(args), 8).cast::<V>();
        // SAFETY: freshly allocated for exactly these items.
        let kept: &'a [V] = unsafe {
            std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len());
            std::slice::from_raw_parts(ptr, args.len())
        };
        self.calcs.push(Calc { name, args: kept });
        V::Calc(self.calcs.len() as u32 - 1)
    }

    /// Whether an expression could be part of a calculation.
    fn calc_safe(&self, e: u32) -> bool {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Num(..) => true,
                K::Str(false, id) => !self.strs.get(id).starts_with(['!', '#']),
                _ => false,
            },
            Expr::Local(_)
            | Expr::Maybe(..)
            | Expr::Global(_)
            | Expr::NsVar(_)
            | Expr::Call(_)
            | Expr::If(_)
            | Expr::Text(false, _) => true,
            Expr::Paren(a) => self.calc_safe(a),
            Expr::Bin(Op::Add | Op::Sub | Op::Mul | Op::Div, a, b) | Expr::Slash(a, b) => {
                self.calc_safe(a) && self.calc_safe(b)
            }
            Expr::List(l) => {
                let l = self.ast.lists[l as usize];
                l.sep == Sep::Space
                    && !l.brackets
                    && (l.start..l.start + l.len).all(|i| self.calc_safe(self.ast.extra[i as usize]))
            }
            _ => false,
        }
    }

    fn calc_operand(&mut self, e: u32, legacy: bool) -> R<V> {
        let v = match self.ast.exprs[e as usize] {
            Expr::Paren(inner) => {
                let v = self.calc_operand(inner, legacy)?;
                if let K::Str(false, id) = v.k() {
                    let text = format!("({})", self.strs.get(id));
                    self.str(false, &text)
                } else {
                    v
                }
            }
            Expr::Bin(op @ (Op::Add | Op::Sub | Op::Mul | Op::Div), a, b) => {
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                return self.calc_operate(op, a, b, legacy);
            }
            Expr::Slash(a, b) => {
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                return self.calc_operate(Op::Div, a, b, legacy);
            }
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Str(false, id) => match self.strs.get(id).to_ascii_lowercase().as_str() {
                    "pi" => V::Num(0, std::f64::consts::PI),
                    "e" => V::Num(0, std::f64::consts::E),
                    "infinity" => V::Num(0, f64::INFINITY),
                    "-infinity" => V::Num(0, f64::NEG_INFINITY),
                    "nan" => V::Num(0, f64::NAN),
                    _ => V::Str(false, id),
                },
                K::List(_) => return unsupported("a list in a calculation"),
                _ => self.ast.lits[l as usize],
            },
            Expr::Local(_)
            | Expr::Maybe(..)
            | Expr::Global(_)
            | Expr::NsVar(_)
            | Expr::Call(_)
            | Expr::If(_)
            | Expr::Text(false, _) => self.expr(e)?,
            Expr::List(_) => return unsupported("a list in a calculation"),
            _ => return error("This expression can't be used in a calculation."),
        };
        let v = self.unslash(v);
        match v.k() {
            K::Num(..) | K::Calc(_) | K::Str(false, _) | K::CalcOp(_) => Ok(v),
            _ => error(format!("Value {} can't be used in a calculation.", self.inspect(v))),
        }
    }

    fn calc_simplify(&mut self, v: V) -> R<V> {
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

    fn calc_operate(&mut self, op: Op, a: V, b: V, legacy: bool) -> R<V> {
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
    fn calc_verify(&self, args: &[V]) -> R<()> {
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

    fn never_compatible(&self, a: u32, b: u32) -> bool {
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

    // ---- text -----------------------------------------------------------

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

    fn write_parens(&self, out: &mut Vec<u8>, v: V, parens: bool, inspect: bool) -> R<()> {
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
