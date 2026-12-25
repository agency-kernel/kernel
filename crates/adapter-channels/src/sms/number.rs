//! A phone number as an SMS provider takes it: `+`, the country's calling code, the rest. Only numbers under a prefix
//! the agency allows are used, so a landline, a premium number or a country nobody chose is refused before a send.
use std::fmt;

use kernel_api::{PortError, PortResult};

/// E.164: at most 15 digits after the `+`; under 8, it is a short code or a mistake.
const DIGITS: std::ops::RangeInclusive<usize> = 8..=15;

/// A number an SMS may go to. It never prints whole.
#[derive(Clone, PartialEq, Eq)]
pub struct Mobile(String);

impl Mobile {
    /// `typed` as people write it. A national number (`06 ...`) gets `country`, the calling code (`33`), and is
    /// refused when the agency set none. `allowed` are
    /// the starts of the numbers the agency sends to (`+336`).
    pub fn parse(typed: &str, country: &str, allowed: &[String]) -> PortResult<Self> {
        let bad = || PortError::invalid("sms.number_invalid");
        let typed = typed.trim();
        let (plus, rest) = match typed.strip_prefix('+') {
            Some(r) => (true, r),
            None => (false, typed),
        };
        let mut digits = String::new();
        for c in rest.chars() {
            match c {
                '0'..='9' => digits.push(c),
                ' ' | '\u{a0}' | '\u{202f}' | '.' | '-' | '/' | '(' | ')' => {}
                _ => return Err(bad()),
            }
        }
        let number = if plus {
            digits
        } else if let Some(r) = digits.strip_prefix("00") {
            r.to_string()
        } else if let Some(r) = digits.strip_prefix('0').filter(|_| !country.is_empty()) {
            format!("{country}{r}")
        } else {
            // Neither national nor international: guessing could reach a stranger.
            return Err(bad());
        };
        // `+33 (0)6 ...`: the national 0 is written too, and is not part of the number.
        let number = match number
            .strip_prefix(country)
            .and_then(|r| r.strip_prefix('0'))
        {
            Some(r) if !country.is_empty() && typed.contains("(0)") => format!("{country}{r}"),
            _ => number,
        };
        // No calling code starts with 0.
        if !DIGITS.contains(&number.len()) || number.starts_with('0') {
            return Err(bad());
        }
        let number = format!("+{number}");
        if !allowed
            .iter()
            .any(|p| p.len() > 1 && number.starts_with(p.as_str()))
        {
            return Err(PortError::refused("sms.number_not_allowed"));
        }
        Ok(Self(number))
    }

    /// The whole number, for the provider only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Mobile {
    /// The last two digits, enough to tell two numbers of one person apart.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "+…{}", &self.0[self.0.len() - 2..])
    }
}

impl fmt::Debug for Mobile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Mobile({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(typed: &str) -> Result<String, String> {
        let allowed = ["+336".to_string(), "+337".to_string(), "+3247".to_string()];
        Mobile::parse(typed, "33", &allowed)
            .map(|m| m.expose().to_string())
            .map_err(|e| e.reason().code)
    }

    #[test]
    fn a_number_is_put_in_international_form() {
        for typed in [
            "+33639980012",
            "06 39 98 00 12",
            "06.39.98.00.12",
            "0033 6 39 98 00 12",
            "+33 (0)6 39 98 00 12",
            " 06\u{a0}39-98-00-12 ",
        ] {
            assert_eq!(parse(typed).as_deref(), Ok("+33639980012"), "{typed}");
        }
        assert_eq!(parse("+32 470 00 00 12").as_deref(), Ok("+32470000012"));
    }

    #[test]
    fn what_is_no_number_is_refused_not_guessed() {
        for typed in [
            "",
            "+",
            "0",
            "6 39 98 00 12",
            "06 39 98 00 12 ext 4",
            "+33 6 39",
            "3310",
            "+336399800121234567",
            "000639980012",
            "٠٦٣٩٩٨٠٠١٢",
            "06 39 98 00 12, 06 39 98 00 13",
        ] {
            assert_eq!(parse(typed), Err("sms.number_invalid".into()), "{typed}");
        }
    }

    /// `06 12...` without a country would read as `+612...`, a number of another country.
    #[test]
    fn a_national_number_needs_the_agencys_country() {
        let read = |typed| Mobile::parse(typed, "", &["+61".into(), "+336".into()]);
        let got = read("06 12 34 56 78").map_err(|e| e.reason().code);
        assert_eq!(
            got,
            Err("sms.number_invalid".into()),
            "A NATIONAL NUMBER WAS GIVEN ANOTHER COUNTRY"
        );
        assert!(read("+33639980012").is_ok());
    }

    #[test]
    fn only_the_prefixes_the_agency_allows() {
        for typed in [
            "01 99 00 00 12",
            "08 99 00 00 12",
            "+44 7700 900012",
            "+32 2 000 00 12",
        ] {
            assert_eq!(
                parse(typed),
                Err("sms.number_not_allowed".into()),
                "A NUMBER NOBODY ALLOWED WAS ACCEPTED: {typed}"
            );
        }
        // No list, or an empty entry, allows nothing.
        for allowed in [vec![], vec![String::new()], vec!["+".to_string()]] {
            assert!(Mobile::parse("+33639980012", "33", &allowed).is_err());
        }
    }

    #[test]
    fn a_number_never_prints_whole() {
        let m = Mobile::parse("+33639980012", "33", &["+336".into()]).unwrap();
        assert_eq!(
            format!("{m} {m:?}"),
            "+…12 Mobile(+…12)",
            "A NUMBER WAS PRINTED"
        );
    }
}
