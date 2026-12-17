use crate::{
    builtin::{builtin_imports::*, color::angle_value},
    color::{space::ColorSpace, ColorFormat},
    serializer::inspect_number,
    utils::to_sentence,
};

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
enum UpdateComponents {
    Change,
    Adjust,
    Scale,
}

/// Parse a channel value for a modern color space.
/// Returns the adjustment value in channel units.
fn parse_modern_channel(
    val: Value,
    name: &str,
    is_polar: bool,
    percentage_ref: Option<f64>,
    update: UpdateComponents,
    span: Span,
) -> SassResult<Option<f64>> {
    // Handle `none` keyword for change
    if update == UpdateComponents::Change {
        if let Value::String(s, QuoteKind::None) = &val {
            if s == "none" {
                // Signal to set channel to None (missing)
                return Ok(None);
            }
        }
    }

    let num = val.assert_number_with_name(name, span)?;

    if update == UpdateComponents::Scale {
        // Scale requires percentage
        num.assert_unit(&Unit::Percent, name, span)?;
        num.assert_bounds(name, -100.0, 100.0, span)?;
        return Ok(Some(num.num.0 / 100.0));
    }

    if is_polar {
        // Hue channels accept deg, grad, rad, turn, or no unit
        // But NOT percentages
        if num.unit == Unit::Percent {
            return Err((
                format!(
                    "${}: Expected {} to have an angle unit (deg, grad, rad, turn).",
                    name,
                    num.num.inspect()
                ),
                span,
            )
                .into());
        }
        // Convert angle units to degrees
        let degrees = if num.unit == Unit::None || num.unit == Unit::Deg {
            num.num.0
        } else if num.unit == Unit::Grad {
            num.num.0 * 0.9
        } else if num.unit == Unit::Rad {
            num.num.0 * 180.0 / std::f64::consts::PI
        } else if num.unit == Unit::Turn {
            num.num.0 * 360.0
        } else {
            return Err((
                format!(
                    "${}: Expected {} to have an angle unit (deg, grad, rad, turn).",
                    name,
                    num.num.inspect()
                ),
                span,
            )
                .into());
        };
        Ok(Some(degrees))
    } else {
        // Non-polar channels accept unitless or percentage
        if num.unit == Unit::Percent {
            if let Some(pref) = percentage_ref {
                Ok(Some((num.num.0 / 100.0) * pref))
            } else {
                Err((
                    format!(
                        "${}: Expected {} to have no units or \"%\".",
                        name,
                        num.num.inspect()
                    ),
                    span,
                )
                    .into())
            }
        } else if num.unit == Unit::None {
            Ok(Some(num.num.0))
        } else {
            Err((
                format!(
                    "${}: Expected {} to have unit \"%\" or no units.",
                    name,
                    num.num.inspect()
                ),
                span,
            )
                .into())
        }
    }
}

/// Extracts and validates the `$alpha` argument for `color.change()`.
/// Transcribes dart-sass's unified `_changeColor` alpha handling (the same
/// code path is used for both legacy and modern color spaces): unitless and
/// `%` are both accepted without warning (`%` is scaled to 0-1, bounds
/// 0-100); any other unit is deprecated (`function-units`, via
/// `function_unit_other_than_message`) but the raw numeric value is still
/// used (bounds 0-1), matching dart's `alphaArg.valueInRange(0, 1, "alpha")`.
fn check_change_alpha(value: Value, span: Span, visitor: &mut Visitor) -> SassResult<Number> {
    let num = value.assert_number_with_name("alpha", span)?;
    if num.unit == Unit::Percent {
        num.assert_bounds("alpha", 0.0, 100.0, span)?;
        Ok(num.num / Number(100.0))
    } else {
        if num.unit != Unit::None {
            let value_display = inspect_number(&num, visitor.options, span)?;
            let unit = num.unit.clone();
            visitor.emit_deprecation(Deprecation::FunctionUnits, span, || {
                Ok(function_unit_other_than_message(
                    "alpha",
                    "%",
                    &value_display,
                    &unit,
                ))
            })?;
        }
        num.assert_bounds_with_unit("alpha", 0.0, 1.0, &num.unit, span)?;
        Ok(num.num)
    }
}

/// Emits the `function-units` deprecation for `color.adjust()`'s `$alpha`
/// argument when it carries ANY unit (including `%`, unlike `change()`'s
/// `$alpha`). Transcribes dart-sass's `_adjustChannel` alpha-unit check,
/// which applies uniformly to legacy and modern color spaces — the raw
/// numeric value is used either way (never scaled), matching
/// `adjustmentArg = SassNumber(adjustmentArg.value)`.
fn check_adjust_alpha(num: &SassNumber, span: Span, visitor: &mut Visitor) -> SassResult<()> {
    if num.unit != Unit::None {
        let unit = num.unit.clone();
        visitor.emit_deprecation(Deprecation::FunctionUnits, span, || {
            Ok(function_units_message("alpha", &unit))
        })?;
    }
    Ok(())
}

fn unknown_channel(name: &Identifier, space: ColorSpace) -> String {
    format!(
        "${name}: Color space {} doesn't have a channel with this name.",
        space.name()
    )
}

/// Handle adjust/scale/change for a modern (non-legacy) working space.
fn update_modern(
    color: &Rc<Color>,
    args: &mut ArgumentResult,
    working_space: ColorSpace,
    convert_back: bool,
    update: UpdateComponents,
    span: Span,
    visitor: &mut Visitor,
) -> SassResult<Value> {
    let channel_defs = working_space.channels();

    // Convert color to working space.
    // When convert_back is true ($space was explicit), use powerless_missing
    // to match dart-sass's legacyMissing: true behavior.
    let color_in_space = if color.color_space() != working_space {
        if convert_back {
            color.to_space_powerless_missing(working_space)
        } else {
            color.to_space(working_space)
        }
    } else {
        color.as_ref().clone()
    };

    // Extract channel arguments for the working space
    // Each entry is Some(Some(value)) for a real value, Some(None) for `none`, or None for not provided
    let mut channel_adjustments: [Option<Option<f64>>; 3] = [None, None, None];

    for i in 0..3 {
        if let Some(v) = args.get(usize::MAX, channel_defs[i].name) {
            // Scale doesn't work on hue channels
            if update == UpdateComponents::Scale && channel_defs[i].is_polar {
                return Err(("$hue: Cannot scale a polar channel (hue).".to_owned(), span).into());
            }

            let result = parse_modern_channel(
                v.node,
                channel_defs[i].name,
                channel_defs[i].is_polar,
                channel_defs[i].percentage_ref,
                update,
                span,
            )?;

            match result {
                Some(val) => channel_adjustments[i] = Some(Some(val)),
                None => channel_adjustments[i] = Some(None), // `none` keyword
            }
        }
    }

    // Extract alpha.
    // None = not provided, Some(None) = `none` keyword (only valid for Change,
    // mirroring channel_adjustments' convention above), Some(Some(val)) = numeric.
    let alpha_adjustment: Option<Option<f64>> = if let Some(v) = args.get(usize::MAX, "alpha") {
        match update {
            UpdateComponents::Scale => {
                let num = v.node.assert_number_with_name("alpha", span)?;
                num.assert_unit(&Unit::Percent, "alpha", span)?;
                num.assert_bounds("alpha", -100.0, 100.0, span)?;
                Some(Some(num.num.0 / 100.0))
            }
            UpdateComponents::Change => {
                if let Value::String(s, QuoteKind::None) = &v.node {
                    if s == "none" {
                        Some(None)
                    } else {
                        Some(Some(check_change_alpha(v.node, span, visitor)?.0))
                    }
                } else {
                    Some(Some(check_change_alpha(v.node, span, visitor)?.0))
                }
            }
            UpdateComponents::Adjust => {
                let num = v.node.assert_number_with_name("alpha", span)?;
                check_adjust_alpha(&num, span, visitor)?;
                Some(Some(num.num.0))
            }
        }
    } else {
        None
    };

    if let Some(name) = args.named.keys().next() {
        return Err((unknown_channel(name, working_space), span).into());
    }

    // Check for missing/powerless channels being modified.
    // dart-sass's `_changeColor` never raises this for any channel — it replaces
    // the value directly via `_channelForChange` with no `_missingChannelError`
    // guard. Only `adjust()`/`scale()` guard on a missing channel (via
    // `_adjustChannel`/`_scaleChannel`), so Change is exempted here.
    let display_color = color_in_space.with_powerless_as_missing();
    for i in 0..3 {
        if update != UpdateComponents::Change
            && matches!(channel_adjustments[i], Some(Some(_)))
            && (color_in_space.has_missing_channel(i) || color_in_space.is_channel_powerless(i))
        {
            return Err((
                format!(
                    "${}: Because the CSS working group is still deciding on the best behavior, Sass doesn't currently support modifying missing channels (color: {}).",
                    channel_defs[i].name,
                    Value::Color(Rc::new(display_color)).inspect(span)?
                ),
                span,
            )
                .into());
        }
    }

    // Check for missing alpha being modified.
    // dart-sass's `_changeColor` never raises this for alpha — it replaces the
    // value directly via `_isNone`/`valueInRange` with no `_missingChannelError`
    // guard. Only `adjust()`/`scale()` guard on a missing alpha (via
    // `_adjustChannel`/`_scaleChannel`), so Change is exempted here.
    if update != UpdateComponents::Change
        && alpha_adjustment.is_some()
        && color_in_space.has_missing_alpha()
    {
        return Err((
            format!(
                "$alpha: Because the CSS working group is still deciding on the best behavior, Sass doesn't currently support modifying missing channels (color: {}).",
                Value::Color(Rc::new(display_color)).inspect(span)?
            ),
            span,
        )
            .into());
    }

    // Apply modifications to channels
    let mut new_channels = color_in_space.raw_channels();

    for i in 0..3 {
        if let Some(adj) = channel_adjustments[i] {
            match adj {
                None => {
                    // `none` keyword - set channel to missing
                    new_channels[i] = None;
                }
                Some(adj_val) => {
                    let current = new_channels[i].unwrap_or(0.0);
                    let new_val = match update {
                        UpdateComponents::Change => adj_val,
                        UpdateComponents::Adjust => {
                            let val = current + adj_val;
                            // dart-sass clamps lightness in perceptual spaces for adjust()
                            if working_space.is_perceptual() && !channel_defs[i].is_polar && i == 0
                            {
                                val.clamp(channel_defs[i].min, channel_defs[i].max)
                            } else {
                                val
                            }
                        }
                        UpdateComponents::Scale => {
                            let max = channel_defs[i].max;
                            let min = channel_defs[i].min;
                            current
                                + if adj_val > 0.0 {
                                    (max - current).max(0.0) * adj_val
                                } else {
                                    (current - min).max(0.0) * adj_val
                                }
                        }
                    };
                    new_channels[i] = Some(new_val);
                }
            }
        }
    }

    // Normalize negative chroma and hue to [0, 360)
    // This applies to LCH/OKLch spaces after change/adjust
    if let Some(hue_idx) = working_space.hue_channel_index() {
        // Chroma channel: Adjust clamps to 0; Change reflects (negate + rotate hue 180°)
        if working_space.is_perceptual() {
            let chroma_idx = 1; // Chroma is always channel 1 in LCH/OKLch
            if let Some(Some(chroma)) = new_channels.get(chroma_idx) {
                if *chroma < 0.0 && chroma.is_finite() {
                    if update == UpdateComponents::Adjust {
                        new_channels[chroma_idx] = Some(0.0);
                    } else {
                        // Change: chroma reflection
                        new_channels[chroma_idx] = Some(-chroma);
                        if let Some(hue) = new_channels[hue_idx] {
                            new_channels[hue_idx] = Some((hue + 180.0).rem_euclid(360.0));
                        }
                    }
                }
            }
        }

        // Normalize hue to [0, 360)
        if let Some(Some(hue)) = new_channels.get(hue_idx) {
            if hue.is_finite() {
                new_channels[hue_idx] = Some(hue.rem_euclid(360.0));
            }
        }
    }

    // Apply alpha modification
    let new_alpha = match alpha_adjustment {
        Some(None) => None, // `none` keyword - set alpha to missing
        Some(Some(adj)) => {
            let current = color_in_space.alpha().0;
            Some(match update {
                UpdateComponents::Change => adj.clamp(0.0, 1.0),
                UpdateComponents::Adjust => (current + adj).clamp(0.0, 1.0),
                UpdateComponents::Scale => {
                    let val = current
                        + if adj > 0.0 {
                            (1.0 - current) * adj
                        } else {
                            current * adj
                        };
                    val.clamp(0.0, 1.0)
                }
            })
        }
        // dart-sass's `_changeColor` reads the untouched alpha via `color.alpha`,
        // which defaults a missing alpha to 0 (`alphaOrNull ?? 0`) — unlike
        // `_adjustChannel`/`_scaleChannel`, which read `color.alphaOrNull` and so
        // preserve a missing alpha. Replicate that asymmetry: only Change
        // coerces an untouched-but-missing alpha to 0.
        None => {
            if update == UpdateComponents::Change {
                color_in_space.raw_alpha().or(Some(0.0))
            } else {
                color_in_space.raw_alpha()
            }
        }
    };

    let result = Color::for_space(working_space, new_channels, new_alpha, ColorFormat::Infer);

    // Convert back to original space if $space was explicit
    let final_color = if convert_back && color.color_space() != working_space {
        result.to_space(color.color_space())
    } else {
        result
    };

    Ok(Value::Color(Rc::new(final_color)))
}

fn update_components(
    mut args: ArgumentResult,
    visitor: &mut Visitor,
    update: UpdateComponents,
) -> SassResult<Value> {
    let span = args.span();
    let color = args
        .get_err(0, "color")?
        .assert_color_with_name("color", args.span())?;

    // todo: what if color is also passed by name
    if args.positional.len() > 1 {
        return Err((
            "Only one positional argument is allowed. All other arguments must be passed by name.",
            span,
        )
            .into());
    }

    // Check for $space parameter
    let space_arg = args.get(usize::MAX, "space");

    // Determine if we should use the modern path
    if let Some(space_val) = space_arg {
        // Explicit $space parameter
        let space_str = match &space_val.node {
            Value::String(s, QuoteKind::Quoted) => {
                return Err((
                    format!("$space: Expected {s} to be an unquoted string."),
                    span,
                )
                    .into());
            }
            Value::String(s, QuoteKind::None) => s.clone(),
            // Explicit `$space: null` is intentionally NOT treated as omitted here:
            // dart-sass 1.97.3 also errors on it (verified against `npx sass@1.97.3`),
            // unlike `parse_space_arg` in `color::mod`, which some other color
            // functions use and where explicit null IS equivalent to omitted.
            v => {
                return Err((
                    format!("$space: {} is not a string.", v.inspect(span)?),
                    span,
                )
                    .into())
            }
        };

        let working_space = ColorSpace::from_name(&space_str).ok_or_else(|| {
            (
                format!("$space: Unknown color space \"{space_str}\"."),
                span,
            )
        })?;

        return update_modern(
            &color,
            &mut args,
            working_space,
            true,
            update,
            span,
            visitor,
        );
    }

    // No $space parameter - check if color is in a modern space
    if !color.color_space().is_legacy() {
        return update_modern(
            &color,
            &mut args,
            color.color_space(),
            false,
            update,
            span,
            visitor,
        );
    }

    // Legacy path: existing behavior for RGB/HSL/HWB colors

    // For change, `none` sets a channel to missing. Use Option<Option<Number>>:
    // None = not provided, Some(None) = `none`, Some(Some(val)) = numeric value
    type ChannelArg = Option<Option<Number>>;

    let check_num = |num: Spanned<Value>,
                     name: &str,
                     assert_percent: bool,
                     check_percent: bool,
                     visitor: &mut Visitor|
     -> SassResult<Number> {
        let span = num.span;
        let mut num = num.node.assert_number_with_name(name, span)?;

        if update == UpdateComponents::Scale {
            // Scale always requires percentage and bounds checking
            num.assert_unit(&Unit::Percent, name, span)?;
            num.assert_bounds(name, -100.0, 100.0, span)?;
            // Scale's formula needs a pure fraction of the remaining range,
            // regardless of the channel's native storage scale.
            num.num /= Number(100.0);
        } else if assert_percent {
            // HWB whiteness/blackness require % unit
            num.assert_unit(&Unit::Percent, name, span)?;
        } else if check_percent && num.unit != Unit::Percent {
            // dart-sass's `_checkPercent`: HSL saturation/lightness for change()/
            // adjust() warn (rather than error) on a non-% unit, matching the
            // legacy behavior where these channels are stored unitless 0-100.
            let value_display = inspect_number(&num, visitor.options, span)?;
            let unit = num.unit.clone();
            visitor.emit_deprecation(Deprecation::FunctionUnits, span, || {
                Ok(function_percent_message(name, &value_display, &unit))
            })?;
        }
        // For Change and Adjust, no bounds checking — out-of-range values are allowed.
        // Saturation/lightness/whiteness/blackness are stored 0-100 (like dart-sass),
        // so no rescaling is needed here.

        Ok(num.num)
    };

    let get_arg = |args: &mut ArgumentResult,
                   name: &str,
                   assert_percent: bool,
                   check_percent: bool,
                   visitor: &mut Visitor|
     -> SassResult<ChannelArg> {
        Ok(match args.get(usize::MAX, name) {
            Some(v) => {
                // Check for `none` keyword (only valid for Change)
                if update == UpdateComponents::Change {
                    if let Value::String(s, QuoteKind::None) = &v.node {
                        if s == "none" {
                            return Ok(Some(None)); // Set to missing
                        }
                    }
                }
                Some(Some(check_num(
                    v,
                    name,
                    assert_percent,
                    check_percent,
                    visitor,
                )?))
            }
            None => None,
        })
    };

    let red = get_arg(&mut args, "red", false, false, visitor)?;
    let green = get_arg(&mut args, "green", false, false, visitor)?;
    let blue = get_arg(&mut args, "blue", false, false, visitor)?;

    // Alpha has bounds checking even for change/adjust (unlike channels)
    // Also supports `none` for Change
    let alpha: ChannelArg = if let Some(v) = args.get(usize::MAX, "alpha") {
        // Check for `none` keyword — set alpha to missing
        if update == UpdateComponents::Change {
            if let Value::String(s, QuoteKind::None) = &v.node {
                if s == "none" {
                    Some(None)
                } else {
                    Some(Some(check_change_alpha(v.node, span, visitor)?))
                }
            } else {
                Some(Some(check_change_alpha(v.node, span, visitor)?))
            }
        } else {
            let num = v.node.assert_number_with_name("alpha", span)?;
            if update == UpdateComponents::Scale {
                num.assert_unit(&Unit::Percent, "alpha", span)?;
                num.assert_bounds("alpha", -100.0, 100.0, span)?;
                Some(Some(num.num / Number(100.0)))
            } else {
                // Adjust: no bounds check on the argument itself; the result is
                // clamped.
                check_adjust_alpha(&num, span, visitor)?;
                Some(Some(num.num))
            }
        }
    } else {
        None
    };

    let hue: ChannelArg = if update == UpdateComponents::Scale {
        None
    } else if let Some(v) = args.get(usize::MAX, "hue") {
        // Check for `none` keyword
        if update == UpdateComponents::Change {
            if let Value::String(s, QuoteKind::None) = &v.node {
                if s == "none" {
                    Some(None)
                } else {
                    Some(Some(angle_value(v.node, "hue", v.span, visitor)?))
                }
            } else {
                Some(Some(angle_value(v.node, "hue", v.span, visitor)?))
            }
        } else {
            Some(Some(angle_value(v.node, "hue", v.span, visitor)?))
        }
    } else {
        None
    };

    let saturation = get_arg(&mut args, "saturation", false, true, visitor)?;
    let lightness = get_arg(&mut args, "lightness", false, true, visitor)?;
    let whiteness = get_arg(&mut args, "whiteness", true, true, visitor)?;
    let blackness = get_arg(&mut args, "blackness", true, true, visitor)?;

    let has_rgb = red.is_some() || green.is_some() || blue.is_some();
    let has_sl = saturation.is_some() || lightness.is_some();
    let has_wb = whiteness.is_some() || blackness.is_some();

    if let Some(name) = args.named.keys().next() {
        // Legacy scale also leaves non-scalable channels (such as hue)
        // unconsumed. Keep its existing diagnostic separate.
        if update != UpdateComponents::Scale {
            let space = if has_rgb {
                ColorSpace::Rgb
            } else if has_wb {
                ColorSpace::Hwb
            } else if has_sl || hue.is_some() {
                ColorSpace::Hsl
            } else {
                color.color_space()
            };
            return Err((unknown_channel(name, space), span).into());
        }

        let argument_word = if args.named.len() == 1 {
            "argument"
        } else {
            "arguments"
        };

        let argument_names = to_sentence(
            args.named.keys().map(|key| format!("${key}")).collect(),
            "or",
        );

        return Err((format!("No {argument_word} named {argument_names}."), span).into());
    }

    if has_rgb && (has_sl || has_wb || hue.is_some()) {
        let param_type = if has_wb { "HWB" } else { "HSL" };
        return Err((
            format!("RGB parameters may not be passed along with {param_type} parameters."),
            span,
        )
            .into());
    }

    if has_sl && has_wb {
        return Err((
            "HSL parameters may not be passed along with HWB parameters.",
            span,
        )
            .into());
    }

    // Apply an update operation to a channel value.
    // ChannelArg: None=not provided, Some(None)=set to missing, Some(Some(val))=numeric
    // current: Option<f64> — None means the channel is missing (none)
    fn apply_update(
        current: Option<f64>,
        param: &ChannelArg,
        max: f64,
        update: UpdateComponents,
    ) -> Option<f64> {
        match param {
            None => current,    // Not provided, preserve current (including None/missing)
            Some(None) => None, // `none` keyword, set to missing
            Some(Some(p)) => {
                let cur = current.unwrap_or(0.0);
                let val = match update {
                    UpdateComponents::Change => p.0,
                    UpdateComponents::Adjust => p.0 + cur,
                    UpdateComponents::Scale => {
                        cur + if p.0 > 0.0 {
                            (max - cur) * p.0
                        } else {
                            cur * p.0
                        }
                    }
                };
                Some(val)
            }
        }
    }

    // Check for explicitly missing channels in legacy paths (powerless check only in $space/modern path).
    // dart-sass's `_changeColor` never raises this for any channel or alpha — it
    // replaces the value directly via `_channelForChange`/`_isNone` with no
    // `_missingChannelError` guard. Only `adjust()`/`scale()` guard on a missing
    // channel (via `_adjustChannel`/`_scaleChannel`), so Change is exempted here.
    if update != UpdateComponents::Change {
        let check_missing_channel = |color_in_space: &Color,
                                     channel_idx: usize,
                                     channel_name: &str,
                                     span: Span|
         -> SassResult<()> {
            if color_in_space.has_missing_channel(channel_idx) {
                return Err((
                    format!(
                        "${}: Because the CSS working group is still deciding on the best behavior, Sass doesn't currently support modifying missing channels (color: {}).",
                        channel_name,
                        Value::Color(Rc::new(color_in_space.clone())).inspect(span)?
                    ),
                    span,
                )
                    .into());
            }
            Ok(())
        };

        if has_rgb {
            let in_rgb = color.to_space(ColorSpace::Rgb);
            if red.is_some() && !matches!(red, Some(None)) {
                check_missing_channel(&in_rgb, 0, "red", span)?;
            }
            if green.is_some() && !matches!(green, Some(None)) {
                check_missing_channel(&in_rgb, 1, "green", span)?;
            }
            if blue.is_some() && !matches!(blue, Some(None)) {
                check_missing_channel(&in_rgb, 2, "blue", span)?;
            }
        } else if has_wb {
            let in_hwb = color.to_space(ColorSpace::Hwb);
            if hue.is_some() && !matches!(hue, Some(None)) {
                check_missing_channel(&in_hwb, 0, "hue", span)?;
            }
            if whiteness.is_some() && !matches!(whiteness, Some(None)) {
                check_missing_channel(&in_hwb, 1, "whiteness", span)?;
            }
            if blackness.is_some() && !matches!(blackness, Some(None)) {
                check_missing_channel(&in_hwb, 2, "blackness", span)?;
            }
        } else if hue.is_some() || has_sl {
            let in_hsl = color.to_space(ColorSpace::Hsl);
            if hue.is_some() && !matches!(hue, Some(None)) {
                check_missing_channel(&in_hsl, 0, "hue", span)?;
            }
            if saturation.is_some() && !matches!(saturation, Some(None)) {
                check_missing_channel(&in_hsl, 1, "saturation", span)?;
            }
            if lightness.is_some() && !matches!(lightness, Some(None)) {
                check_missing_channel(&in_hsl, 2, "lightness", span)?;
            }
        }

        // Check for missing alpha being modified
        if alpha.is_some() && !matches!(alpha, Some(None)) && color.has_missing_alpha() {
            return Err((
                format!(
                    "$alpha: Because the CSS working group is still deciding on the best behavior, Sass doesn't currently support modifying missing channels (color: {}).",
                    Value::Color(color.clone()).inspect(span)?
                ),
                span,
            )
                .into());
        }
    }

    let original_space = color.color_space();
    // dart-sass's `_changeColor` reads the untouched alpha via `color.alpha`,
    // which defaults a missing alpha to 0 (`alphaOrNull ?? 0`) — unlike
    // `_adjustChannel`/`_scaleChannel`, which read `color.alphaOrNull` and so
    // preserve a missing alpha. Replicate that asymmetry: only Change coerces
    // an untouched-but-missing alpha to 0.
    let alpha_current = if update == UpdateComponents::Change {
        color.raw_alpha().or(Some(0.0))
    } else {
        color.raw_alpha()
    };
    let color = if has_rgb {
        let clamp_rgb = update == UpdateComponents::Adjust;
        let in_rgb = color.to_space(ColorSpace::Rgb);
        let rgb_ch = in_rgb.raw_channels();
        let new_r = apply_update(rgb_ch[0], &red, 255.0, update).map(|v| {
            if clamp_rgb {
                v.clamp(0.0, 255.0)
            } else {
                v
            }
        });
        let new_g = apply_update(rgb_ch[1], &green, 255.0, update).map(|v| {
            if clamp_rgb {
                v.clamp(0.0, 255.0)
            } else {
                v
            }
        });
        let new_b = apply_update(rgb_ch[2], &blue, 255.0, update).map(|v| {
            if clamp_rgb {
                v.clamp(0.0, 255.0)
            } else {
                v
            }
        });
        let new_a = apply_update(alpha_current, &alpha, 1.0, update).map(|v| v.clamp(0.0, 1.0));
        Rc::new(Color::for_space(
            ColorSpace::Rgb,
            [new_r, new_g, new_b],
            new_a,
            ColorFormat::Infer,
        ))
    } else if has_wb {
        // When the color is already in HWB space, use raw channel values to avoid
        // precision loss from HWB→RGB→whiteness/blackness roundtrip conversion.
        let (raw_hue, raw_w, raw_b) = if color.color_space() == ColorSpace::Hwb {
            let ch = color.raw_channels();
            (ch[0], ch[1], ch[2])
        } else {
            (
                Some(color.hue().0),
                Some(color.whiteness().0),
                Some(color.blackness().0),
            )
        };
        let new_hue = match &hue {
            None => raw_hue,
            Some(None) => None, // none keyword
            Some(Some(h)) => {
                if update == UpdateComponents::Change {
                    Some(h.0)
                } else {
                    Some(raw_hue.unwrap_or(0.0) + h.0)
                }
            }
        };
        let new_w = apply_update(raw_w, &whiteness, 100.0, update);
        let new_b = apply_update(raw_b, &blackness, 100.0, update);
        let new_alpha = apply_update(alpha_current, &alpha, 1.0, update).map(|v| v.clamp(0.0, 1.0));
        // Use Color::for_space to avoid from_hwb's normalization of out-of-range values
        let mut result = Color::for_space(
            ColorSpace::Hwb,
            [new_hue, new_w, new_b],
            new_alpha,
            ColorFormat::Infer,
        );
        // If original color was in a different space, convert back
        if original_space != ColorSpace::Hwb {
            result = result.to_space(original_space);
        }
        Rc::new(result)
    } else if hue.is_some() || has_sl {
        let in_hsl = color.to_space(ColorSpace::Hsl);
        let hsl_ch = in_hsl.raw_channels();
        let new_hue = match &hue {
            None => hsl_ch[0],
            Some(None) => None,
            Some(Some(h)) => {
                if update == UpdateComponents::Change {
                    Some(h.0)
                } else {
                    Some(hsl_ch[0].unwrap_or(0.0) + h.0)
                }
            }
        };
        let mut new_sat = apply_update(hsl_ch[1], &saturation, 100.0, update);
        let mut new_hue = new_hue;
        // For Adjust, clamp saturation to ≥0. For Change, reflect (negate + rotate hue 180°).
        if let Some(s) = new_sat {
            if s < 0.0 && s.is_finite() {
                if update == UpdateComponents::Adjust {
                    new_sat = Some(0.0);
                } else {
                    new_sat = Some(-s);
                    if let Some(h) = new_hue {
                        new_hue = Some((h + 180.0).rem_euclid(360.0));
                    }
                }
            }
        }
        let new_light = apply_update(hsl_ch[2], &lightness, 100.0, update);
        let new_alpha = apply_update(alpha_current, &alpha, 1.0, update).map(|v| v.clamp(0.0, 1.0));
        // Use Color::for_space to avoid from_hsla's clamping of out-of-range values
        let mut result = Color::for_space(
            ColorSpace::Hsl,
            [new_hue, new_sat, new_light],
            new_alpha,
            ColorFormat::Infer,
        );
        if original_space != ColorSpace::Hsl {
            result = result.to_space(original_space);
        } else {
            // `original_format` can be `Infer` here when the input literal had a
            // missing channel (e.g. `hsl(none 50% 50%)` goes through the CSS
            // Color 4 constructor, not `from_hsla_fn`, so it never gets tagged
            // `ColorFormat::Hsl`). Now that Change no longer errors on a missing
            // channel, that Infer tag would fall through to
            // `write_rgb_fractional` once the channel is filled in. Match
            // `Color::to_space`'s own rule instead: any legacy-Hsl-space result
            // always serializes as `hsl()`.
            result.format = ColorFormat::Hsl;
        }
        Rc::new(result)
    } else if alpha.is_some() {
        let new_alpha = apply_update(alpha_current, &alpha, 1.0, update).map(|v| v.clamp(0.0, 1.0));
        // Unlike `Color::with_alpha` (used by legacy global functions, which
        // always operate in RGB space), changing alpha through
        // `color.change`/`color.adjust`/`color.scale` must preserve the
        // color's own space (dart-sass's `SassColor.changeAlpha`, which
        // always drops the format entirely). A stale `Literal` format (the
        // original hex/named source text) can't represent the new alpha
        // value, so it must be re-inferred; other format tags (Rgb/Hsl/Infer)
        // don't depend on alpha and can stay as-is.
        let format = match &color.format {
            ColorFormat::Literal(_) => ColorFormat::Infer,
            other => other.clone(),
        };
        Rc::new(Color::for_space(
            color.color_space(),
            color.raw_channels(),
            new_alpha,
            format,
        ))
    } else {
        color
    };

    Ok(Value::Color(color))
}

pub(crate) fn scale_color(args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    update_components(args, visitor, UpdateComponents::Scale)
}

pub(crate) fn change_color(args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    update_components(args, visitor, UpdateComponents::Change)
}

pub(crate) fn adjust_color(args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    update_components(args, visitor, UpdateComponents::Adjust)
}

pub(crate) fn ie_hex_str(mut args: ArgumentResult, visitor: &mut Visitor) -> SassResult<Value> {
    args.max_args(1)?;
    let color = args
        .get_err(0, "color")?
        .assert_color_with_name("color", args.span())?;
    Ok(Value::String(color.to_ie_hex_str().into(), QuoteKind::None))
}

pub(crate) fn declare(f: &mut GlobalFunctionMap) {
    f.insert(
        "change-color",
        Builtin::new(change_color).with_deprecated_global("color", "change"),
    );
    f.insert(
        "adjust-color",
        Builtin::new(adjust_color).with_deprecated_global("color", "adjust"),
    );
    f.insert(
        "scale-color",
        Builtin::new(scale_color).with_deprecated_global("color", "scale"),
    );
    // Permanently global-only in dart-sass; never warns.
    f.insert("ie-hex-str", Builtin::new(ie_hex_str));
}
