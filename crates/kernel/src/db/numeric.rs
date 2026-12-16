//! Postgres NUMERIC in its binary wire format, to and from the canonical decimal text of `Value::Decimal`
//! (x-decimal-field). Exact both ways: digits are regrouped, never computed through a float. No crate: the format is
//! a header (digit count, weight, sign, display scale) and base-10000 digits, most significant first.
use std::error::Error as StdError;

use bytes::{Buf, BufMut, BytesMut};
use kernel_api::Reason;
use tokio_postgres::types::{FromSql, IsNull, ToSql, Type, to_sql_checked};

const POS: u16 = 0x0000;
const NEG: u16 = 0x4000;

type BoxErr = Box<dyn StdError + Sync + Send>;

/// A decimal as text: an optional `-`, digits, and optionally `.` and digits (the form `parse` returns).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Numeric(pub String);

impl ToSql for Numeric {
    fn to_sql(&self, _: &Type, out: &mut BytesMut) -> Result<IsNull, BoxErr> {
        let (neg, int, frac) = split(&self.0).ok_or("not a decimal")?;
        // Base-10000 groups: the integer part from the right, the fraction from the left, padded with zeros.
        let mut groups: Vec<u16> = vec![];
        let lead = (4 - int.len() % 4) % 4;
        let int_padded = format!("{}{int}", "0".repeat(lead));
        for c in int_padded.as_bytes().chunks(4) {
            groups.push(std::str::from_utf8(c)?.parse()?);
        }
        let mut weight = groups.len() as i16 - 1;
        let tail = (4 - frac.len() % 4) % 4;
        let frac_padded = format!("{frac}{}", "0".repeat(tail));
        for c in frac_padded.as_bytes().chunks(4) {
            groups.push(std::str::from_utf8(c)?.parse()?);
        }
        while groups.first() == Some(&0) {
            groups.remove(0);
            weight -= 1;
        }
        while groups.last() == Some(&0) {
            groups.pop();
        }
        let zero = groups.is_empty();
        out.put_i16(i16::try_from(groups.len())?);
        out.put_i16(if zero { 0 } else { weight });
        out.put_u16(if neg && !zero { NEG } else { POS });
        out.put_i16(i16::try_from(frac.len())?);
        for g in groups {
            out.put_i16(g as i16);
        }
        Ok(IsNull::No)
    }
    fn accepts(ty: &Type) -> bool {
        *ty == Type::NUMERIC
    }
    to_sql_checked!();
}

impl<'a> FromSql<'a> for Numeric {
    fn from_sql(_: &Type, mut raw: &'a [u8]) -> Result<Self, BoxErr> {
        if raw.len() < 8 {
            return Err("numeric: short header".into());
        }
        let n = raw.get_i16();
        let weight = raw.get_i16();
        let sign = raw.get_u16();
        let dscale = raw.get_i16();
        if sign != POS && sign != NEG {
            return Err("numeric: NaN or infinity".into());
        }
        if n < 0 || dscale < 0 || raw.len() != 2 * n as usize {
            return Err("numeric: bad length".into());
        }
        let digits: Vec<i16> = (0..n).map(|_| raw.get_i16()).collect();
        if digits.iter().any(|d| !(0..10000).contains(d)) {
            return Err("numeric: digit out of range".into());
        }
        let at = |i: i32| -> i16 {
            usize::try_from(i)
                .ok()
                .and_then(|i| digits.get(i).copied())
                .unwrap_or(0)
        };
        let weight = i32::from(weight);
        let mut int = String::new();
        for i in 0..=weight {
            if int.is_empty() {
                int = at(i).to_string();
            } else {
                int.push_str(&format!("{:04}", at(i)));
            }
        }
        if int.is_empty() {
            int.push('0');
        }
        let mut frac = String::new();
        let mut i = weight + 1;
        while frac.len() < dscale as usize {
            frac.push_str(&format!("{:04}", at(i)));
            i += 1;
        }
        frac.truncate(dscale as usize);
        let zero = digits.iter().all(|d| *d == 0);
        let minus = if sign == NEG && !zero { "-" } else { "" };
        Ok(Numeric(if frac.is_empty() {
            format!("{minus}{int}")
        } else {
            format!("{minus}{int}.{frac}")
        }))
    }
    fn accepts(ty: &Type) -> bool {
        *ty == Type::NUMERIC
    }
}

/// `-`, the integer digits (no leading zeros but one), the fraction digits; `None` when `s` is not a plain decimal.
fn split(s: &str) -> Option<(bool, &str, &str)> {
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s),
    };
    let (int, frac) = body.split_once('.').unwrap_or((body, ""));
    let digits = |x: &str| x.bytes().all(|b| b.is_ascii_digit());
    if int.is_empty() || !digits(int) || !digits(frac) || (body.contains('.') && frac.is_empty()) {
        return None;
    }
    let int = int.trim_start_matches('0');
    Some((neg, if int.is_empty() { "0" } else { int }, frac))
}

/// Why a decimal was refused (a reason code's suffix).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// Not a plain decimal (letters, an exponent, a `+`, a lone `.`), or more integer digits than the column holds.
    Invalid,
    /// More decimals than the field's scale: never rounded.
    Scale,
}

/// The canonical text of `s` for a field of `scale` decimals and 18 digits in all (`numeric(18, scale)`): exactly
/// `scale` decimals, no leading zeros, no `-0`.
pub(crate) fn canonical(s: &str, scale: u8) -> Result<String, Refused> {
    let (neg, int, frac) = split(s).ok_or(Refused::Invalid)?;
    let scale = usize::from(scale);
    let kept = frac.trim_end_matches('0');
    if kept.len() > scale {
        return Err(Refused::Scale);
    }
    if int.len() > 18usize.saturating_sub(scale) {
        return Err(Refused::Invalid);
    }
    let frac = format!("{kept:0<scale$}");
    let zero = int == "0" && kept.is_empty();
    let minus = if neg && !zero { "-" } else { "" };
    Ok(if scale == 0 {
        format!("{minus}{int}")
    } else {
        format!("{minus}{int}.{frac}")
    })
}

/// The reason a refused decimal answers with, the same at the HTTP edge and at the kernel's write boundary.
pub(crate) fn reason(e: Refused, field: &str, scale: u8) -> Reason {
    match e {
        Refused::Invalid => Reason::new("field.decimal_invalid").with("field", field),
        Refused::Scale => Reason::new("field.decimal_scale")
            .with("field", field)
            .with("scale", scale),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(s: &str) -> String {
        let mut b = BytesMut::new();
        Numeric(s.into()).to_sql(&Type::NUMERIC, &mut b).unwrap();
        Numeric::from_sql(&Type::NUMERIC, &b).unwrap().0
    }

    #[test]
    fn numeric_text_round_trips_through_the_binary_format() {
        for s in [
            "0",
            "0.00",
            "1",
            "-1",
            "12.50",
            "-12.50",
            "10000",
            "9999.9999",
            "0.0001",
            "0.000001",
            "-0.050000",
            "123456789012.345678",
            "999999999999999999",
            "100000000.10",
        ] {
            assert_eq!(round_trip(s), s, "{s}");
        }
        // A negative zero is zero.
        assert_eq!(round_trip("-0.00"), "0.00");
    }

    #[test]
    fn numeric_bytes_match_postgres() {
        // SELECT numeric_send(12.50): 2 digits, weight 0, positive, scale 2, digits 12 and 5000.
        let mut b = BytesMut::new();
        Numeric("12.50".into())
            .to_sql(&Type::NUMERIC, &mut b)
            .unwrap();
        assert_eq!(&b[..], [0, 2, 0, 0, 0, 0, 0, 2, 0, 12, 0x13, 0x88]);
        // 0.0001: 1 digit, weight -1, scale 4, digit 1.
        let mut b = BytesMut::new();
        Numeric("0.0001".into())
            .to_sql(&Type::NUMERIC, &mut b)
            .unwrap();
        assert_eq!(&b[..], [0, 1, 0xff, 0xff, 0, 0, 0, 4, 0, 1]);
    }

    #[test]
    fn a_decimal_is_canonical_or_refused_never_rounded() {
        assert_eq!(canonical("12.5", 2), Ok("12.50".into()));
        assert_eq!(canonical("012", 2), Ok("12.00".into()));
        assert_eq!(canonical("-0", 2), Ok("0.00".into()));
        assert_eq!(canonical("7", 0), Ok("7".into()));
        assert_eq!(canonical("7.000", 0), Ok("7".into()));
        assert_eq!(canonical("12.505", 2), Err(Refused::Scale));
        assert_eq!(canonical("0.001", 2), Err(Refused::Scale));
        for bad in [
            "", "-", ".5", "5.", "1e3", "+1", "1,5", " 1", "1.2.3", "NaN", "--1",
        ] {
            assert_eq!(canonical(bad, 2), Err(Refused::Invalid), "{bad:?}");
        }
        // 18 digits in all: 16 before the point at scale 2.
        assert_eq!(
            canonical("9999999999999999.99", 2),
            Ok("9999999999999999.99".into())
        );
        assert_eq!(canonical("99999999999999999", 2), Err(Refused::Invalid));
    }

    #[test]
    fn every_writer_binds_the_canonical_text_or_is_refused() {
        // `param_for` is the kernel's boundary for every writer: the records edge, bulk, automations and a module's
        // Records port. Postgres would round "1.55" into a scale-1 column; the kernel refuses it first.
        use crate::catalog::{Column, SqlType};
        use crate::db::{Param, param_for};
        use kernel_api::Value;
        let cat = crate::Catalog::from_manifest(manifest::tutoring());
        let mut t = cat.table("engagements").unwrap().clone();
        t.columns.push(Column {
            name: "hours",
            ty: SqlType::Numeric(1),
            nullable: true,
            kernel_owned: false,
            default: None,
            schema: None,
            generated: None,
        });
        let bind = |s: &str| param_for(&t, "hours", &Value::Decimal(s.into()));
        for (given, bound) in [("01.50", "1.5"), ("2", "2.0"), ("-0", "0.0")] {
            assert!(
                matches!(bind(given), Ok(Param::Numeric(ref d)) if d == bound),
                "{given} binds {bound}"
            );
        }
        for (given, code) in [
            ("1.55", "field.decimal_scale"),
            ("abc", "field.decimal_invalid"),
            ("1e1", "field.decimal_invalid"),
            ("12345678901234567890", "field.decimal_invalid"),
        ] {
            match bind(given) {
                Err(crate::KernelError::Invalid(r)) => assert_eq!(r.code, code, "{given}"),
                other => panic!("{given}: bound, want the refusal {code}: {other:?}"),
            }
        }
    }
}
