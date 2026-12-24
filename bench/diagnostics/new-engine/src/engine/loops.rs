//! `@while` loops that only add, subtract and compare local numbers run on a
//! small register machine. Units are worked out once, when the loop is
//! compiled. Every other loop runs the ordinary way.

use crate::program::*;
use crate::values::*;

const REGS: usize = 64;

/// What a register holds until the loop sets it. No arithmetic gives this NaN.
const UNSET: u64 = 0x7ff8_5e7f_a11e_d000;

#[derive(Clone, Copy)]
enum Do {
    Move,
    Add,
    Sub,
    Mul,
    Jump,
    // Jump when the comparison holds, or when it does not. NaN makes these
    // differ from the opposites.
    Lt,
    NotLt,
    Le,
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
    /// None if the loop needs the interpreter.
    steps: Option<Vec<Step>>,
}

struct Builder<'e> {
    ast: &'e Ast,
    /// The variables of the frame at hand.
    locals: &'e [V],
    vars: Vec<Var>,
    consts: Vec<(u8, f64)>,
    steps: Vec<Step>,
    regs: u8,
    /// Blocks inside the loop body. Writes there may not happen.
    nested: u32,
}

impl Builder<'_> {
    fn reg(&mut self) -> Option<u8> {
        self.regs += 1;
        (usize::from(self.regs) < REGS).then_some(self.regs)
    }

    fn emit(&mut self, op: Do, to: u8, a: u8, b: u8) -> usize {
        self.steps.push(Step { op, to, a, b, target: 0 });
        self.steps.len() - 1
    }

    /// Makes these jumps go to a step.
    fn patch(&mut self, jumps: &[usize], target: usize) {
        for &jump in jumps {
            self.steps[jump].target = target as u32;
        }
    }

    /// The index of a variable. One that is new has the unit `set` that the loop
    /// is about to give it, or that of its value from before.
    fn var(&mut self, slot: u32, set: Option<u32>) -> Option<usize> {
        if let Some(i) = self.vars.iter().position(|v| v.slot == slot) {
            return Some(i);
        }
        let unit = match (set, self.locals[slot as usize].k()) {
            (Some(unit), _) => unit,
            (None, K::Num(unit, _)) => unit,
            _ => return None,
        };
        let reg = self.reg()?;
        self.vars.push(Var { slot, reg, unit, enters: set.is_none(), written: false });
        Some(self.vars.len() - 1)
    }

    /// Computes an expression; returns its register and unit.
    fn value(&mut self, e: u32) -> Option<(u8, u32)> {
        match self.ast.exprs[e as usize] {
            Expr::Lit(l) => {
                let K::Num(unit, n) = self.ast.lits[l as usize].k() else { return None };
                let reg = self.reg()?;
                self.consts.push((reg, n));
                Some((reg, unit))
            }
            Expr::Local(slot) => {
                let i = self.var(slot, None)?;
                Some((self.vars[i].reg, self.vars[i].unit))
            }
            Expr::Bin(op, a, b) => {
                let ((a, one), (b, other)) = (self.value(a)?, self.value(b)?);
                let unit = together(one, other)?;
                let op = match op {
                    Op::Add => Do::Add,
                    Op::Sub => Do::Sub,
                    Op::Mul if one == 0 || other == 0 => Do::Mul,
                    _ => return None,
                };
                let to = self.reg()?;
                self.emit(op, to, a, b);
                Some((to, unit))
            }
            _ => None,
        }
    }

    /// Emits a condition that jumps when it equals `sense`.
    fn cond(&mut self, e: u32, sense: bool) -> Option<Vec<usize>> {
        let (op, a, b) = match self.ast.exprs[e as usize] {
            Expr::And(a, b) | Expr::Or(a, b) => {
                let or = matches!(self.ast.exprs[e as usize], Expr::Or(..));
                let mut first = self.cond(a, or)?;
                let second = self.cond(b, sense)?;
                if or != sense {
                    self.patch(&first, self.steps.len());
                    return Some(second);
                }
                first.extend(second);
                return Some(first);
            }
            Expr::Bin(op, a, b) => (op, a, b),
            _ => return None,
        };
        let ((a, one), (b, other)) = (self.value(a)?, self.value(b)?);
        together(one, other)?;
        let (a, b) = if matches!(op, Op::Gt | Op::Ge) { (b, a) } else { (a, b) };
        let jump = match op {
            Op::Lt | Op::Gt => [Do::NotLt, Do::Lt],
            Op::Le | Op::Ge => [Do::NotLe, Do::Le],
            _ => return None,
        };
        Some(vec![self.emit(jump[usize::from(sense)], 0, a, b)])
    }

    fn block(&mut self, b: Block) -> Option<()> {
        for i in b.start..b.start + b.len {
            match self.ast.stmts[i as usize] {
                Stmt::SetLocal(slot, e) => {
                    let (from, unit) = self.value(e)?;
                    let i = self.var(slot, Some(unit).filter(|_| self.nested == 0))?;
                    let var = &mut self.vars[i];
                    if var.unit != unit {
                        return None;
                    }
                    var.written = true;
                    let to = var.reg;
                    match self.steps.last_mut() {
                        // Its last step may as well set the variable.
                        Some(last) if matches!(self.ast.exprs[e as usize], Expr::Bin(..)) => last.to = to,
                        _ => _ = self.emit(Do::Move, to, from, 0),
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
                    for clause in self.ast.extra[start as usize..].chunks(3).take(count as usize) {
                        let skip = if clause[0] == NONE { Vec::new() } else { self.cond(clause[0], false)? };
                        self.block(Block { start: clause[1], len: clause[2] })?;
                        done.push(self.emit(Do::Jump, 0, 0, 0));
                        self.patch(&skip, self.steps.len());
                    }
                    self.patch(&done, self.steps.len());
                    self.nested -= 1;
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn while_loop(&mut self, cond: u32, body: Block) -> Option<()> {
        // Tested once before the loop and then at its end, so each round takes
        // one jump. The first test also finds the variables that must exist.
        let exits = self.cond(cond, false)?;
        let start = self.steps.len();
        self.block(body)?;
        let again = self.cond(cond, true)?;
        self.patch(&again, start);
        self.patch(&exits, self.steps.len());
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
        // One compiled version for each combination of units.
        let fits = |v: &Var| !v.enters || matches!(locals[v.slot as usize].k(), K::Num(unit, _) if unit == v.unit);
        let mut versions = self.0.iter().filter(|l| l.cond == cond);
        let i = match self.0.iter().position(|l| l.cond == cond && l.steps.is_some() && l.vars.iter().all(fits)) {
            Some(i) => i,
            None if versions.nth(8).is_some() => return false,
            None => {
                let (vars, consts, steps) = Default::default();
                let mut b = Builder { ast, locals, vars, consts, steps, regs: 0, nested: 0 };
                let done = b.while_loop(cond, body);
                self.0.push(Loop { cond, vars: b.vars, consts: b.consts, steps: done.map(|()| b.steps) });
                self.0.len() - 1
            }
        };
        let Loop { vars, consts, steps: Some(steps), .. } = &self.0[i] else { return false };
        let mut regs = [f64::from_bits(UNSET); REGS];
        for v in vars.iter().filter(|v| v.enters) {
            let K::Num(_, n) = locals[v.slot as usize].k() else { unreachable!() };
            regs[v.reg as usize] = n;
        }
        for c in consts {
            regs[c.0 as usize] = c.1;
        }
        run(steps, &mut regs);
        for v in vars.iter().filter(|v| v.written) {
            // It stays unset if the loop ended before its first round.
            if regs[v.reg as usize].to_bits() != UNSET {
                locals[v.slot as usize] = V::Num(v.unit, regs[v.reg as usize]);
            }
        }
        true
    }
}

/// The unit of a sum of numbers with these units.
fn together(one: u32, other: u32) -> Option<u32> {
    match (one, other) {
        (0, unit) | (unit, 0) => Some(unit),
        _ => (one == other).then_some(one),
    }
}

fn run(steps: &[Step], regs: &mut [f64; REGS]) {
    let mut at = 0;
    while let Some(&s) = steps.get(at) {
        at += 1;
        let (a, b) = (regs[s.a as usize % REGS], regs[s.b as usize % REGS]);
        let to = &mut regs[s.to as usize % REGS];
        let target = s.target as usize;
        match s.op {
            Do::Add => *to = a + b,
            Do::Sub => *to = a - b,
            Do::Mul => *to = a * b,
            Do::Move => *to = a,
            Do::Jump => at = target,
            Do::Lt if fuzzy_lt(a, b) => at = target,
            Do::Le if fuzzy_le(a, b) => at = target,
            Do::NotLt if !fuzzy_lt(a, b) => at = target,
            Do::NotLe if !fuzzy_le(a, b) => at = target,
            _ => {}
        }
    }
}
