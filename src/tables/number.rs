//! Exact decimal numbers, as a table keeps them: up to 38 significant
//! digits, compared and added without floating point, written back in
//! their shortest form (`1.50` is `1.5`, `1e2` is `100`).

use std::cmp::Ordering;
use std::fmt;

/// The most significant digits a number may have.
const PRECISION: usize = 38;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Number {
    negative: bool,
    /// Significant digits, most significant first, with no leading or
    /// trailing zeros; empty for zero.
    digits: Vec<u8>,
    /// The number is `digits × 10^exponent`.
    exponent: i32,
}

impl Number {
    /// Reads `-12.5`, `1e3`, `.5`, `+7`. None when it isn't a number, has
    /// more than 38 significant digits or is out of range.
    pub fn parse(text: &str) -> Option<Number> {
        let text = text.trim();
        let (negative, rest) = match text.as_bytes().first()? {
            b'-' => (true, &text[1..]),
            b'+' => (false, &text[1..]),
            _ => (false, text),
        };
        let (mantissa, exp) = match rest.find(['e', 'E']) {
            Some(at) => (&rest[..at], rest[at + 1..].parse::<i32>().ok()?),
            None => (rest, 0),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if whole.is_empty() && fraction.is_empty() {
            return None;
        }
        if !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let digits: Vec<u8> = whole
            .bytes()
            .chain(fraction.bytes())
            .map(|b| b - b'0')
            .collect();
        let exponent = exp.checked_sub(i32::try_from(fraction.len()).ok()?)?;
        Number::from_parts(negative, digits, exponent)
    }

    /// Normalises the parts, and checks precision and range.
    fn from_parts(negative: bool, mut digits: Vec<u8>, mut exponent: i32) -> Option<Number> {
        let leading = digits.iter().take_while(|&&d| d == 0).count();
        digits.drain(..leading);
        while digits.last() == Some(&0) {
            digits.pop();
            exponent += 1;
        }
        if digits.is_empty() {
            return Some(Number::zero());
        }
        if digits.len() > PRECISION {
            return None;
        }
        // The most significant digit's power of ten: 1E-130 to 9.9E+125.
        let top = exponent + digits.len() as i32 - 1;
        if !(-130..=125).contains(&top) {
            return None;
        }
        Some(Number {
            negative,
            digits,
            exponent,
        })
    }

    pub fn zero() -> Number {
        Number {
            negative: false,
            digits: Vec::new(),
            exponent: 0,
        }
    }

    pub fn from_i64(n: i64) -> Number {
        Number::parse(&n.to_string()).unwrap_or_else(Number::zero)
    }

    fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    /// The value as a whole number, when it is one and fits.
    pub fn as_i64(&self) -> Option<i64> {
        if self.exponent < 0 {
            return None;
        }
        self.to_string().parse().ok()
    }

    /// The value as a float, for statistics: rounding is fine there.
    pub fn as_f64(&self) -> f64 {
        self.to_string().parse().unwrap_or(0.0)
    }

    /// How many bytes it takes in an item, as sizes are counted.
    pub fn size(&self) -> usize {
        self.digits.len().div_ceil(2) + 1
    }

    /// `self + other`; None when the result needs more than 38 digits.
    pub fn add(&self, other: &Number) -> Option<Number> {
        if self.is_zero() {
            return Some(other.clone());
        }
        if other.is_zero() {
            return Some(self.clone());
        }
        let exponent = self.exponent.min(other.exponent);
        let a = scaled(self, exponent);
        let b = scaled(other, exponent);
        let (negative, digits) = if self.negative == other.negative {
            (self.negative, add_magnitudes(&a, &b))
        } else {
            match compare_magnitudes(&a, &b) {
                Ordering::Equal => return Some(Number::zero()),
                Ordering::Greater => (self.negative, subtract_magnitudes(&a, &b)),
                Ordering::Less => (other.negative, subtract_magnitudes(&b, &a)),
            }
        };
        Number::from_parts(negative, digits, exponent)
    }

    pub fn negated(&self) -> Number {
        let mut n = self.clone();
        if !n.is_zero() {
            n.negative = !n.negative;
        }
        n
    }

    pub fn subtract(&self, other: &Number) -> Option<Number> {
        self.add(&other.negated())
    }
}

/// The digits of `n` written with `exponent` as the power of ten of the
/// last digit (no smaller than `n`'s own).
fn scaled(n: &Number, exponent: i32) -> Vec<u8> {
    let mut digits = n.digits.clone();
    digits.extend(std::iter::repeat_n(0, (n.exponent - exponent) as usize));
    digits
}

fn compare_magnitudes(a: &[u8], b: &[u8]) -> Ordering {
    let a = &a[a.iter().take_while(|&&d| d == 0).count()..];
    let b = &b[b.iter().take_while(|&&d| d == 0).count()..];
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn add_magnitudes(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
    let (mut i, mut j, mut carry) = (a.len(), b.len(), 0);
    while i > 0 || j > 0 || carry > 0 {
        let mut sum = carry;
        if i > 0 {
            i -= 1;
            sum += a[i];
        }
        if j > 0 {
            j -= 1;
            sum += b[j];
        }
        out.push(sum % 10);
        carry = sum / 10;
    }
    out.reverse();
    out
}

/// `a - b`, where `a` is the larger.
fn subtract_magnitudes(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(a.len());
    let (mut i, mut j, mut borrow) = (a.len(), b.len(), 0i8);
    while i > 0 {
        i -= 1;
        let mut d = a[i] as i8 - borrow;
        if j > 0 {
            j -= 1;
            d -= b[j] as i8;
        }
        borrow = i8::from(d < 0);
        out.push((d + 10 * borrow) as u8);
    }
    out.reverse();
    out
}

impl Ord for Number {
    fn cmp(&self, other: &Number) -> Ordering {
        let sign = |n: &Number| match (n.is_zero(), n.negative) {
            (true, _) => 0,
            (false, true) => -1,
            (false, false) => 1,
        };
        let by_sign = sign(self).cmp(&sign(other));
        if by_sign != Ordering::Equal || self.is_zero() {
            return by_sign;
        }
        let top = |n: &Number| n.exponent + n.digits.len() as i32;
        let magnitude = top(self)
            .cmp(&top(other))
            .then_with(|| self.digits.cmp(&other.digits));
        if self.negative {
            magnitude.reverse()
        } else {
            magnitude
        }
    }
}

impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Number) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_zero() {
            return f.write_str("0");
        }
        if self.negative {
            f.write_str("-")?;
        }
        let text: String = self.digits.iter().map(|d| char::from(b'0' + d)).collect();
        let point = self.digits.len() as i32 + self.exponent;
        if self.exponent >= 0 {
            write!(f, "{text}{}", "0".repeat(self.exponent as usize))
        } else if point > 0 {
            let (whole, fraction) = text.split_at(point as usize);
            write!(f, "{whole}.{fraction}")
        } else {
            write!(f, "0.{}{text}", "0".repeat((-point) as usize))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(text: &str) -> Number {
        Number::parse(text).unwrap()
    }

    #[test]
    fn reads_and_writes_the_shortest_form() {
        for (given, shown) in [
            ("1.50", "1.5"),
            ("1e2", "100"),
            ("-0.0025", "-0.0025"),
            ("007", "7"),
            ("-0", "0"),
            (".5", "0.5"),
            ("+12.000", "12"),
            ("1.5E-3", "0.0015"),
        ] {
            assert_eq!(n(given).to_string(), shown, "{given}");
        }
        for bad in ["", "-", "abc", "1.2.3", "1e", "0x10", "1e200"] {
            assert!(Number::parse(bad).is_none(), "{bad}");
        }
        assert!(Number::parse(&"1".repeat(39)).is_none());
    }

    #[test]
    fn compares_by_value() {
        assert!(n("10") > n("9"));
        assert!(n("-10") < n("-9"));
        assert!(n("0.1") > n("0.099"));
        assert!(n("-1") < n("0"));
        assert_eq!(n("1.0").cmp(&n("1")), Ordering::Equal);
    }

    #[test]
    fn adds_and_subtracts_exactly() {
        assert_eq!(n("0.1").add(&n("0.2")).unwrap().to_string(), "0.3");
        assert_eq!(n("5").subtract(&n("7.5")).unwrap().to_string(), "-2.5");
        assert_eq!(n("-3").add(&n("3")).unwrap().to_string(), "0");
        assert_eq!(n("999").add(&n("1")).unwrap().to_string(), "1000");
        assert!(n("1e100").add(&n("1")).is_none());
    }
}
