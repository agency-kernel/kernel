# Findings: fix/signin-nits

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns as the tables there.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| signin-7 | Review of the walls (kernel#27 nits): a client-address value that was not an IP address became a limiter key of its own, so a misconfigured header let a client vary it freely; an IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) was keyed by its /64, not as the IPv4 client it is; the limiter's eviction was described as "oldest windows" while it drops expired windows first and then the oldest live window | Only an IP address is a client address (anything else is refused like a missing one, `edge.client_address_missing`); addresses are canonicalised (`IpAddr::to_canonical`) before keying; at the key bound the limiter drops expired windows, then evicts the oldest live window, and an evicted key starts a fresh window | unit `only_an_ip_address_is_a_client_address_and_mapped_ipv4_is_ipv4`; `signin.rs` `a_redeem_without_a_client_address_is_refused_not_pooled` (a non-IP last value); mutations `signin-address-ip-only` (replaces `signin-address-missing-refused`: the IP check now refuses an empty value too, so the separate empty check went), `signin-address-mapped-ipv4` | 006, 026 | enforced |
