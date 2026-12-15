// Host names as checks compare them. A DNS name with one trailing dot (`example.test.`) is the same host as without
// it (`localhost.` resolves to loopback), and the WHATWG URL parser keeps that dot in `hostname`. An allow-list
// compares by `hostKey` (the build's link_hosts checks: same verdict as no dot) and the deny-list is `localOrIp`, so a
// trailing dot never bypasses a check (wall checklist, "Known misses": host checks). The media block goes further and
// refuses a trailing dot outright, as kernel D11's `https_or_asset` does.

/**
 * The key an allow-list compares: the parsed hostname without one trailing dot. Only one: `example.test..` (an
 * empty label) stays different from every declared name, so it is refused rather than matched.
 */
export function hostKey(hostname: string): string {
  return hostname.endsWith('.') ? hostname.slice(0, -1) : hostname;
}

/**
 * An IP literal or a loopback name, as the WHATWG URL parser leaves a hostname: it normalises every IPv4 spelling
 * (`0x7f.1`, `2130706433`, octal) to dotted decimal and brackets IPv6, so these two tests are the whole check. Every
 * trailing dot is ignored (a deny-list fails closed: `localhost..` is still localhost here). The build (declared
 * hosts) and the renderer (row URLs) share this one predicate.
 */
export function localOrIp(hostname: string): boolean {
  const h = hostname.replace(/\.+$/, '');
  if (h.startsWith('[') || /^\d+\.\d+\.\d+\.\d+$/.test(h)) return true;
  return h === 'localhost' || h.endsWith('.localhost');
}

