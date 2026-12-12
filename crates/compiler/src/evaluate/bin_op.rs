use std::cmp::Ordering;

use codemap::Span;

use crate::{
    common::{BinaryOp, QuoteKind},
    error::SassResult,
    unit::Unit,
    value::{SassNumber, Value},
    Options,
};

/// `+` on two numbers. Shared by [`add`] and [`add_ref`] so the owned and
/// borrowed paths cannot drift apart.
fn add_numbers(n1: &SassNumber, n2: &SassNumber, span: Span) -> SassResult<Value> {
    let (unit, unit2) = (&n1.unit, &n2.unit);
    if !unit.comparable(unit2) {
        return Err((format!("Incompatible units {unit2} and {unit}."), span).into());
    }
    let (num, unit) = if unit == unit2 {
        (n1.num + n2.num, unit.clone())
    } else if *unit == Unit::None {
        (n1.num + n2.num, unit2.clone())
    } else if *unit2 == Unit::None {
        (n1.num + n2.num, unit.clone())
    } else {
        (n1.num + n2.num.convert(unit2, unit), unit.clone())
    };
    Ok(Value::Dimension(SassNumber {
        num,
        unit,
        as_slash: None,
    }))
}

/// `-` on two numbers. Shared by [`sub`] and [`sub_ref`].
fn sub_numbers(n1: &SassNumber, n2: &SassNumber, span: Span) -> SassResult<Value> {
    let (unit, unit2) = (&n1.unit, &n2.unit);
    if !unit.comparable(unit2) {
        return Err((format!("Incompatible units {unit2} and {unit}."), span).into());
    }
    let (num, unit) = if unit == unit2 {
        (n1.num - n2.num, unit.clone())
    } else if *unit == Unit::None {
        (n1.num - n2.num, unit2.clone())
    } else if *unit2 == Unit::None {
        (n1.num - n2.num, unit.clone())
    } else {
        (n1.num - n2.num.convert(unit2, unit), unit.clone())
    };
    Ok(Value::Dimension(SassNumber {
        num,
        unit,
        as_slash: None,
    }))
}

/// `*` on two numbers. Shared by [`mul`] and [`mul_ref`].
fn mul_numbers(n1: &SassNumber, n2: &SassNumber) -> Value {
    if n2.unit == Unit::None {
        return Value::Dimension(SassNumber {
            num: n1.num * n2.num,
            unit: n1.unit.clone(),
            as_slash: None,
        });
    }
    Value::Dimension(n1.multiply_units(n1.num.0 * n2.num.0, n2.unit.clone()))
}

/// [`add`] for borrowed operands, such as values still owned by a variable
/// scope. Number arithmetic, the common case, reads the operands in place;
/// anything else copies them and takes the owned path.
pub(crate) fn add_ref(
    left: &Value,
    right: &Value,
    options: &Options,
    span: Span,
) -> SassResult<Value> {
    match (left, right) {
        (Value::Dimension(n1), Value::Dimension(n2)) => add_numbers(n1, n2, span),
        _ => add(left.clone(), right.clone(), options, span),
    }
}

/// [`sub`] for borrowed operands. See [`add_ref`].
pub(crate) fn sub_ref(
    left: &Value,
    right: &Value,
    options: &Options,
    span: Span,
) -> SassResult<Value> {
    match (left, right) {
        (Value::Dimension(n1), Value::Dimension(n2)) => sub_numbers(n1, n2, span),
        _ => sub(left.clone(), right.clone(), options, span),
    }
}

/// [`mul`] for borrowed operands. See [`add_ref`].
pub(crate) fn mul_ref(
    left: &Value,
    right: &Value,
    options: &Options,
    span: Span,
) -> SassResult<Value> {
    match (left, right) {
        (Value::Dimension(n1), Value::Dimension(n2)) => Ok(mul_numbers(n1, n2)),
        _ => mul(left.clone(), right.clone(), options, span),
    }
}

/// Whether [`apply_ref`] evaluates `op`: the operators that only read their
/// operands and always evaluate both. `/` is excluded because it may keep
/// its operands as a slash-separated pair.
pub(crate) fn reads_operands_only(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Equal
            | BinaryOp::NotEqual
            | BinaryOp::GreaterThan
            | BinaryOp::GreaterThanEqual
            | BinaryOp::LessThan
            | BinaryOp::LessThanEqual
            | BinaryOp::Plus
            | BinaryOp::Minus
            | BinaryOp::Mul
    )
}

/// Evaluates `left op right` for an operator accepted by
/// [`reads_operands_only`], without taking ownership of the operands.
pub(crate) fn apply_ref(
    left: &Value,
    op: BinaryOp,
    right: &Value,
    options: &Options,
    span: Span,
) -> SassResult<Value> {
    match op {
        BinaryOp::Equal => Ok(Value::bool(left == right)),
        BinaryOp::NotEqual => Ok(Value::bool(left != right)),
        BinaryOp::GreaterThan
        | BinaryOp::GreaterThanEqual
        | BinaryOp::LessThan
        | BinaryOp::LessThanEqual => cmp(left, right, options, span, op),
        BinaryOp::Plus => add_ref(left, right, options, span),
        BinaryOp::Minus => sub_ref(left, right, options, span),
        BinaryOp::Mul => mul_ref(left, right, options, span),
        _ => unreachable!("apply_ref called with {op:?}"),
    }
}

pub(crate) fn add(left: Value, right: Value, options: &Options, span: Span) -> SassResult<Value> {
    if let (Value::Dimension(n1), Value::Dimension(n2)) = (&left, &right) {
        return add_numbers(n1, n2, span);
    }
    Ok(match left {
        Value::Calculation(..) => match right {
            Value::String(s, quotes) => Value::String(
                format!(
                    "{}{}",
                    left.to_css_string(span, options.is_compressed())?,
                    s
                )
                .into(),
                quotes,
            ),
            _ => {
                return Err((
                    format!(
                        "Undefined operation \"{} + {}\".",
                        left.inspect(span)?,
                        right.inspect(span)?
                    ),
                    span,
                )
                    .into())
            }
        },
        Value::Map(..) | Value::FunctionRef(..) | Value::MixinRef(..) => {
            return Err((
                format!("{} isn't a valid CSS value.", left.inspect(span)?),
                span,
            )
                .into())
        }
        Value::True | Value::False => match right {
            Value::String(s, QuoteKind::Quoted) => Value::String(
                format!(
                    "{}{}",
                    left.to_css_string(span, options.is_compressed())?,
                    s
                )
                .into(),
                QuoteKind::Quoted,
            ),
            _ => Value::String(
                format!(
                    "{}{}",
                    left.to_css_string(span, options.is_compressed())?,
                    right.to_css_string(span, options.is_compressed())?
                )
                .into(),
                QuoteKind::None,
            ),
        },
        Value::Null => match right {
            Value::Null => Value::Null,
            _ => Value::String(
                right.to_css_string(span, options.is_compressed())?.into(),
                QuoteKind::None,
            ),
        },
        Value::Dimension(SassNumber {
            num,
            unit,
            as_slash: _,
        }) => match right {
            Value::Dimension(..) => unreachable!("number + number returns early"),
            Value::String(s, q) => Value::String(
                format!("{}{}{}", num.to_string(options.is_compressed()), unit, s).into(),
                q,
            ),
            Value::Null => Value::String(
                format!("{}{}", num.to_string(options.is_compressed()), unit).into(),
                QuoteKind::None,
            ),
            Value::True | Value::False | Value::List(..) | Value::ArgList(..) => Value::String(
                format!(
                    "{}{}{}",
                    num.to_string(options.is_compressed()),
                    unit,
                    right.to_css_string(span, options.is_compressed())?
                )
                .into(),
                QuoteKind::None,
            ),
            Value::Map(..) | Value::FunctionRef(..) | Value::MixinRef(..) => {
                return Err((
                    format!("{} isn't a valid CSS value.", right.inspect(span)?),
                    span,
                )
                    .into())
            }
            Value::Color(..) | Value::Calculation(..) => {
                return Err((
                    format!(
                        "Undefined operation \"{}{} + {}\".",
                        num.inspect(),
                        unit,
                        right.inspect(span)?
                    ),
                    span,
                )
                    .into())
            }
        },
        c @ Value::Color(..) => match right {
            // todo: we really can't add to any other types?
            Value::String(..) | Value::Null | Value::List(..) => Value::String(
                format!(
                    "{}{}",
                    c.to_css_string(span, options.is_compressed())?,
                    right.to_css_string(span, options.is_compressed())?,
                )
                .into(),
                QuoteKind::None,
            ),
            _ => {
                return Err((
                    format!(
                        "Undefined operation \"{} + {}\".",
                        c.inspect(span)?,
                        right.inspect(span)?
                    ),
                    span,
                )
                    .into())
            }
        },
        Value::String(text, quotes) => match right {
            Value::String(text2, ..) => Value::String(text + &text2, quotes),
            _ => Value::String(
                text + &right.to_css_string(span, options.is_compressed())?,
                quotes,
            ),
        },
        Value::List(..) | Value::ArgList(..) => match right {
            Value::String(s, q) => Value::String(
                format!(
                    "{}{}",
                    left.to_css_string(span, options.is_compressed())?,
                    s
                )
                .into(),
                q,
            ),
            _ => Value::String(
                format!(
                    "{}{}",
                    left.to_css_string(span, options.is_compressed())?,
                    right.to_css_string(span, options.is_compressed())?
                )
                .into(),
                QuoteKind::None,
            ),
        },
    })
}

pub(crate) fn sub(left: Value, right: Value, options: &Options, span: Span) -> SassResult<Value> {
    if let (Value::Dimension(n1), Value::Dimension(n2)) = (&left, &right) {
        return sub_numbers(n1, n2, span);
    }
    Ok(match left {
        Value::Calculation(..) => {
            return Err((
                format!(
                    "Undefined operation \"{} - {}\".",
                    left.inspect(span)?,
                    right.inspect(span)?
                ),
                span,
            )
                .into())
        }
        Value::Null => Value::String(
            format!("-{}", right.to_css_string(span, options.is_compressed())?).into(),
            QuoteKind::None,
        ),
        Value::Dimension(SassNumber {
            num,
            unit,
            as_slash: _,
        }) => match right {
            Value::Dimension(..) => unreachable!("number - number returns early"),
            Value::List(..)
            | Value::String(..)
            | Value::True
            | Value::False
            | Value::ArgList(..) => Value::String(
                format!(
                    "{}{}-{}",
                    num.to_string(options.is_compressed()),
                    unit,
                    right.to_css_string(span, options.is_compressed())?
                )
                .into(),
                QuoteKind::None,
            ),
            Value::Map(..) | Value::FunctionRef(..) | Value::MixinRef(..) => {
                return Err((
                    format!("{} isn't a valid CSS value.", right.inspect(span)?),
                    span,
                )
                    .into())
            }
            Value::Color(..) | Value::Calculation(..) => {
                return Err((
                    format!(
                        "Undefined operation \"{}{} - {}\".",
                        num.inspect(),
                        unit,
                        right.inspect(span)?
                    ),
                    span,
                )
                    .into())
            }
            Value::Null => Value::String(
                format!("{}{}-", num.to_string(options.is_compressed()), unit).into(),
                QuoteKind::None,
            ),
        },
        c @ Value::Color(..) => match right {
            Value::Dimension(SassNumber { .. }) | Value::Color(..) => {
                return Err((
                    format!(
                        "Undefined operation \"{} - {}\".",
                        c.inspect(span)?,
                        right.inspect(span)?
                    ),
                    span,
                )
                    .into())
            }
            _ => Value::String(
                format!(
                    "{}-{}",
                    c.to_css_string(span, options.is_compressed())?,
                    right.to_css_string(span, options.is_compressed())?
                )
                .into(),
                QuoteKind::None,
            ),
        },
        Value::String(..) => Value::String(
            format!(
                "{}-{}",
                left.to_css_string(span, options.is_compressed())?,
                right.to_css_string(span, options.is_compressed())?
            )
            .into(),
            QuoteKind::None,
        ),
        // todo: can be greatly simplified
        _ => match right {
            Value::String(s, q) => Value::String(
                format!(
                    "{}-{}{}{}",
                    left.to_css_string(span, options.is_compressed())?,
                    q,
                    s,
                    q
                )
                .into(),
                QuoteKind::None,
            ),
            Value::Null => Value::String(
                format!("{}-", left.to_css_string(span, options.is_compressed())?).into(),
                QuoteKind::None,
            ),
            _ => Value::String(
                format!(
                    "{}-{}",
                    left.to_css_string(span, options.is_compressed())?,
                    right.to_css_string(span, options.is_compressed())?
                )
                .into(),
                QuoteKind::None,
            ),
        },
    })
}

pub(crate) fn mul(left: Value, right: Value, _: &Options, span: Span) -> SassResult<Value> {
    let message = match (&left, &right) {
        (Value::Dimension(n1), Value::Dimension(n2)) => return Ok(mul_numbers(n1, n2)),
        (Value::Dimension(SassNumber { num, unit, .. }), _) => format!(
            "Undefined operation \"{}{} * {}\".",
            num.inspect(),
            unit,
            right.inspect(span)?
        ),
        _ => format!(
            "Undefined operation \"{} * {}\".",
            left.inspect(span)?,
            right.inspect(span)?
        ),
    };
    Err((message, span).into())
}

pub(crate) fn cmp(
    left: &Value,
    right: &Value,
    _: &Options,
    span: Span,
    op: BinaryOp,
) -> SassResult<Value> {
    let ordering = match left.cmp(right, span, op)? {
        Some(ord) => ord,
        None => return Ok(Value::False),
    };

    Ok(match op {
        BinaryOp::GreaterThan => match ordering {
            Ordering::Greater => Value::True,
            Ordering::Less | Ordering::Equal => Value::False,
        },
        BinaryOp::GreaterThanEqual => match ordering {
            Ordering::Greater | Ordering::Equal => Value::True,
            Ordering::Less => Value::False,
        },
        BinaryOp::LessThan => match ordering {
            Ordering::Less => Value::True,
            Ordering::Greater | Ordering::Equal => Value::False,
        },
        BinaryOp::LessThanEqual => match ordering {
            Ordering::Less | Ordering::Equal => Value::True,
            Ordering::Greater => Value::False,
        },
        _ => unreachable!(),
    })
}

pub(crate) fn single_eq(
    left: &Value,
    right: &Value,
    options: &Options,
    span: Span,
) -> SassResult<Value> {
    Ok(Value::String(
        format!(
            "{}={}",
            left.to_css_string(span, options.is_compressed())?,
            right.to_css_string(span, options.is_compressed())?
        )
        .into(),
        QuoteKind::None,
    ))
}

pub(crate) fn div(left: Value, right: Value, options: &Options, span: Span) -> SassResult<Value> {
    Ok(match (left, right) {
        (Value::Dimension(num1), Value::Dimension(num2)) => {
            if num2.unit == Unit::None {
                return Ok(Value::Dimension(SassNumber {
                    num: num1.num / num2.num,
                    unit: num1.unit,
                    as_slash: None,
                }));
            }

            let n = SassNumber {
                num: num1.num,
                unit: num1.unit,
                as_slash: None,
            } / SassNumber {
                num: num2.num,
                unit: num2.unit,
                as_slash: None,
            };

            Value::Dimension(n)
        }
        (
            left @ Value::Color(..),
            right @ (Value::Dimension(SassNumber { .. }) | Value::Color(..)),
        ) => {
            return Err((
                format!(
                    "Undefined operation \"{} / {}\".",
                    left.inspect(span)?,
                    right.inspect(span)?
                ),
                span,
            )
                .into())
        }
        (left, right) => Value::String(
            format!(
                "{}/{}",
                left.to_css_string(span, options.is_compressed())?,
                right.to_css_string(span, options.is_compressed())?
            )
            .into(),
            QuoteKind::None,
        ),
    })
}

pub(crate) fn rem(left: Value, right: Value, _: &Options, span: Span) -> SassResult<Value> {
    Ok(match (left, right) {
        (Value::Dimension(num1), Value::Dimension(num2)) => {
            if !num1.unit.comparable(&num2.unit) {
                return Err((
                    format!("Incompatible units {} and {}.", num1.unit, num2.unit),
                    span,
                )
                    .into());
            }

            let new_num = num1.num % num2.num.convert(&num2.unit, &num1.unit);
            let new_unit = if num1.unit == num2.unit {
                num1.unit
            } else if num1.unit == Unit::None {
                num2.unit
            } else {
                num1.unit
            };
            Value::Dimension(SassNumber {
                num: new_num,
                unit: new_unit,
                as_slash: None,
            })
        }
        (left, right) => {
            return Err((
                format!(
                    "Undefined operation \"{} % {}\".",
                    left.inspect(span)?,
                    right.inspect(span)?
                ),
                span,
            )
                .into())
        }
    })
}
