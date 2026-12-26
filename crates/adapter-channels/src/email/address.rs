//! An email address as a mail server takes it. Anything that could add a second recipient or a header is refused, not
//! cleaned up: a cleaned address may be somebody else's.
use std::fmt;

/// The longest address and the longest part before the `@` (RFC 5321).
const WHOLE: usize = 254;
const LOCAL: usize = 64;

/// An address a message may go to or come from. It never prints whole.
#[derive(Clone, PartialEq, Eq)]
pub struct Address(String);

impl Address {
    /// `None`: not one plain address in ASCII (`name@host.tld`).
    pub fn parse(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        let (local, host) = typed.split_once('@')?;
        let atom = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(c);
        let dotted = |s: &str, ok: &dyn Fn(char) -> bool| {
            s.split('.').all(|p| !p.is_empty() && p.chars().all(ok))
        };
        let label = |c: char| c.is_ascii_alphanumeric() || c == '-';
        let good = typed.len() <= WHOLE
            && local.len() <= LOCAL
            && dotted(local, &atom)
            && host.contains('.')
            && dotted(host, &label);
        good.then(|| Self(typed.to_string()))
    }

    /// The whole address, for the provider only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Address {
    /// The first letter and the host, enough to tell two addresses of one person apart.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = self.0.split_once('@').map_or("", |(_, h)| h);
        write!(f, "{}…@{host}", &self.0[..1])
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Address({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::Address;

    #[test]
    fn one_plain_address_and_nothing_else() {
        for ok in [
            "ana@example.test",
            " ana.b+x@mail.example.test ",
            "o'neil@example.test",
        ] {
            assert_eq!(Address::parse(ok).unwrap().expose(), ok.trim());
        }
        let long = format!("{}@example.test", "a".repeat(65));
        for bad in [
            "ana@example.test,bob@example.test",
            "ana@example.test\r\nBcc: bob@example.test",
            "ana@example.test>",
            "Ana <ana@example.test>",
            "ana@example.test@example.test",
            "a na@example.test",
            "ana..b@example.test",
            ".ana@example.test",
            "ana@example",
            "ana@.test",
            "@example.test",
            "aná@example.test",
            "",
            long.as_str(),
        ] {
            let got = Address::parse(bad);
            assert!(
                got.is_none(),
                "AN ADDRESS WITH MORE IN IT WAS TAKEN: {bad:?}"
            );
        }
    }

    #[test]
    fn an_address_never_prints_whole() {
        let a = Address::parse("ana.b@example.test").unwrap();
        let printed = format!("{a} {a:?}");
        assert!(
            !printed.contains("ana"),
            "AN ADDRESS WAS PRINTED: {printed}"
        );
    }
}
