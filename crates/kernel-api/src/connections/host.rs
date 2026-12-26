//! A host that is tenant input (ADR 037 decision 5): private, loopback, link-local and internal addresses are
//! refused by the kernel when the setting is written, and by the adapter for every address it resolved, at send. One
//! rule for both. Pure: no lookup, no I/O.
//! The ranges of a host the server itself calls are in `adapter_lookup::net`: a range added to one list belongs in the
//! other.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The longest DNS name (RFC 1035).
const DNS_NAME_MAX: usize = 253;

/// Suffixes of names that never leave a private network.
const INTERNAL_SUFFIXES: [&str; 6] = [
    ".localhost",
    ".local",
    ".internal",
    ".lan",
    ".home.arpa",
    ".localdomain",
];

fn v4_private(a: Ipv4Addr) -> bool {
    let [x, y, ..] = a.octets();
    a.is_private()
        || a.is_loopback()
        || a.is_link_local()
        || a.is_unspecified()
        || a.is_broadcast()
        || a.is_multicast()
        || a.is_documentation()
        // Shared address space (carrier-grade NAT, RFC 6598) and "this network".
        || (x == 100 && (64..128).contains(&y))
        || x == 0
        // IETF protocol assignments 192.0.0.0/24, benchmarking 198.18.0.0/15, reserved 240.0.0.0/4 (rev7 #93).
        || (x == 192 && y == 0 && a.octets()[2] == 0)
        || (x == 198 && (y == 18 || y == 19))
        || x >= 240
}

/// The IPv4 address an IPv6 address carries: mapped `::ffff:a.b.c.d`, compatible `::a.b.c.d`, NAT64
/// `64:ff9b::a.b.c.d` (RFC 6052) and 6to4 `2002:aabb:ccdd::` (RFC 3056). A resolver or a gateway may reach it.
fn v6_carried_v4(a: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = a.segments();
    let low = |h: u16, l: u16| Ipv4Addr::new((h >> 8) as u8, h as u8, (l >> 8) as u8, l as u8);
    if let Some(v4) = a.to_ipv4_mapped() {
        return Some(v4);
    }
    if s[..6] == [0; 6] && !a.is_loopback() && !a.is_unspecified() {
        return Some(low(s[6], s[7]));
    }
    // NAT64: the well-known prefix, and the local-use 64:ff9b:1::/48 (RFC 8215).
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] || s[..3] == [0x64, 0xff9b, 1] {
        return Some(low(s[6], s[7]));
    }
    // SIIT translated `::ffff:0:a.b.c.d` (RFC 6145).
    if s[..6] == [0, 0, 0, 0, 0xffff, 0] {
        return Some(low(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return Some(low(s[1], s[2]));
    }
    None
}

fn v6_private(a: Ipv6Addr) -> bool {
    let first = a.segments()[0];
    if let Some(v4) = v6_carried_v4(a) {
        return v4_private(v4);
    }
    // Teredo 2001:0::/32: the server's IPv4 in segments 2 and 3, the client's (inverted) in the last two.
    let s = a.segments();
    if s[0] == 0x2001 && s[1] == 0 {
        let v4 = |h: u16, l: u16| Ipv4Addr::new((h >> 8) as u8, h as u8, (l >> 8) as u8, l as u8);
        return v4_private(v4(s[2], s[3])) || v4_private(v4(!s[6], !s[7]));
    }
    a.is_loopback()
        || a.is_unspecified()
        || a.is_multicast()
        // Unique local fc00::/7, link-local fe80::/10, the old site-local fec0::/10.
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || (first & 0xffc0) == 0xfec0
}

/// Whether `h` is not a public host name or address: a private, loopback, link-local or internal address, an
/// internal name (one label, or an internal suffix), or no valid name at all.
pub fn refused(h: &str) -> bool {
    // Not trimmed: a host is stored as sent, so a space or a line break is refused, never kept.
    let h = h.trim_end_matches('.').to_ascii_lowercase();
    let bare = h.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(a) => v4_private(a),
            IpAddr::V6(a) => v6_private(a),
        };
    }
    let valid = !h.is_empty()
        && h.len() <= DNS_NAME_MAX
        && h.split('.').all(|l| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    // A name whose last label is a number (`127.1`, `0x7f.0.0.1`, `0177.0.0.1`, `169.254.43518`) is an address
    // in a short, hex or octal form the system resolver accepts: never a public name.
    let numeric = h
        .rsplit('.')
        .next()
        .is_some_and(|l| l.chars().all(|c| c.is_ascii_digit()) || l.starts_with("0x"));
    !valid
        || numeric
        || !h.contains('.')
        || h == "localhost"
        || INTERNAL_SUFFIXES.iter().any(|s| h.ends_with(s))
}

#[cfg(test)]
mod tests {
    use super::refused;

    #[test]
    fn private_and_internal_hosts_are_refused() {
        for h in [
            "10.0.0.1",
            "192.168.1.10",
            "172.16.0.5",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "[::1]",
            "fd00::1",
            "fe80::1",
            "::ffff:10.0.0.1",
            "localhost",
            "mail",
            "smtp.internal",
            "printer.local",
            "db.home.arpa",
            "bad_name.example.test",
            "",
            // Kept as sent: a space or a line break is refused, never trimmed.
            " smtp.example.test",
            // Reserved IPv4 ranges (rev7 #93).
            "192.0.0.1",
            "198.18.0.1",
            "240.0.0.1",
            "smtp.example.test\r\n",
        ] {
            assert!(refused(h), "PRIVATE HOST ACCEPTED: {h}");
        }
        for h in [
            "smtp.example.test",
            "203.0.113.0.example.test",
            "8.8.8.8",
            "2001:4860::8888",
            "smtp.example.test.",
        ] {
            assert!(!refused(h), "public host refused: {h}");
        }
    }

    /// Short, hex and octal IPv4 forms the system resolver reads as private addresses (rev7 #70).
    #[test]
    fn a_name_ending_in_a_number_is_refused() {
        for h in [
            "127.1",
            "10.1",
            "0x7f.0.0.1",
            "0177.0.0.1",
            "169.254.43518",
            "mail.example.0x7f",
        ] {
            assert!(refused(h), "SHORT OR HEX PRIVATE ADDRESS ACCEPTED: {h}");
        }
    }

    /// IPv4 carried in IPv6: compatible, NAT64, 6to4 (rev7 #70).
    #[test]
    fn a_private_address_carried_in_ipv6_is_refused() {
        for h in [
            "::10.0.0.1",
            "64:ff9b::a00:1",
            "2002:a00:1::",
            "2002:7f00:1::",
            // rev7 #93: SIIT, local NAT64, Teredo (server 10.0.0.1), site-local.
            "::ffff:0:a00:1",
            "64:ff9b:1::a00:1",
            "2001:0:a00:1::",
            "fec0::1",
        ] {
            assert!(refused(h), "PRIVATE ADDRESS CARRIED IN IPV6 ACCEPTED: {h}");
        }
        for h in ["64:ff9b::808:808", "2002:808:808::"] {
            assert!(!refused(h), "public carried address refused: {h}");
        }
    }
}
