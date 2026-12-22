use crate::{builtin::builtin_imports::*, evaluate::div, serializer::serialize_number};

pub(crate) fn percentage(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    args.max_args(1)?;
    let num = args
        .get_err(0, "number")?
        .assert_number_with_name("number", args.span)?;
    num.assert_no_units("number", args.span)?;

    Ok(Value::Dimension(SassNumber {
        num: Number(num.num.0 * 100.0),
        unit: Unit::Percent,
        as_slash: None,
    }))
}

pub(crate) fn round(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    args.max_args(1)?;
    let mut number = args
        .get_err(0, "number")?
        .assert_number_with_name("number", args.span())?;

    if !number.num.is_finite() {
        return Err(("Infinity or NaN toInt", args.span()).into());
    }

    number.num = number.num.round();

    Ok(Value::Dimension(number))
}

pub(crate) fn ceil(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    args.max_args(1)?;
    let mut number = args
        .get_err(0, "number")?
        .assert_number_with_name("number", args.span())?;

    if !number.num.is_finite() {
        return Err(("Infinity or NaN toInt", args.span()).into());
    }

    number.num = number.num.ceil();

    Ok(Value::Dimension(number))
}

pub(crate) fn floor(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    args.max_args(1)?;
    let mut number = args
        .get_err(0, "number")?
        .assert_number_with_name("number", args.span())?;

    if !number.num.is_finite() {
        return Err(("Infinity or NaN toInt", args.span()).into());
    }

    number.num = number.num.floor();

    Ok(Value::Dimension(number))
}

fn abs_number(args: &mut ArgumentResult) -> SassResult<SassNumber> {
    if args.named.is_empty() {
        args.max_args(1)?;
    } else {
        args.verify(&[Argument::required("number")])?;
    }
    args.get_err(0, "number")?
        .assert_number_with_name("number", args.span())
}

pub(crate) fn abs(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    let mut num = abs_number(&mut args)?;
    num.num = num.num.abs();

    Ok(Value::Dimension(num))
}

/// Global `abs()` — unlike the other global math functions, this warns
/// `abs-percent` instead of `global-builtin` when the argument has a `%`
/// unit (dart-sass intends to eventually pass percentages through to a CSS
/// `abs()` function rather than resolving them at compile time). Only
/// non-percentage calls fall through to the ordinary global-builtin warning.
/// `math.abs()` (the module form) always uses the plain `abs` above and
/// never warns either way.
fn global_abs(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    let span = args.span();
    let number = abs_number(&mut args)?;

    if number.unit == Unit::Percent {
        let number_text = serialize_number(&number, visitor.options, span)?;
        visitor.emit_deprecation(Deprecation::AbsPercent, span, || {
            Ok(format!(
                "Passing percentage units to the global abs() function is deprecated.\nIn the \
                 future, this will emit a CSS abs() function to be resolved by the \
                 browser.\nTo preserve current behavior: math.abs({number_text})\nTo emit a CSS \
                 abs() now: abs(#{{{number_text}}})\nMore info: \
                 https://sass-lang.com/d/abs-percent"
            ))
        })?;
    } else {
        visitor.emit_deprecation(Deprecation::GlobalBuiltin, span, || {
            Ok(global_builtin_message("math", "abs"))
        })?;
    }

    let mut num = number;
    num.num = num.num.abs();

    Ok(Value::Dimension(num))
}

pub(crate) fn comparable(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    args.max_args(2)?;
    let unit1 = args
        .get_err(0, "number1")?
        .assert_number_with_name("number1", args.span())?
        .unit;

    let unit2 = args
        .get_err(1, "number2")?
        .assert_number_with_name("number2", args.span())?
        .unit;

    Ok(Value::bool(unit1.comparable(&unit2)))
}

#[cfg(feature = "random")]
pub(crate) fn random(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    visitor.env.tracker().effect();
    args.max_args(1)?;
    let limit = args.default_arg(0, "limit", Value::Null);

    if matches!(limit, Value::Null) {
        let mut rng = rand::thread_rng();
        return Ok(Value::Dimension(SassNumber::new_unitless(
            rng.gen_range(0.0..1.0),
        )));
    }

    let limit = limit.assert_number_with_name("limit", args.span())?;

    if limit.unit != Unit::None {
        let span = args.span();
        let unit = limit.unit.clone();
        let limit_text = serialize_number(&limit, visitor.options, span)?;
        visitor.emit_deprecation(Deprecation::FunctionUnits, span, || {
            Ok(format!(
                "math.random() will no longer ignore $limit units ({limit_text}) in a future \
                 release.\n\nRecommendation: math.random(math.div($limit, 1{unit})) * \
                 1{unit}\n\nTo preserve current behavior: math.random(math.div($limit, \
                 1{unit}))\n\nMore info: https://sass-lang.com/d/function-units"
            ))
        })?;
    }

    let limit_int = limit.assert_int_with_name("limit", args.span())?;
    let limit = limit.num;

    if limit.is_one() {
        return Ok(Value::Dimension(SassNumber::new_unitless(1.0)));
    }

    if limit.is_zero() || limit.is_negative() {
        return Err((
            format!("$limit: Must be greater than 0, was {}.", limit.inspect()),
            args.span(),
        )
            .into());
    }

    let mut rng = rand::thread_rng();
    Ok(Value::Dimension(SassNumber::new_unitless(
        rng.gen_range(0..limit_int) + 1,
    )))
}

/// Compares `lhs` to `rhs` the same way `evaluate::cmp` compares two
/// `Value::Dimension`s, without constructing either as a `Value`. Mirrors
/// the ordering (and the exact "Incompatible units" error text/argument
/// order) of `Value::cmp`'s `Dimension` arm, where `lhs` plays the role of
/// `self` and `rhs` plays the role of `other`.
fn cmp_dimension(
    lhs: (&Number, &Unit),
    rhs: (&Number, &Unit),
    span: Span,
) -> SassResult<Option<Ordering>> {
    let (num, unit) = lhs;
    let (num2, unit2) = rhs;

    if !unit.comparable(unit2) {
        return Err((format!("Incompatible units {unit2} and {unit}."), span).into());
    }

    Ok(
        if unit == unit2 || unit == &Unit::None || unit2 == &Unit::None {
            num.partial_cmp(num2)
        } else {
            num.partial_cmp(&num2.convert(unit2, unit))
        },
    )
}

pub(crate) fn min(args: ArgumentResult, _visitor: &mut Visitor) -> SassResult<Value> {
    args.min_args(1)?;
    let span = args.span();
    let mut nums = args
        .get_variadic()?
        .into_iter()
        .map(|val| match val.node {
            Value::Dimension(SassNumber {
                num: number,
                unit,
                as_slash: _,
            }) => Ok((number, unit)),
            v => Err((format!("{} is not a number.", v.inspect(span)?), span).into()),
        })
        .collect::<SassResult<Vec<(Number, Unit)>>>()?
        .into_iter();

    let mut min = match nums.next() {
        Some((n, u)) => (n, u),
        None => unreachable!(),
    };

    for (num, unit) in nums {
        if matches!(
            cmp_dimension((&num, &unit), (&min.0, &min.1), span)?,
            Some(Ordering::Less)
        ) {
            min = (num, unit);
        }
    }
    Ok(Value::Dimension(SassNumber {
        num: (min.0),
        unit: min.1,
        as_slash: None,
    }))
}

pub(crate) fn max(args: ArgumentResult, _visitor: &mut Visitor) -> SassResult<Value> {
    args.min_args(1)?;
    let span = args.span();
    let mut nums = args
        .get_variadic()?
        .into_iter()
        .map(|val| match val.node {
            Value::Dimension(SassNumber {
                num: number,
                unit,
                as_slash: _,
            }) => Ok((number, unit)),
            v => Err((format!("{} is not a number.", v.inspect(span)?), span).into()),
        })
        .collect::<SassResult<Vec<(Number, Unit)>>>()?
        .into_iter();

    let mut max = match nums.next() {
        Some((n, u)) => (n, u),
        None => unreachable!(),
    };

    for (num, unit) in nums {
        if matches!(
            cmp_dimension((&num, &unit), (&max.0, &max.1), span)?,
            Some(Ordering::Greater)
        ) {
            max = (num, unit);
        }
    }
    Ok(Value::Dimension(SassNumber {
        num: (max.0),
        unit: max.1,
        as_slash: None,
    }))
}

pub(crate) fn divide(mut args: ArgumentResult, _: &mut Visitor) -> SassResult<Value> {
    args.max_args(2)?;

    let number1 = args.get_err(0, "number1")?;
    let number2 = args.get_err(1, "number2")?;

    div(number1, number2, args.span())
}

pub(crate) fn declare(f: &mut GlobalFunctionMap) {
    f.insert(
        "percentage",
        Builtin::new(percentage).with_deprecated_global("math", "percentage"),
    );
    f.insert(
        "round",
        Builtin::new(round).with_deprecated_global("math", "round"),
    );
    f.insert(
        "ceil",
        Builtin::new(ceil).with_deprecated_global("math", "ceil"),
    );
    f.insert(
        "floor",
        Builtin::new(floor).with_deprecated_global("math", "floor"),
    );
    // abs warns conditionally (abs-percent vs global-builtin), emitted
    // inline in global_abs above, not generically here.
    f.insert("abs", Builtin::new(global_abs));
    f.insert(
        "min",
        Builtin::new(min).with_deprecated_global("math", "min"),
    );
    f.insert(
        "max",
        Builtin::new(max).with_deprecated_global("math", "max"),
    );
    f.insert(
        "comparable",
        Builtin::new(comparable).with_deprecated_global("math", "compatible"),
    );
    #[cfg(feature = "random")]
    f.insert(
        "random",
        Builtin::new(random).with_deprecated_global("math", "random"),
    );
}
