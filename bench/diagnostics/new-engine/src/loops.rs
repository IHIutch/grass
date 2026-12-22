//! `@while` loops that only do arithmetic on local numbers run on a small
//! register machine. Units are worked out once, when the loop is compiled.
//! Anything it cannot prove numeric runs the ordinary way.

use crate::ast::*;
use crate::base::*;
use crate::eval::modulo;
use crate::value::*;
use crate::Engine;

const REGS: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Do {
    Move,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Neg,
    Jump,
    // Jump when the comparison holds.
    Eq,
    Ne,
    Lt,
    Le,
    // Jump when it does not. NaN makes these differ from the opposites.
    NotLt,
    NotLe,
}

#[derive(Clone, Copy)]
struct Step {
    op: Do,
    to: u8,
    a: u8,
    b: u8,
    target: u32,
}

/// A local variable the loop uses.
#[derive(Clone, Copy)]
struct Var {
    slot: u32,
    reg: u8,
    unit: u32,
    /// Its value from before the loop matters, so its unit must match.
    enters: bool,
    written: bool,
}

pub struct Loop {
    cond: u32,
    vars: Vec<Var>,
    consts: Vec<(u8, f64)>,
    steps: Vec<Step>,
    /// How many times this loop has been compiled.
    tries: u32,
    /// False if the loop needs the interpreter.
    ok: bool,
}

struct Builder<'e, 'a> {
    e: &'e Engine<'a>,
    out: Loop,
    next: u8,
    /// Blocks inside the loop body. Writes there may not happen.
    nested: u32,
}

type B<T> = Option<T>;

impl Builder<'_, '_> {
    fn reg(&mut self) -> B<u8> {
        let r = self.next;
        self.next += 1;
        (usize::from(r) < REGS).then_some(r)
    }

    fn emit(&mut self, op: Do, to: u8, a: u8, b: u8, target: u32) -> usize {
        self.out.steps.push(Step { op, to, a, b, target });
        self.out.steps.len() - 1
    }

    fn patch(&mut self, jumps: &[usize]) {
        let here = self.out.steps.len() as u32;
        for &j in jumps {
            self.out.steps[j].target = here;
        }
    }

    fn var(&self, slot: u32) -> Option<usize> {
        self.out.vars.iter().position(|v| v.slot == slot)
    }

    fn enter_var(&mut self, slot: u32) -> B<usize> {
        let V::Num(unit, _) = self.e.local(slot) else { return None };
        let reg = self.reg()?;
        self.out.vars.push(Var { slot, reg, unit, enters: true, written: false });
        Some(self.out.vars.len() - 1)
    }

    /// Computes an expression; returns its register and unit.
    fn value(&mut self, e: u32) -> B<(u8, u32)> {
        match self.e.ast.exprs[e as usize] {
            Expr::Lit(l) => {
                let V::Num(unit, n) = self.e.ast.lits[l as usize] else { return None };
                let known = self.out.consts.iter().find(|c| c.1.to_bits() == n.to_bits()).map(|c| c.0);
                let reg = match known {
                    Some(r) => r,
                    None => {
                        let r = self.reg()?;
                        self.out.consts.push((r, n));
                        r
                    }
                };
                Some((reg, unit))
            }
            Expr::Local(slot) => {
                let i = match self.var(slot) {
                    Some(i) => i,
                    None => self.enter_var(slot)?,
                };
                Some((self.out.vars[i].reg, self.out.vars[i].unit))
            }
            Expr::Paren(a) => self.value(a),
            Expr::Neg(a) => {
                let (a, unit) = self.value(a)?;
                let to = self.reg()?;
                self.emit(Do::Neg, to, a, 0, 0);
                Some((to, unit))
            }
            Expr::Bin(op, a, b) => {
                let (a, u1) = self.value(a)?;
                let (b, u2) = self.value(b)?;
                if u1 != u2 && u1 != 0 && u2 != 0 {
                    return None;
                }
                let either = if u1 == 0 { u2 } else { u1 };
                let (op, unit) = match op {
                    Op::Add => (Do::Add, either),
                    Op::Sub => (Do::Sub, either),
                    Op::Mod => (Do::Mod, either),
                    Op::Mul if u1 == 0 || u2 == 0 => (Do::Mul, either),
                    Op::Div if u2 == 0 => (Do::Div, u1),
                    _ => return None,
                };
                let to = self.reg()?;
                self.emit(op, to, a, b, 0);
                Some((to, unit))
            }
            _ => None,
        }
    }

    /// Emits a condition that jumps when it equals `sense`.
    fn cond(&mut self, e: u32, sense: bool) -> B<Vec<usize>> {
        match self.e.ast.exprs[e as usize] {
            Expr::Paren(a) => self.cond(a, sense),
            Expr::Not(a) => self.cond(a, !sense),
            Expr::And(a, b) | Expr::Or(a, b) => {
                let or = matches!(self.e.ast.exprs[e as usize], Expr::Or(..));
                let mut first = self.cond(a, or)?;
                let second = self.cond(b, sense)?;
                if or == sense {
                    first.extend(second);
                    Some(first)
                } else {
                    self.patch(&first);
                    Some(second)
                }
            }
            Expr::Bin(op, a, b) => {
                let (a, u1) = self.value(a)?;
                let (b, u2) = self.value(b)?;
                if u1 != u2 && (matches!(op, Op::Eq | Op::Ne) || u1 != 0 && u2 != 0) {
                    return None;
                }
                let (jump, a, b) = match (op, sense) {
                    (Op::Eq, true) | (Op::Ne, false) => (Do::Eq, a, b),
                    (Op::Eq, false) | (Op::Ne, true) => (Do::Ne, a, b),
                    (Op::Lt, true) => (Do::Lt, a, b),
                    (Op::Lt, false) => (Do::NotLt, a, b),
                    (Op::Le, true) => (Do::Le, a, b),
                    (Op::Le, false) => (Do::NotLe, a, b),
                    (Op::Gt, true) => (Do::Lt, b, a),
                    (Op::Gt, false) => (Do::NotLt, b, a),
                    (Op::Ge, true) => (Do::Le, b, a),
                    (Op::Ge, false) => (Do::NotLe, b, a),
                    _ => return None,
                };
                Some(vec![self.emit(jump, 0, a, b, 0)])
            }
            _ => None,
        }
    }

    fn block(&mut self, b: Block) -> B<()> {
        for i in b.start..b.start + b.len {
            match self.e.ast.stmts[i as usize] {
                Stmt::SetLocal(slot, e) => {
                    let mark = self.next;
                    let (from, unit) = self.value(e)?;
                    let i = match self.var(slot) {
                        Some(i) => i,
                        None if self.nested > 0 => self.enter_var(slot)?,
                        None => {
                            let reg = self.reg()?;
                            self.out.vars.push(Var { slot, reg, unit, enters: false, written: true });
                            self.out.vars.len() - 1
                        }
                    };
                    let v = &mut self.out.vars[i];
                    if v.unit != unit {
                        return None;
                    }
                    v.written = true;
                    let to = v.reg;
                    // Store straight into the variable where possible.
                    match self.out.steps.last_mut() {
                        Some(s) if s.to == from && from >= mark && (s.op as u8) < Do::Jump as u8 => s.to = to,
                        _ => {
                            self.emit(Do::Move, to, from, 0, 0);
                        }
                    }
                }
                Stmt::While(cond, body) => {
                    self.nested += 1;
                    self.while_loop(cond, body)?;
                    self.nested -= 1;
                }
                Stmt::If(start, count) => {
                    self.nested += 1;
                    let mut done = Vec::new();
                    for c in 0..count {
                        let at = (start + c * 3) as usize;
                        let [cond, start, len] = self.e.ast.extra[at..at + 3] else { return None };
                        let skip = if cond == NONE { Vec::new() } else { self.cond(cond, false)? };
                        self.block(Block { start, len })?;
                        done.push(self.emit(Do::Jump, 0, 0, 0, 0));
                        self.patch(&skip);
                    }
                    self.patch(&done);
                    self.nested -= 1;
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn while_loop(&mut self, cond: u32, body: Block) -> B<()> {
        let start = self.out.steps.len() as u32;
        let exits = self.cond(cond, false)?;
        self.block(body)?;
        self.emit(Do::Jump, 0, 0, 0, start);
        self.patch(&exits);
        Some(())
    }
}

impl<'a> Engine<'a> {
    /// Runs a `@while` loop as arithmetic. False if it has to run normally.
    pub fn numeric_loop(&mut self, cond: u32, body: Block) -> bool {
        if cfg!(feature = "no-numeric-loops") {
            return false;
        }
        let mut at = self.loops.iter().position(|l| l.cond == cond);
        if let Some(i) = at {
            let l = &self.loops[i];
            let fits = l.vars.iter().all(|v| !v.enters || matches!(self.local(v.slot), V::Num(u, _) if u == v.unit));
            if !fits || !l.ok {
                if l.tries > 8 {
                    return false;
                }
                at = None;
            }
        }
        let i = match at {
            Some(i) => i,
            None => {
                let tries = self.loops.iter().find(|l| l.cond == cond).map_or(0, |l| l.tries);
                let out = Loop { cond, vars: Vec::new(), consts: Vec::new(), steps: Vec::new(), tries: tries + 1, ok: true };
                let mut b = Builder { e: self, out, next: 0, nested: 0 };
                b.out.ok = b.while_loop(cond, body).is_some();
                let done = b.out;
                let ok = done.ok;
                let i = match self.loops.iter().position(|l| l.cond == cond) {
                    Some(i) => {
                        self.loops[i] = done;
                        i
                    }
                    None => {
                        self.loops.push(done);
                        self.loops.len() - 1
                    }
                };
                if !ok {
                    return false;
                }
                i
            }
        };
        let l = &self.loops[i];
        let mut regs = [0.0f64; REGS];
        for v in &l.vars {
            if let (true, V::Num(_, n)) = (v.enters, self.local(v.slot)) {
                regs[v.reg as usize] = n;
            }
        }
        for c in &l.consts {
            regs[c.0 as usize] = c.1;
        }
        run(&l.steps, &mut regs);
        for i2 in 0..self.loops[i].vars.len() {
            let v = self.loops[i].vars[i2];
            if v.written && v.enters {
                self.set_local(v.slot, V::Num(v.unit, regs[v.reg as usize]));
            }
        }
        true
    }
}

fn run(steps: &[Step], regs: &mut [f64; REGS]) {
    let mut at = 0;
    while let Some(&s) = steps.get(at) {
        at += 1;
        let (a, b) = (regs[s.a as usize % REGS], regs[s.b as usize % REGS]);
        let jump = match s.op {
            Do::Jump => true,
            Do::Eq => fuzzy_eq(a, b),
            Do::Ne => !fuzzy_eq(a, b),
            Do::Lt => fuzzy_lt(a, b),
            Do::Le => fuzzy_le(a, b),
            Do::NotLt => !fuzzy_lt(a, b),
            Do::NotLe => !fuzzy_le(a, b),
            _ => {
                regs[s.to as usize % REGS] = match s.op {
                    Do::Add => a + b,
                    Do::Sub => a - b,
                    Do::Mul => a * b,
                    Do::Div => a / b,
                    Do::Mod => modulo(a, b),
                    Do::Neg => -a,
                    _ => a,
                };
                false
            }
        };
        if jump {
            at = s.target as usize;
        }
    }
}
