//! Runs `@while` loops that only compute with numbers without the interpreter.
//!
//! Bootstrap's `divide()`, which does long division, is such a loop. Each time
//! the interpreter reaches one, [`run`] turns it into a short list of
//! [`Op`]s on plain numbers, runs those, and then writes the variables back.
//! Nothing is kept for the next time.
//!
//! **The result must be exactly what the interpreter would produce.** A loop
//! is only accepted if that is certain before any of it runs:
//!
//! - It consists of assignments without flags, `@if` with one branch, `@while`,
//!   `+`, `-`, `*`, `<`, `<=`, `>`, `>=` and `and`. None of these has an
//!   effect other than assigning a variable.
//! - Its variables are numbers in the innermost scope, which isn't the global
//!   one. A variable that exists nowhere yet lives as long as the loop. It must
//!   be assigned directly in the outermost loop, before anything reads it, so
//!   that it always has a value when it is read.
//! - Units never have to be converted, never cause an error, and no variable
//!   changes its unit. This holds for code that never runs too.
//!
//! A source map also needs to know, for each variable, the span of the
//! expression it was last assigned, or of the one that a variable was copied
//! from. The loop keeps track of these spans only if there is a source map.
//!
//! [`run`] gives up on any other loop, and on one that reaches
//! [`MAX_ITERATIONS`]. It has changed nothing by then, so the interpreter can
//! run the loop from the start.
//!
//! `random_programs` compares the output of generated loops with that of the
//! interpreter. `tests` has a list of loops that are accepted and of ones that
//! aren't, and `crates/lib/tests/while.rs` compares both kinds with dart-sass.
//!
//! The [function cache](super::function_cache) has to know every variable a
//! function reads or assigns outside its own scopes, and every effect. There
//! are none to report here: the innermost scope isn't global, so it belongs to
//! the running function if there is one, and the interpreter reports nothing
//! about such a scope either.

use codemap::Span;

use crate::{
    ast::{AstExpr, AstStmt, AstVariableDecl, AstWhile},
    common::{BinaryOp, Identifier},
    unit::Unit,
    value::{Number, SassNumber, Value},
};

use super::Environment;

/// Loops with more operations than this are left to the interpreter. It keeps
/// the search through [`NumericLoop::variables`] short.
const MAX_OPS: usize = 512;
/// How deeply expressions and blocks can nest.
const MAX_DEPTH: usize = 32;
/// Loops that reach this many iterations, those of nested loops included, start
/// over in the interpreter. One that never ends is then up to the interpreter,
/// as it is without this module.
const MAX_ITERATIONS: u32 = 100_000;

/// The index of a number in [`NumericLoop::registers`]. Every variable,
/// literal and intermediate result has a register of its own.
type Register = usize;

/// The index of an operation in [`NumericLoop::ops`].
type Position = usize;

#[derive(Clone, Copy)]
enum Op {
    Copy {
        to: Register,
        from: Register,
    },
    /// Records where the value just copied to the variable `to` comes from:
    /// the same place as that of the variable `from`, if known, or `span`.
    Locate {
        to: Register,
        from: Option<Register>,
        span: Span,
    },
    /// `+`, `-` or `*`.
    Compute {
        to: Register,
        left: Register,
        op: BinaryOp,
        right: Register,
    },
    /// Continues at `otherwise` unless the comparison holds.
    Check {
        left: Register,
        op: BinaryOp,
        right: Register,
        otherwise: Position,
    },
    /// Goes back to the condition of a loop.
    Repeat {
        condition: Position,
    },
}

struct Variable {
    name: Identifier,
    register: Register,
    unit: Unit,
    /// Whether the variable exists outside of the loop.
    outlives_loop: bool,
    assigned: bool,
}

/// Runs `while_stmt` if that is possible without the interpreter, whose scope
/// for the loop must not have been entered yet. Returns whether it did. If not,
/// nothing has changed.
pub(super) fn run(env: &mut Environment, while_stmt: &AstWhile, source_map: bool) -> bool {
    debug_assert!(!env.at_root(), "assigning globals has to be reported");
    #[cfg(test)]
    if test_support::is_off() {
        return false;
    }

    // Finding a variable changes this, and `find_var` relies on it.
    let last_variable_index = env.scopes.last_variable_index.get();
    let mut numeric_loop = NumericLoop {
        env,
        variables: Vec::new(),
        registers: Vec::new(),
        ops: Vec::new(),
        spans: source_map.then(Vec::new),
    };
    let ran = numeric_loop
        .compile_block(&while_stmt.condition, while_stmt.body, true, 0)
        .and_then(|()| numeric_loop.execute())
        .is_some();
    if ran {
        numeric_loop.assign_variables();
        #[cfg(test)]
        test_support::count_loop();
    }
    // The interpreter clears it when it leaves the scope of a loop.
    env.scopes
        .last_variable_index
        .set(if ran { None } else { last_variable_index });
    ran
}

struct NumericLoop<'a> {
    env: &'a mut Environment,
    variables: Vec<Variable>,
    registers: Vec<Number>,
    ops: Vec<Op>,
    /// The span to record for the variable in each register, if known. `None`
    /// without a source map.
    spans: Option<Vec<Option<Span>>>,
}

/// A method that returns `None` leaves the loop to the interpreter.
impl NumericLoop<'_> {
    fn new_register(&mut self, number: Number) -> Register {
        self.registers.push(number);
        if let Some(spans) = &mut self.spans {
            spans.push(None);
        }
        self.registers.len() - 1
    }

    fn emit(&mut self, op: Op) -> Option<()> {
        if self.ops.len() == MAX_OPS {
            return None;
        }
        self.ops.push(op);
        Some(())
    }

    /// The variable `name`. If no scope has it and the loop hasn't assigned it
    /// yet, it is created with the unit `new`, if given.
    fn variable(&mut self, name: Identifier, new: Option<&Unit>) -> Option<&mut Variable> {
        if let Some(index) = self.variables.iter().position(|known| known.name == name) {
            return Some(&mut self.variables[index]);
        }

        // The interpreter finds variables in the same way.
        let scope = self.env.scopes.find_var(name);
        let (number, unit) = match scope {
            Some(index) if index + 1 == self.env.scopes.len() => {
                match &self.env.scopes.innermost_variables().borrow()[&name] {
                    Value::Dimension(SassNumber {
                        num,
                        unit,
                        as_slash: None,
                    }) => (*num, unit.clone()),
                    _ => return None,
                }
            }
            Some(_) => return None,
            // An assignment can also reach a variable of a module that a
            // nested `@import` made available.
            None if self.env.nested_forwarded_modules.is_some() => return None,
            None => (Number::zero(), new?.clone()),
        };
        let register = self.new_register(number);
        if let Some(spans) = &mut self.spans {
            spans[register] = self.env.scopes.get_var_span_entry(name).flatten();
        }
        self.variables.push(Variable {
            name,
            register,
            unit,
            outlives_loop: scope.is_some(),
            assigned: false,
        });
        self.variables.last_mut()
    }

    /// Returns where the value of `expr` will be, and its unit.
    fn compile_expr(&mut self, expr: &AstExpr, depth: usize) -> Option<(Register, Unit)> {
        if depth > MAX_DEPTH {
            return None;
        }
        match expr {
            AstExpr::Paren(inner) => self.compile_expr(inner, depth + 1),
            AstExpr::Number { n, unit } => Some((self.new_register(*n), unit.unit().clone())),
            AstExpr::Variable {
                name,
                namespace: None,
            } => {
                let variable = self.variable(name.node, None)?;
                Some((variable.register, variable.unit.clone()))
            }
            AstExpr::BinaryOp(binop) => {
                let op = binop.op;
                if !matches!(op, BinaryOp::Plus | BinaryOp::Minus | BinaryOp::Mul) {
                    return None;
                }
                let (left, unit) = self.compile_expr(&binop.lhs, depth + 1)?;
                let (right, right_unit) = self.compile_expr(&binop.rhs, depth + 1)?;
                let keeps_unit =
                    right_unit == Unit::None || (op != BinaryOp::Mul && right_unit == unit);
                if !keeps_unit {
                    return None;
                }
                let to = self.new_register(Number::zero());
                self.emit(Op::Compute {
                    to,
                    left,
                    op,
                    right,
                })?;
                Some((to, unit))
            }
            _ => None,
        }
    }

    /// Emits a [`Op::Check`] for every comparison in `condition`, whose
    /// `otherwise` the caller has to fill in.
    fn compile_condition(&mut self, condition: &AstExpr, depth: usize) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let binop = match condition {
            AstExpr::Paren(inner) => return self.compile_condition(inner, depth + 1),
            AstExpr::BinaryOp(binop) => binop,
            _ => return None,
        };
        match binop.op {
            BinaryOp::And => {
                self.compile_condition(&binop.lhs, depth + 1)?;
                self.compile_condition(&binop.rhs, depth + 1)
            }
            op @ (BinaryOp::LessThan
            | BinaryOp::LessThanEqual
            | BinaryOp::GreaterThan
            | BinaryOp::GreaterThanEqual) => {
                let (left, left_unit) = self.compile_expr(&binop.lhs, depth + 1)?;
                let (right, right_unit) = self.compile_expr(&binop.rhs, depth + 1)?;
                if left_unit != right_unit && left_unit != Unit::None && right_unit != Unit::None {
                    return None;
                }
                self.emit(Op::Check {
                    left,
                    op,
                    right,
                    otherwise: 0,
                })
            }
            _ => None,
        }
    }

    /// Compiles `decl`, which has no flags or namespace.
    fn compile_assignment(&mut self, decl: &AstVariableDecl, can_create: bool) -> Option<()> {
        let value = &decl.value;
        let (from, unit) = self.compile_expr(&value.node, 0)?;
        let variable = self.variable(decl.name, can_create.then_some(&unit))?;
        if variable.unit != unit {
            return None;
        }
        variable.assigned = true;
        let to = variable.register;
        self.emit(Op::Copy { to, from })?;
        if self.spans.is_some() {
            // Like `Visitor::provenance_span`.
            self.emit(Op::Locate {
                to,
                from: matches!(value.node, AstExpr::Variable { .. }).then_some(from),
                span: value.span,
            })?;
        }
        Some(())
    }

    /// Compiles an `@if` or, if it `repeats`, a `@while`. The outermost loop
    /// has a `depth` of 0.
    fn compile_block(
        &mut self,
        condition: &AstExpr,
        body: &[AstStmt],
        repeats: bool,
        depth: usize,
    ) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let start = self.ops.len();
        self.compile_condition(condition, 0)?;
        let body_start = self.ops.len();

        for stmt in body {
            match stmt {
                AstStmt::VariableDecl(decl)
                    if decl.namespace.is_none() && !decl.is_guarded && !decl.is_global =>
                {
                    self.compile_assignment(decl, depth == 0)?;
                }
                AstStmt::If(if_stmt) => match (if_stmt.if_clauses, if_stmt.else_clause) {
                    ([clause], None) => {
                        self.compile_block(&clause.condition, clause.body, false, depth + 1)?;
                    }
                    _ => return None,
                },
                AstStmt::While(inner) => {
                    self.compile_block(&inner.condition, inner.body, true, depth + 1)?;
                }
                _ => return None,
            }
        }

        if repeats {
            self.emit(Op::Repeat { condition: start })?;
        }
        let end = self.ops.len();
        for op in &mut self.ops[start..body_start] {
            if let Op::Check { otherwise, .. } = op {
                *otherwise = end;
            }
        }
        Some(())
    }

    /// Runs the loop, or returns `None` if it takes too many iterations.
    ///
    /// All arithmetic and comparisons are those of [`Number`], as in `bin_op`
    /// and [`Value::cmp`].
    fn execute(&mut self) -> Option<()> {
        let registers = &mut *self.registers;
        let mut iterations = 0;
        let mut position = 0;
        while let Some(op) = self.ops.get(position) {
            position += 1;
            match *op {
                Op::Copy { to, from } => registers[to] = registers[from],
                Op::Locate { to, from, span } => {
                    if let Some(spans) = &mut self.spans {
                        spans[to] = from.and_then(|from| spans[from]).or(Some(span));
                    }
                }
                Op::Compute {
                    to,
                    left,
                    op,
                    right,
                } => {
                    let (left, right) = (registers[left], registers[right]);
                    registers[to] = match op {
                        BinaryOp::Plus => left + right,
                        BinaryOp::Minus => left - right,
                        BinaryOp::Mul => left * right,
                        _ => unreachable!("not compiled: {op:?}"),
                    };
                }
                Op::Check {
                    left,
                    op,
                    right,
                    otherwise,
                } => {
                    let (left, right) = (registers[left], registers[right]);
                    let holds = match op {
                        BinaryOp::LessThan => left < right,
                        BinaryOp::LessThanEqual => left <= right,
                        BinaryOp::GreaterThan => left > right,
                        BinaryOp::GreaterThanEqual => left >= right,
                        _ => unreachable!("not compiled: {op:?}"),
                    };
                    if !holds {
                        position = otherwise;
                    }
                }
                Op::Repeat { condition } => {
                    iterations += 1;
                    if iterations == MAX_ITERATIONS {
                        return None;
                    }
                    position = condition;
                }
            }
        }
        Some(())
    }

    fn assign_variables(self) {
        for variable in self.variables {
            if variable.outlives_loop && variable.assigned {
                self.env.scopes.insert_var_last(
                    variable.name,
                    Value::Dimension(SassNumber {
                        num: self.registers[variable.register],
                        unit: variable.unit,
                        as_slash: None,
                    }),
                );
                let span = self
                    .spans
                    .as_ref()
                    .and_then(|spans| spans[variable.register]);
                if let Some(span) = span {
                    self.env.scopes.insert_var_last_span(variable.name, span);
                }
            }
        }
    }
}

/// Lets tests leave every loop to the interpreter, and counts what [`run`] did.
#[cfg(test)]
mod test_support {
    use std::cell::Cell;

    thread_local! {
        static OFF: Cell<bool> = const { Cell::new(false) };
        static LOOPS: Cell<u32> = const { Cell::new(0) };
    }

    pub fn is_off() -> bool {
        OFF.get()
    }

    pub fn count_loop() {
        LOOPS.set(LOOPS.get() + 1);
    }

    /// Runs `compile` and returns how many loops ran without the interpreter.
    pub fn count_loops<T>(compile: impl FnOnce() -> T) -> (T, u32) {
        LOOPS.set(0);
        let result = compile();
        (result, LOOPS.get())
    }

    /// Runs `compile`, during which the interpreter runs every loop.
    pub fn with_interpreter<T>(compile: impl FnOnce() -> T) -> T {
        OFF.set(true);
        let result = compile();
        OFF.set(false);
        result
    }
}

#[cfg(test)]
mod random_programs;

#[cfg(test)]
mod tests {
    use super::test_support::count_loops;
    use crate::Options;

    /// Compiles `input` and returns its CSS, and how many loops ran without
    /// the interpreter.
    fn compile(input: &str) -> (String, u32) {
        let options = Options::default().quiet(true);
        let (css, loops) = count_loops(|| crate::from_string(input, &options));
        (css.unwrap(), loops)
    }

    /// A loop with a part that varies. `$x` ends up as 8 however it runs, but
    /// not if it runs twice.
    fn doubling(condition: &str, statement: &str) -> String {
        format!(
            "$global: 0; $unused: 0;
            .outer {{
                $outer: 0;
                .inner {{
                    $i: 0; $x: 1; $width: 1px; $text: a;
                    @while {condition} {{ $i: $i + 1; $x: $x * 2; {statement} }}
                    x: $x;
                }}
            }}"
        )
    }

    const DOUBLED: &str = ".outer .inner {\n  x: 8;\n}\n";

    #[test]
    fn supported_loops_run_without_the_interpreter() {
        for (condition, statement) in [
            ("$i < 3", ""),
            ("($i <= 2)", ""),
            ("3 > $i", ""),
            ("$i < 3 and (2 >= $i and $width < 9)", ""),
            ("$i < 3", "$width: ($width + 1px) * 2 - 1;"),
            ("$i < 3", "$new: $i; $width: $width + $new;"),
            ("$i < 3", "$new: 0; @if $i > 1 { $new: $new + 1; }"),
            ("$i < 3", "@if $i > 1 { @if $x > 9 { $x: 0; } }"),
            ("$i < 3", "$j: 0; @while $j < $i { $j: $j + 1; }"),
        ] {
            let (css, loops) = compile(&doubling(condition, statement));
            assert_eq!(css, DOUBLED, "{condition} {{ {statement} }}");
            assert_eq!(loops, 1, "{condition} {{ {statement} }}");
        }
    }

    #[test]
    fn other_loops_are_left_to_the_interpreter_unchanged() {
        for (condition, statement) in [
            // Other operators and values
            ("$i < 3 or $i < 2", ""),
            ("$i != 3", ""),
            ("not ($i >= 3)", ""),
            ("$i < 3 and true", ""),
            ("$i < 3", "$i: $i % 10;"),
            ("$i < 3", "$i: +$i;"),
            ("$i < 3", "$i: abs($i);"),
            ("$i < 3", "$new: a;"),
            ("$i < 3", "$new: $text;"),
            // Other statements
            ("$i < 3", "@if $i > 5 { $i: 0; } @else { $width: 0px; }"),
            ("$i < 3", "@if $i > 5 { $i: 0; } @else if $i > 6 { $i: 1; }"),
            ("$i < 3", "@for $j from 1 through 2 { $width: $width * 1; }"),
            ("$i < 3", "@debug $i;"),
            ("$i < 3", "// Nothing\n"),
            ("$i < 3", "@if $i > 5 { y: $i; }"),
            // Variables that aren't in the innermost scope, or that may not
            // have a value
            ("$i < 3", "$new: $global;"),
            ("$i < 3 and $global < 1", ""),
            ("$i < 3", "$unused: 1;"),
            ("$i < 3", "$new: 1 !global;"),
            ("$i < 3", "$i: 1 !default;"),
            ("$i < 3", "$outer: $outer + 1;"),
            ("$i < 3", "@if $i > 1 { $new: 1; }"),
            ("$i < 3", "@if $i > 1 { $width: $width + $new; } $new: 1;"),
            // Units
            ("$i < 3 and $width < 1in", ""),
            ("$i < 3", "$width: $width + 1in;"),
            ("$i < 3", "$new: $i + 1px;"),
            ("$i < 3", "$new: $i * 1px;"),
            ("$i < 3", "$new: $width * $width;"),
            ("$i < 3", "$width: $i;"),
            ("$i < 3", "@if $i > 5 { $width: $width + 1s; }"),
        ] {
            let (css, loops) = compile(&doubling(condition, statement));
            assert_eq!(css, DOUBLED, "{condition} {{ {statement} }}");
            assert_eq!(loops, 0, "{condition} {{ {statement} }}");
        }
    }

    #[test]
    fn loops_that_change_globals_are_left_to_the_interpreter() {
        let at_root = "$i: 0; @while $i < 3 { $i: $i + 1; } a { b: $i; }";
        assert_eq!(compile(at_root), ("a {\n  b: 3;\n}\n".to_owned(), 0));

        let in_block = "$i: 0; @if true { @while $i < 3 { $i: $i + 1; } } a { b: $i; }";
        assert_eq!(compile(in_block), ("a {\n  b: 3;\n}\n".to_owned(), 0));
    }

    #[test]
    fn long_loops_are_left_to_the_interpreter() {
        let count = |to: u32| {
            compile(&format!(
                "a {{ $i: 0; @while $i < {to} {{ $i: $i + 1; }} b: $i; }}"
            ))
        };
        assert_eq!(count(99_999), ("a {\n  b: 99999;\n}\n".to_owned(), 1));
        assert_eq!(count(100_000), ("a {\n  b: 100000;\n}\n".to_owned(), 0));
    }
}
