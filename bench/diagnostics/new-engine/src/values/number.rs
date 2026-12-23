//! Sass numbers: equal within a small distance, and written with ten decimals.

use super::base::put;

#[inline]
pub fn fuzzy_eq(a: f64, b: f64) -> bool {
    a == b || ((a - b).abs() <= 1e-11 && (a * 1e11).round() == (b * 1e11).round())
}
#[inline]
pub fn fuzzy_lt(a: f64, b: f64) -> bool {
    a < b && !fuzzy_eq(a, b)
}
#[inline]
pub fn fuzzy_le(a: f64, b: f64) -> bool {
    a < b || fuzzy_eq(a, b)
}
pub fn fuzzy_int(n: f64) -> Option<i64> {
    let r = n.round();
    (n.is_finite() && fuzzy_eq(n, r)).then_some(r as i64)
}
pub fn fuzzy_round(n: f64) -> f64 {
    if n > 0.0 {
        if fuzzy_lt(n % 1.0, 0.5) { n.floor() } else { n.ceil() }
    } else if fuzzy_le((n % 1.0).abs(), 0.5) {
        n.ceil()
    } else {
        n.floor()
    }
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

pub fn write_number(out: &mut Vec<u8>, n: f64, form: Form) {
    match form {
        Form::Css => write_f64(out, n),
        Form::Short => write_short(out, n),
        Form::Inspect => write_exact(out, n),
    }
}

/// How a calculation names a number that is not finite.
pub fn infinite(n: f64) -> &'static [u8] {
    if n.is_nan() {
        b"NaN"
    } else if n < 0.0 {
        b"-infinity"
    } else {
        b"infinity"
    }
}

/// Writes a number as `inspect()` does: with every digit it needs.
pub fn write_exact(out: &mut Vec<u8>, n: f64) {
    if !n.is_finite() || n == 0.0 {
        write_f64(out, n);
    } else if fuzzy_eq(n, n.round()) {
        write_f64(out, n.round() + 0.0);
    } else {
        put(out, shortest(n).as_bytes());
    }
}

/// The shortest decimal that identifies the double. Of two that are equally
/// close JavaScript takes the even one, which formatting to a fixed number of
/// digits does too.
fn shortest(n: f64) -> String {
    let text = format!("{n:e}");
    let digits = text.bytes().take_while(|&b| b != b'e').filter(u8::is_ascii_digit).count();
    let even = format!("{n:.*e}", digits - 1);
    let exact = if even.parse() == Ok(n) { even } else { text };
    let (digits, exponent) = exact.split_once('e').unwrap();
    let decimals = digits.len() as i32 - digits.find('.').map_or(digits.len() as i32, |i| i as i32 + 1);
    let decimals = decimals - exponent.parse::<i32>().unwrap();
    // More decimals than the double needs would show digits of its own.
    format!("{n:.*}", decimals.max(0) as usize)
}

/// Writes a number as CSS: at most ten decimals, rounding the shortest
/// decimal that identifies the double.
pub fn write_f64(out: &mut Vec<u8>, n: f64) {
    if !n.is_finite() {
        out.extend_from_slice(if n.is_nan() {
            b"NaN"
        } else if n < 0.0 {
            b"-Infinity"
        } else {
            b"Infinity"
        });
        return;
    }
    if n == 0.0 {
        out.extend_from_slice(if n.is_sign_negative() { b"-0" } else { b"0" });
        return;
    }
    let start = out.len();
    let a = n.abs();
    if a < 1e5 {
        if n < 0.0 {
            out.push(b'-');
        }
        let scaled = a * 1e10;
        let rounded = scaled.round();
        // The shortest decimal, the double and `scaled` differ by at most half
        // a unit in the last place each, so away from a tie all round alike.
        if ((scaled - rounded).abs() - 0.5).abs() > scaled * 2.3e-16 {
            let r = rounded as u64;
            if r == 0 {
                out.truncate(start);
                out.push(b'0');
                return;
            }
            let (int, mut frac) = (r / 10_000_000_000, r % 10_000_000_000);
            write_int(out, int);
            if frac != 0 {
                let mut digits = 10;
                while frac % 100 == 0 {
                    frac /= 100;
                    digits -= 2;
                }
                if frac % 10 == 0 {
                    frac /= 10;
                    digits -= 1;
                }
                let at = out.len();
                out.resize(at + 1 + digits, b'.');
                for i in (1..=digits).rev() {
                    out[at + i] = b'0' + (frac % 10) as u8;
                    frac /= 10;
                }
            }
            return;
        }
        out.truncate(start);
    }
    write_f64_slow(out, n);
}

/// Writes a number as compressed CSS. Dart Sass takes off the zero before the
/// point of a positive number with fewer than ten decimals, and of any number
/// that it had to round.
fn write_short(out: &mut Vec<u8>, n: f64) {
    let start = out.len();
    write_f64(out, n);
    let sign = usize::from(n < 0.0);
    if n.abs() >= 1.0 || out.get(start + sign..start + sign + 2) != Some(b"0.") {
        return;
    }
    let text = std::str::from_utf8(&out[start..]).unwrap();
    let whole = (n < 0.0 || text.len() == 12) && text.parse() == Ok(n);
    if !whole {
        out.remove(start + sign);
    }
}

fn write_int(out: &mut Vec<u8>, mut n: u64) {
    if n < 10 {
        out.push(b'0' + n as u8);
        return;
    }
    let mut buf = [0u8; 20];
    let mut at = 20;
    while n > 0 {
        at -= 1;
        buf[at] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    out.extend_from_slice(&buf[at..]);
}

/// Writes a character as an escape, with a space if `next` would join it.
pub fn write_escape(out: &mut Vec<u8>, c: char, next: Option<&char>) {
    let digits = (32 - (c as u32 | 1).leading_zeros()).div_ceil(4);
    out.push(b'\\');
    for i in (0..digits).rev() {
        out.push(b"0123456789abcdef"[(c as usize >> (i * 4)) & 15]);
    }
    if next.is_some_and(|n| n.is_ascii_hexdigit() || matches!(n, ' ' | '\t')) {
        out.push(b' ');
    }
}

#[cold]
fn write_f64_slow(out: &mut Vec<u8>, n: f64) {
    let a = n.abs();
    if a.fract() == 0.0 {
        let text = if a < 9_223_372_036_854_775_808.0 { format!("{a:.0}") } else { format!("{a}") };
        if n < 0.0 && a != 0.0 {
            out.push(b'-');
        }
        put(out, text.as_bytes());
        return;
    }
    let text = shortest(a);
    let (int, frac) = text.split_once('.').unwrap_or((&text, ""));
    let mut digits: Vec<u8> = std::iter::once(b'0').chain(int.bytes()).chain(frac.bytes().take(10)).collect();
    let point = 1 + int.len();
    if frac.len() > 10 && frac.as_bytes()[10] >= b'5' {
        let mut i = digits.len() - 1;
        while digits[i] == b'9' {
            digits[i] = b'0';
            i -= 1;
        }
        digits[i] += 1;
    }
    while digits.len() > point && digits.last() == Some(&b'0') {
        digits.pop();
    }
    let from = usize::from(digits[0] == b'0');
    if digits[from..].iter().all(|&d| d == b'0') {
        out.push(b'0');
        return;
    }
    if n < 0.0 {
        out.push(b'-');
    }
    out.extend_from_slice(&digits[from..point]);
    if digits.len() > point {
        out.push(b'.');
        out.extend_from_slice(&digits[point..]);
    }
}

/// `%` takes the sign of the right operand.
pub fn modulo(a: f64, b: f64) -> f64 {
    if a.is_infinite() {
        return f64::NAN;
    }
    if b.is_infinite() {
        return if a.is_sign_negative() == b.is_sign_negative() { a } else { f64::NAN };
    }
    if b > 0.0 {
        // Never -0.
        return a.rem_euclid(b) + 0.0;
    }
    if b == 0.0 {
        return f64::NAN;
    }
    let r = a.rem_euclid(b);
    if r == 0.0 { 0.0 } else { r + b }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The quick way to write a number has to round like the exact one.
    #[test]
    fn rounds_the_shortest_decimal() {
        let (mut fast, mut slow) = (Vec::new(), Vec::new());
        let mut check = |n: f64| {
            fast.clear();
            slow.clear();
            write_f64(&mut fast, n);
            write_f64_slow(&mut slow, n);
            assert_eq!(std::str::from_utf8(&fast), std::str::from_utf8(&slow), "{n:e}");
        };
        let mut seed = 1_u64;
        for i in 0..150_000 {
            seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
            let (a, b) = (seed >> 40, (seed >> 20) & 0xf_ffff);
            check(a as f64 / (b + 1) as f64);
            // Ties, and the doubles next to them.
            let tie = (a * 10 + 5) as f64 / 1e11 + (b >> (i % 21)) as f64 / 10.0;
            for n in [tie, f64::from_bits(tie.to_bits() + 1), -f64::from_bits(tie.to_bits() - 1)] {
                check(n);
            }
        }
    }
}
