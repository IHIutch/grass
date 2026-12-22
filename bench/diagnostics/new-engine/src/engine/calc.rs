//! Evaluates calculations.

use super::Engine;
use crate::program::*;
use crate::values::calc::CalcKind;
use crate::values::*;

impl Engine<'_> {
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
            return unsupported(format!("{}()", self.v.strs.get(name)));
        }
        if args.len == 0 {
            return error("Missing argument.");
        }
        let legacy = kind.legacy();
        let mut values = Vec::with_capacity(args.len as usize);
        for i in 0..args.len {
            let v = self.calc_operand(self.ast.extra[(args.start + i) as usize], legacy)?;
            values.push(self.v.calc_simplify(v)?);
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
        let plain = self.v.strs.intern(&self.v.strs.get(name).to_ascii_lowercase());
        let whole = |e: &mut Self, values: &[V]| {
            e.v.calc_verify(values)?;
            Ok(Some(e.v.new_calc(plain, values)))
        };
        match kind {
            CalcKind::Calc => match values[0].k() {
                K::Num(..) | K::Calc(_) => Ok(Some(values[0])),
                _ => Ok(Some(self.v.new_calc(plain, &[values[0]]))),
            },
            CalcKind::Min | CalcKind::Max => {
                let mut best: Option<(u32, f64)> = None;
                for &v in &values {
                    let K::Num(u, n) = v.k() else { return whole(self, &values) };
                    let Some((bu, bn)) = best else {
                        best = Some((u, n));
                        continue;
                    };
                    if !self.v.unit_compatible(bu, u) {
                        return whole(self, &values);
                    }
                    let other = if bu == 0 || u == 0 { n } else { n * self.v.unit_factor(u, bu).unwrap() };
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
                        if let (Some(fl), Some(fh)) = (self.v.unit_factor(lu, vu), self.v.unit_factor(hu, vu)) {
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

    /// Whether an expression could be part of a calculation.
    fn calc_safe(&self, e: u32) -> bool {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Num(..) => true,
                K::Str(false, id) => !self.v.strs.get(id).starts_with(['!', '#']),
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
                    let text = format!("({})", self.v.strs.get(id));
                    self.v.str(false, &text)
                } else {
                    v
                }
            }
            Expr::Bin(op @ (Op::Add | Op::Sub | Op::Mul | Op::Div), a, b) => {
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                return self.v.calc_operate(op, a, b, legacy);
            }
            Expr::Slash(a, b) => {
                let a = self.calc_operand(a, legacy)?;
                let b = self.calc_operand(b, legacy)?;
                return self.v.calc_operate(Op::Div, a, b, legacy);
            }
            Expr::Lit(l) => match self.ast.lits[l as usize].k() {
                K::Str(false, id) => match self.v.strs.get(id).to_ascii_lowercase().as_str() {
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
        let v = self.v.unslash(v);
        match v.k() {
            K::Num(..) | K::Calc(_) | K::Str(false, _) | K::CalcOp(_) => Ok(v),
            _ => error(format!("Value {} can't be used in a calculation.", self.v.inspect(v))),
        }
    }

    // ---- text -----------------------------------------------------------

}
