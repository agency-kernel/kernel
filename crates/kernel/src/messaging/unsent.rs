//! Addresses that receive nothing (`messaging.unsent_domains`): an agency gives some children an address of its own that
//! no mailbox stands behind, so a message there would bounce or reach the wrong person.
use kernel_api::ConfigKey;

pub(super) const UNSENT_DOMAINS: ConfigKey = ConfigKey("messaging.unsent_domains");

/// Whether `address` is an email address in one of `domains`, or in a domain below one. Case never matters; an entry may
/// start with `@`, and an empty one matches nothing.
pub(super) fn is_unsent(address: &str, domains: &[String]) -> bool {
    let Some((_, at)) = address.rsplit_once('@') else {
        return false;
    };
    let at = plain(at);
    domains.iter().map(|d| plain(d)).any(|d| {
        !d.is_empty()
            && at
                .strip_suffix(d.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    })
}

fn plain(domain: &str) -> String {
    let d = domain.trim().trim_start_matches('@').trim_end_matches('.');
    d.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::is_unsent;

    #[test]
    fn a_domain_covers_itself_and_what_is_below_it() {
        let list = |d: &str| vec![d.to_string()];
        for (address, domain) in [
            ("kid@pupils.example.test", "pupils.example.test"),
            ("kid@Pupils.Example.TEST", "pupils.example.test"),
            ("kid@pupils.example.test.", " @PUPILS.example.test "),
            ("kid@north.pupils.example.test", "pupils.example.test"),
        ] {
            assert!(is_unsent(address, &list(domain)), "{address} in {domain}");
        }
        for (address, domain) in [
            ("kid@example.test", "pupils.example.test"),
            ("kid@otherpupils.example.test", "pupils.example.test"),
            ("pupils.example.test@example.test", "pupils.example.test"),
            ("kid@example.test", ""),
            ("kid@example.test", "@"),
            ("+15550103", "pupils.example.test"),
        ] {
            assert!(!is_unsent(address, &list(domain)), "{address}, {domain:?}");
        }
        assert!(!is_unsent("kid@example.test", &[]));
    }
}
