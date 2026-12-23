//! `@while` loops that only do arithmetic on local numbers run on a small
//! register machine. Units are worked out once, when the loop is compiled.
//! Anything it cannot prove numeric runs the ordinary way.

use crate::program::*;
use crate::values::*;

const REGS: usize = 64;

/// What a register holds until the loop sets it. No arithmetic gives this NaN.
const UNSET: u64 = 0x7ff8_5e7f_a11e_d000;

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
    /// Like `Le` for a loop of two sums, and runs the rest of that loop.
    Count,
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
    /// Its value from before the loop matters, so its unit must match. A
    /// variable without this is set in every round before anything reads it.
    enters: bool,
    written: bool,
}

struct Loop {
    cond: u32,
    vars: Vec<Var>,
    consts: Vec<(u8, f64)>,
    steps: Vec<Step>,
    /// False if the loop needs the interpreter.
    ok: bool,
}

struct Builder<'e> {
    ast: &'e Ast,
    /// The variables of the frame at hand.
    locals: &'e [V],
    out: Loop,
    next: u8,
    /// Blocks inside the loop body. Writes there may not happen.
    nested: u32,
    /// A division in it has to warn first.
    warns: bool,
}

type B<T> = Option<T>;

impl Builder<'_> {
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
        let K::Num(unit, _) = self.locals[slot as usize].k() else { return None };
        let reg = self.reg()?;
        self.out.vars.push(Var { slot, reg, unit, enters: true, written: false });
        Some(self.out.vars.len() - 1)
    }

    /// Computes an expression; returns its register and unit.
    fn value(&mut self, e: u32) -> B<(u8, u32)> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => {
                let K::Num(unit, n) = self.ast.lits[l as usize].k() else { return None };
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
            Expr::Div(..) => {
                self.warns = true;
                None
            }
            _ => None,
        }
    }

    /// Emits a condition that jumps when it equals `sense`.
    fn cond(&mut self, e: u32, sense: bool) -> B<Vec<usize>> {
        match self.ast.exprs[e as usize] {
            Expr::Paren(a) => self.cond(a, sense),
            Expr::Not(a) => self.cond(a, !sense),
            Expr::And(a, b) | Expr::Or(a, b) => {
                let or = matches!(self.ast.exprs[e as usize], Expr::Or(..));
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
            match self.ast.stmts[i as usize] {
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
                        let [cond, start, len] = self.ast.extra[at..at + 3] else { return None };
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

    /// Whether the loop from `start` only adds fixed amounts to two variables
    /// until the first drops below a limit.
    fn counts(&self, start: usize) -> bool {
        let [one, two, test] = self.out.steps[start..] else { return false };
        let sum = |s: Step| matches!(s.op, Do::Add | Do::Sub) && s.a == s.to;
        let fixed = |r: u8| r != one.to && r != two.to;
        sum(one)
            && sum(two)
            && one.to != two.to
            && fixed(one.b)
            && fixed(two.b)
            && test.op == Do::Le
            && test.b == one.to
            && fixed(test.a)
            && test.target as usize == start
    }

    fn while_loop(&mut self, cond: u32, body: Block) -> B<()> {
        // Tested once before the loop and then at its end, so each round takes
        // one jump. The first test also finds the variables that must exist.
        let exits = self.cond(cond, false)?;
        let start = self.out.steps.len() as u32;
        self.block(body)?;
        for jump in self.cond(cond, true)? {
            self.out.steps[jump].target = start;
        }
        if self.counts(start as usize) {
            self.out.steps.last_mut().unwrap().op = Do::Count;
        }
        self.patch(&exits);
        Some(())
    }
}

/// The loops compiled so far.
#[derive(Default)]
pub struct Loops(Vec<Loop>);

impl Loops {
    /// Runs a `@while` loop as arithmetic on the variables of the frame at
    /// hand. False if it has to run normally.
    pub fn run(&mut self, ast: &Ast, locals: &mut [V], cond: u32, body: Block) -> bool {
        if cfg!(feature = "no-numeric-loops") {
            return false;
        }
        // One compiled version for each combination of units.
        let (mut found, mut versions, mut failed) = (None, 0, 0);
        for (i, l) in self.0.iter().enumerate().filter(|(_, l)| l.cond == cond) {
            versions += 1;
            if !l.ok {
                failed += 1;
            } else if l
                .vars
                .iter()
                .all(|v| !v.enters || matches!(locals[v.slot as usize].k(), K::Num(u, _) if u == v.unit))
            {
                found = Some(i);
                break;
            }
        }
        let i = match found {
            Some(i) => i,
            None if versions >= 32 || failed >= 8 => return false,
            None => {
                let out = Loop { cond, vars: Vec::new(), consts: Vec::new(), steps: Vec::new(), ok: true };
                let mut b = Builder { ast, locals, out, next: 0, nested: 0, warns: false };
                b.out.ok = b.while_loop(cond, body).is_some();
                if b.warns {
                    return false;
                }
                let done = b.out;
                let ok = done.ok;
                self.0.push(done);
                if !ok {
                    return false;
                }
                self.0.len() - 1
            }
        };
        let l = &self.0[i];
        let mut regs = [0.0f64; REGS];
        for v in &l.vars {
            regs[v.reg as usize] = match locals[v.slot as usize].k() {
                K::Num(_, n) if v.enters => n,
                _ => f64::from_bits(UNSET),
            };
        }
        for c in &l.consts {
            regs[c.0 as usize] = c.1;
        }
        run(&l.steps, &mut regs);
        for v in &l.vars {
            let n = regs[v.reg as usize];
            // It stays unset if the loop ended before its first round.
            if v.written && n.to_bits() != UNSET {
                locals[v.slot as usize] = V::Num(v.unit, n);
            }
        }
        true
    }
}

/// Runs a loop that `counts` accepted, with its variables in registers.
fn count(steps: &[Step], start: usize, limit: f64, regs: &mut [f64; REGS]) {
    let (one, two) = (steps[start], steps[start + 1]);
    let by = |s: Step| if s.op == Do::Sub { -regs[s.b as usize % REGS] } else { regs[s.b as usize % REGS] };
    let (by_one, by_two) = (by(one), by(two));
    let (mut x, mut y) = (regs[one.to as usize % REGS], regs[two.to as usize % REGS]);
    while fuzzy_le(limit, x) {
        x += by_one;
        y += by_two;
    }
    regs[one.to as usize % REGS] = x;
    regs[two.to as usize % REGS] = y;
}

fn run(steps: &[Step], regs: &mut [f64; REGS]) {
    let mut at = 0;
    while let Some(&s) = steps.get(at) {
        at += 1;
        let (a, b) = (regs[s.a as usize % REGS], regs[s.b as usize % REGS]);
        let to = &mut regs[s.to as usize % REGS];
        let target = s.target as usize;
        // One dispatch for each step, so the processor can learn the order.
        match s.op {
            Do::Add => *to = a + b,
            Do::Sub => *to = a - b,
            Do::Mul => *to = a * b,
            Do::Div => *to = a / b,
            Do::Mod => *to = modulo(a, b),
            Do::Neg => *to = -a,
            Do::Move => *to = a,
            Do::Jump => at = target,
            Do::Eq if fuzzy_eq(a, b) => at = target,
            Do::Ne if !fuzzy_eq(a, b) => at = target,
            Do::Lt if fuzzy_lt(a, b) => at = target,
            Do::Le if fuzzy_le(a, b) => at = target,
            Do::Count => count(steps, target, a, regs),
            Do::NotLt if !fuzzy_lt(a, b) => at = target,
            Do::NotLe if !fuzzy_le(a, b) => at = target,
            _ => {}
        }
    }
}
