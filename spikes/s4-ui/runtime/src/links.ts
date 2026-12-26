// Links whose target a server route gives (`link_from` actions, G11): the URL is data, so it is checked here, on the
// client, against the hosts the tenant allows, every time it is shown. Pure: the renderer only draws what passes.

/** `allowedLink`, or a path of the server at `origin`, the one whose route gave the link. The parsed URL decides, not
 * the text: `//host`, `/\\host` and `/<tab>/host` start with a slash and name another host. */
export function serverLink(href: unknown, hosts: readonly string[], origin: string): string | null {
  if (typeof href !== 'string' || !href.startsWith('/') || !URL.canParse(href, origin)) return allowedLink(href, hosts);
  const u = new URL(href, origin);
  return u.origin === origin && !u.username ? u.href : null;
}

/** Hosts a plain-http link may name: the machine the browser runs on (the demo machine's local pages). */
const LOOPBACK = new Set(['127.0.0.1', 'localhost', '[::1]']);

/**
 * The URL to offer, or null: an absolute https URL (http only to a loopback host), with no user part, whose host
 * (without port) is one of `hosts`. Anything else (not a string, relative, `javascript:`, another host) offers no link.
 */
export function allowedLink(href: unknown, hosts: readonly string[]): string | null {
  if (typeof href !== 'string' || href === '') return null;
  let u: URL;
  try {
    u = new URL(href);
  } catch {
    return null;
  }
  if (u.username || u.password) return null;
  const scheme = u.protocol === 'https:' || (u.protocol === 'http:' && LOOPBACK.has(u.hostname));
  return scheme && hosts.includes(u.hostname) ? u.href : null;
}
