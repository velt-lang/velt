//! JavaScript's `Number::toString`, for property names written as number literals
//! (`{ 1.50: v }` has the key `"1.5"`), for sema's literal types and for the text lowering
//! writes for a float literal. A program's own numbers are std's to print
//! (std/lang/number/format); veltc's tests/number_text_compiler.rs checks that the two agree.

/// A JavaScript number as `String(n)` spells it (Number::toString: the shortest digits that
/// round-trip, the even ones on a tie, in exponent form from 1e21 and below 1e-6).
pub fn js_number(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-Infinity" } else { "Infinity" }.into();
    }
    if v.abs() < 9_007_199_254_740_992.0 && v == v.trunc() {
        // A whole number below 2^53: its integer digits (-0 as well, which JS prints as "0"),
        // without the search for the shortest ones.
        return (v as i64).to_string();
    }
    let (digits, n) = shortest_digits(v.abs());
    let sign = if v < 0.0 { "-" } else { "" };
    format!("{sign}{}", lay_out(&digits, n))
}

/// The text of the positive value `0.<digits> * 10^n`, by the rules of `Number::toString`.
fn lay_out(digits: &str, n: i32) -> String {
    let k = digits.len();
    match n {
        // A whole number: the digits, then zeros.
        1..=21 if k as i32 <= n => format!("{digits}{}", "0".repeat(n as usize - k)),
        1..=21 => {
            let (whole, fraction) = digits.split_at(n as usize);
            format!("{whole}.{fraction}")
        }
        -5..=0 => format!("0.{}{digits}", "0".repeat(-n as usize)),
        _ => {
            let (first, rest) = digits.split_at(1);
            let point = if rest.is_empty() { "" } else { "." };
            format!("{first}{point}{rest}e{:+}", n - 1)
        }
    }
}

/// Shortest round-trip decimal digits of a finite, positive `v`: `(digits, n)` with
/// `v == 0.<digits> * 10^n`, no zero first or last, as ECMAScript picks them (of the shortest
/// strings that read back as `v`, the closest to `v`; of two as close, the even one).
///
/// `{:e}` gives the shortest length `k` and the closest such digits, except that on an exact tie
/// between two candidates it does not take the even one. `{:.(k-1)e}` rounds `v` itself to `k`
/// digits, exactly and half to even: on a tie that is the even candidate, which reads back as `v`
/// as both do. It can also be closer than `{:e}`'s digits yet not read back as `v`: below a power
/// of two the doubles are twice as dense, so the interval that reads back is lopsided. So the
/// rounded digits are taken only when they read back as `v`.
fn shortest_digits(v: f64) -> (String, i32) {
    let shortest = format!("{v:e}");
    let (digits, n) = digits_of(&shortest);
    let rounded = format!("{v:.*e}", digits.len() - 1);
    if rounded.parse() == Ok(v) {
        digits_of(&rounded)
    } else {
        (digits, n)
    }
}

/// The digits of a finite, positive value's text in `{:e}` form (`1.5e-7`, `1e21`): `(digits, n)`
/// with the value `0.<digits> * 10^n`, no zero last.
fn digits_of(text: &str) -> (String, i32) {
    let (mantissa, exponent) = text
        .split_once('e')
        .expect("ICE: `{:e}` writes an exponent");
    let digits = mantissa.replace('.', "");
    let e: i32 = exponent
        .parse()
        .expect("ICE: `{:e}`'s exponent is a number");
    (digits.trim_end_matches('0').to_string(), e + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::excessive_precision, clippy::approx_constant)] // literals are deliberate
    fn js_number_to_string_table() {
        // Expected values are what V8/SpiderMonkey print for String(x).
        let table: &[(f64, &str)] = &[
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (-1.0, "-1"),
            (10.0, "10"),
            (100.0, "100"),
            (1.5, "1.5"),
            (-1.5, "-1.5"),
            (0.5, "0.5"),
            (0.1, "0.1"),
            (0.1 + 0.2, "0.30000000000000004"),
            (1.0 / 3.0, "0.3333333333333333"),
            (2.0 / 3.0, "0.6666666666666666"),
            (100.0 / 3.0, "33.333333333333336"),
            (123.456, "123.456"),
            (-123.456, "-123.456"),
            (12345678.9, "12345678.9"),
            (4.35, "4.35"),
            (1.0000000000000002, "1.0000000000000002"),
            (9007199254740992.0, "9007199254740992"),
            (9007199254740993.0, "9007199254740992"),
            (1e16, "10000000000000000"),
            (1e20, "100000000000000000000"),
            (123456789012345680000.0, "123456789012345680000"),
            (999999999999999900000.0, "999999999999999900000"),
            (1e21, "1e+21"),
            (-1e21, "-1e+21"),
            (1.2345678901234568e21, "1.2345678901234568e+21"),
            (1.5e21, "1.5e+21"),
            (1e100, "1e+100"),
            (1.5e300, "1.5e+300"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (1e-6, "0.000001"),
            (1.23e-6, "0.00000123"),
            (0.000001234, "0.000001234"),
            (2.5e-5, "0.000025"),
            (0.001, "0.001"),
            (1e-7, "1e-7"),
            (-1e-7, "-1e-7"),
            (1.5e-7, "1.5e-7"),
            (1.23e-18, "1.23e-18"),
            (2.220446049250313e-16, "2.220446049250313e-16"),
            (5e-324, "5e-324"),
            (2.2250738585072014e-308, "2.2250738585072014e-308"),
            (0.1f32 as f64, "0.10000000149011612"),
            (f64::NAN, "NaN"),
            (-f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (i64::MAX as f64, "9223372036854776000"),
            (u64::MAX as f64, "18446744073709552000"),
            (255.0, "255"),
            (3.14159, "3.14159"),
            (6.02214076e23, "6.02214076e+23"),
            // A power of two, whose closest 16 digits (...801) read back as another double.
            (5.684341886080802e-14, "5.684341886080802e-14"),
            // Exact tie between two 17-digit candidates: JS picks the even one.
            (1658206780088562.25, "1658206780088562.2"),
        ];
        for &(v, want) in table {
            assert_eq!(js_number(v), want, "formatting {v:e}");
        }
    }

    /// Every power of two reads back as itself: the doubles just below one are twice as dense.
    #[test]
    fn powers_of_two_read_back() {
        for e in 1..2047u64 {
            let v = f64::from_bits(e << 52);
            assert_eq!(js_number(v).parse(), Ok(v));
        }
    }

    /// Cross-check the digits against Rust's own shortest `{:e}` on many bit patterns.
    #[test]
    fn digits_match_std_shortest() {
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let v = f64::from_bits(x & 0x7FFF_FFFF_FFFF_FFFF);
            if !v.is_finite() || v == 0.0 {
                continue;
            }
            let (ours, n) = shortest_digits(v);
            let std = format!("{v:e}");
            let (m, e) = std.split_once('e').unwrap();
            let std_digits: String = m.chars().filter(|&c| c != '.').collect();
            if ours != std_digits {
                // Exact ties between two shortest candidates: ECMAScript (and these digits) pick
                // the even digit string, `{:e}` does not. Anything else is a real mismatch.
                let (a, b) = (ours.as_bytes(), std_digits.as_bytes());
                assert!(
                    a.len() == b.len()
                        && a[..a.len() - 1] == b[..b.len() - 1]
                        && a[a.len() - 1] % 2 == 0,
                    "{std} vs ours {ours}"
                );
            }
            assert_eq!(n - 1, e.parse::<i32>().unwrap(), "{std}");
            // And the JS rendering must round-trip.
            assert_eq!(js_number(v).parse::<f64>().unwrap(), v);
        }
    }
}
