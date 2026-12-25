//! Where an outside call may go: public internet addresses only, decided on the addresses the name resolves to, which
//! are the ones connected to (no second resolution that could answer differently). `kernel::connections::host` holds
//! the ranges refused for a host a tenant gives: a range added to one list belongs in the other.
use std::error::Error;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

type Refused = Box<dyn Error + Send + Sync>;

/// Is `ip` an address of the public internet? Everything reserved, private, local or embedding another address is not.
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

fn public_v4(a: Ipv4Addr) -> bool {
    let [x, y, z, _] = a.octets();
    let reserved = x == 0
        || x >= 240
        || (x == 100 && (64..128).contains(&y)) // shared by carriers
        || (x == 192 && y == 0 && z == 0) // protocol assignments
        || (x == 192 && y == 88 && z == 99) // 6to4 relays
        || (x == 198 && (18..20).contains(&y)); // benchmarks
    !(reserved
        || a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_multicast()
        || a.is_documentation())
}

/// Global unicast (2000::/3) without the ranges that tunnel to an IPv4 address or are reserved. A mapped IPv4 address,
/// NAT64, unique local, link-local and loopback addresses all lie outside it.
fn public_v6(a: Ipv6Addr) -> bool {
    let s = a.segments();
    let special = (s[0] == 0x2001 && s[1] < 0x0200) // Teredo and other protocol assignments
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || s[0] == 0x2002 // 6to4
        || s[0] == 0x3fff; // documentation
    s[0] & 0xe000 == 0x2000 && !special
}

/// The addresses of a name, when every one is public: one internal address among them refuses the call.
pub fn checked(addrs: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, Refused> {
    if addrs.is_empty() || addrs.iter().any(|a| !public(a.ip())) {
        return Err("lookup: the host does not resolve to public addresses".into());
    }
    Ok(addrs)
}

/// The resolver of the guarded client: the system's answer, checked.
pub(crate) struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            Ok(Box::new(checked(found)?.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_pass() {
        for ok in ["9.9.9.9", "172.32.0.1", "100.128.0.1", "2620:fe::9"] {
            assert!(public(ok.parse().unwrap()), "{ok}");
        }
        for bad in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "192.0.0.8",
            "192.0.2.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:9.9.9.9",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "64:ff9b::a00:1",
            "2001:db8::1",
            "2001:0:1::1",
            "2002:7f00:1::1",
        ] {
            assert!(!public(bad.parse().unwrap()), "{bad} is not public");
        }
    }

    #[test]
    fn one_internal_address_refuses_the_name() {
        let at = |ip: &str| SocketAddr::new(ip.parse().unwrap(), 0);
        assert!(checked(vec![at("9.9.9.9")]).is_ok());
        assert!(
            checked(vec![at("9.9.9.9"), at("10.0.0.1")]).is_err(),
            "a mixed answer"
        );
        assert!(checked(vec![]).is_err(), "no address");
    }

    #[tokio::test]
    async fn the_resolver_refuses_this_machine() {
        let r = PublicOnly.resolve("localhost".parse().unwrap()).await;
        assert!(r.is_err(), "localhost resolves to loopback");
    }
}
