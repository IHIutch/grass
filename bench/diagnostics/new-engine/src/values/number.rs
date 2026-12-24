//! Sass numbers: equal within a small distance, and written with ten decimals.

use super::base::put;

pub fn fuzzy_eq(a: f64, b: f64) -> bool {
    a == b || ((a - b).abs() <= 1e-11 && (a * 1e11).round() == (b * 1e11).round())
}
pub fn fuzzy_lt(a: f64, b: f64) -> bool {
    a < b && !fuzzy_eq(a, b)
}
pub fn fuzzy_le(a: f64, b: f64) -> bool {
    a < b || fuzzy_eq(a, b)
}
pub fn fuzzy_int(n: f64) -> Option<i64> {
    let r = n.round();
    (n.is_finite() && fuzzy_eq(n, r)).then_some(r as i64)
}
pub fn fuzzy_round(n: f64) -> f64 {
    if fuzzy_lt(n - n.floor(), 0.5) { n.floor() } else { n.ceil() + 0.0 }
}

/// How to write a value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Css,
    /// As compressed CSS. Only for the final value of a declaration, because
    /// text that the program goes on with is never compressed.
    Short,
    /// As Sass source, with everything there is to know.
    Inspect,
}

pub fn write_number(out: &mut String, n: f64, form: Form) {
    match form {
        Form::Css => write_f64(out, n),
        Form::Short => write_short(out, n),
        Form::Inspect => write_exact(out, n),
    }
}

/// How a calculation names a number that is not finite.
pub fn infinite(n: f64) -> &'static str {
    if n.is_nan() {
        "NaN"
    } else if n < 0.0 {
        "-infinity"
    } else {
        "infinity"
    }
}

/// Writes a number as `inspect()` does: with every digit it needs.
pub fn write_exact(out: &mut String, n: f64) {
    if n == 0.0 {
        write_f64(out, n);
    } else if fuzzy_eq(n, n.round()) {
        write_f64(out, n.round() + 0.0);
    } else {
        put(out, &shortest(n));
    }
}

/// The shortest decimal that identifies the double.
fn shortest(n: f64) -> String {
    let text = format!("{n:e}");
    let (digits, exponent) = text.split_once('e').unwrap();
    let decimals = digits.len() as i32 - digits.find('.').map_or(digits.len() as i32, |i| i as i32 + 1);
    let decimals = decimals - exponent.parse::<i32>().unwrap();
    // More decimals than the double needs would show digits of its own.
    format!("{n:.*}", decimals.max(0) as usize)
}

/// Writes a number as CSS: at most ten decimals, rounding the shortest
/// decimal that identifies the double.
pub fn write_f64(out: &mut String, n: f64) {
    let a = n.abs();
    let digit = n as u8;
    if digit < 10 && f64::from(digit).to_bits() == n.to_bits() {
        out.push(char::from(b'0' + digit));
        return;
    }
    if a >= 9_223_372_036_854_775_808.0 {
        put(out, &n.to_string());
        return;
    }
    let whole = (a.fract() == 0.0).then_some((a as u64, 0));
    let (mut int, mut frac) = whole.or_else(|| rounded(a)).unwrap_or_else(|| rounded_exactly(a));
    let mut decimals = if frac == 0 { 0 } else { 10 };
    // Most have few.
    if frac % 1_000_000 == 0 && frac > 0 {
        frac /= 1_000_000;
        decimals = 4;
    }
    while decimals > 0 && frac % 10 == 0 {
        frac /= 10;
        decimals -= 1;
    }
    let negative = n.is_sign_negative() && (n == 0.0 || int + frac > 0);
    let mut text = [b'.'; 32];
    let mut at = text.len();
    for _ in 0..decimals {
        at -= 1;
        text[at] = b'0' + (frac % 10) as u8;
        frac /= 10;
    }
    at -= usize::from(decimals > 0);
    loop {
        at -= 1;
        text[at] = b'0' + (int % 10) as u8;
        int /= 10;
        if int == 0 {
            break;
        }
    }
    if negative {
        at -= 1;
        text[at] = b'-';
    }
    text[at..].iter().for_each(|&b| out.push(b.into()));
}

const SCALE: u64 = 10_000_000_000;

/// A positive number before and after the point, with ten decimals. None if it
/// is too close to a tie to tell.
fn rounded(a: f64) -> Option<(u64, u64)> {
    let scaled = a * SCALE as f64;
    let rounded = scaled.round();
    // The shortest decimal, the double and `scaled` differ by at most half
    // a unit in the last place each, so away from a tie all round alike.
    let clear = ((scaled - rounded).abs() - 0.5).abs() > scaled * 2.3e-16;
    clear.then_some((rounded as u64 / SCALE, rounded as u64 % SCALE))
}

/// The same for every number that is not whole.
fn rounded_exactly(a: f64) -> (u64, u64) {
    let text = shortest(a);
    let (int, decimals) = text.split_once('.').expect("it is not whole");
    let digit = |i| decimals.as_bytes().get(i).map_or(0, |d| u128::from(d - b'0'));
    let all = (0..10).fold(int.parse().unwrap(), |all: u128, i| all * 10 + digit(i)) + digit(10) / 5;
    ((all / u128::from(SCALE)) as u64, (all % u128::from(SCALE)) as u64)
}

/// Writes a number as compressed CSS. Dart Sass takes off the zero before the
/// point of a positive number with fewer than ten decimals, and of any number
/// that it had to round.
fn write_short(out: &mut String, n: f64) {
    let start = out.len();
    write_f64(out, n);
    let sign = usize::from(n < 0.0);
    if !out[start + sign..].starts_with("0.") {
        return;
    }
    let text = &out[start..];
    let whole = (n < 0.0 || text.len() == 12) && text.parse() == Ok(n);
    if !whole {
        out.remove(start + sign);
    }
}

/// Writes a character as an escape, with a space if `next` would join it.
pub fn write_escape(out: &mut String, c: char, next: Option<&char>) {
    let digits = (32 - (c as u32 | 1).leading_zeros()).div_ceil(4);
    out.push('\\');
    for i in (0..digits).rev() {
        out.extend(char::from_digit(c as u32 >> (i * 4) & 15, 16));
    }
    if next.is_some_and(|n| n.is_ascii_hexdigit() || matches!(n, ' ' | '\t')) {
        out.push(' ');
    }
}

/// `%` takes the sign of the right operand.
pub fn modulo(a: f64, b: f64) -> f64 {
    if b.is_infinite() {
        return if a.is_sign_negative() == b.is_sign_negative() { a } else { f64::NAN };
    }
    if b > 0.0 {
        // Never -0.
        return a.rem_euclid(b) + 0.0;
    }
    let r = a.rem_euclid(b);
    if r == 0.0 { 0.0 } else { r + b }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quick way to round a number has to do it like the exact one.
    #[test]
    fn rounds_the_shortest_decimal() {
        let check = |n: f64| assert!(n.fract() == 0.0 || rounded(n).is_none_or(|r| r == rounded_exactly(n)), "{n:e}");
        let mut seed = 1_u64;
        for i in 0..150_000 {
            seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            let (a, b) = (seed >> 40, (seed >> 20) & 0xf_ffff);
            check(a as f64 / (b + 1) as f64);
            // Ties, and the doubles next to them.
            let tie = (a * 10 + 5) as f64 / 1e11 + (b >> (i % 21)) as f64 / 10.0;
            for n in [tie, f64::from_bits(tie.to_bits() + 1), f64::from_bits(tie.to_bits() - 1)] {
                check(n);
            }
        }
    }
}
