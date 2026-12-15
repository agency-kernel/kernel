// `media@1` (back-office block B7): the rows of a list as media cards (title, description, thumbnail) or as a
// gallery of thumbnails. A row's URL follows kernel D11's `https_or_asset` format (`HTTPS_OR_ASSET`), on a declared
// host, and never a `*.localhost` name; anything else shows as plain text, with no link and no image. Media render only as an image (`img`, no referrer) or a link, never in a frame, a video element or a CSS
// background. The build checks every declared host against the tenant's `link_hosts` (role `host`, read by the
// generic walk, `ui.link.not_allowed`). Prototype against the planned F0-a layout: shared types are passed in until the split lands.
import { z } from 'zod';
import { IconName, role } from '../common.ts';
import { localOrIp } from '../hosts.ts';

export const MEDIA_VARIANTS = ['cards', 'gallery'] as const;
export const MEDIA_MAX_HOSTS = 20;
/**
 * Kernel D11's core format `https_or_asset` (`manifest::FORMATS`, served as a field's `format_pattern`), verbatim: a
 * row's address is either `https://` and a lowercase DNS name whose last label starts with a letter (no IP literal,
 * hex forms included; no bare `localhost`, port, user info or trailing dot), then a path without `@`, whitespace,
 * quotes, parentheses or backslashes; or `asset:` and a relative path of `[a-z0-9_-]` names joined by single dots and
 * slashes (no `..`, no leading `/`, no scheme or host). The renderer refuses anything else.
 */
export const HTTPS_OR_ASSET = String.raw`^(https://[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z][a-z0-9-]*(/[A-Za-z0-9._~%!$&*+,;=:/?#-]*)?|asset:[a-z0-9_-]+(\.[a-z0-9_-]+)*(/[a-z0-9_-]+(\.[a-z0-9_-]+)*)*)$`;
export const MEDIA_ADDRESS = new RegExp(HTTPS_OR_ASSET);
/** A declared host: the D11 host shape (dotted labels of [a-z0-9-], the last one starting with a letter, no empty
 *  label, no trailing dot), and no label starting or ending with `-`. */
export const MEDIA_LINK_HOST = /^([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z]([a-z0-9-]*[a-z0-9])?$/;

/** A declared host as the parser reads it, or null when it is not a plain DNS name (then it is refused). */
function parsedHost(h: string): string | null {
  try {
    return new URL(`https://${h}/`).hostname;
  } catch {
    return null;
  }
}

export function mediaProps(t: { Label: z.ZodTypeAny; QueryRef: z.ZodTypeAny; Args: z.ZodTypeAny }) {
  return z
    .object({
      query: t.QueryRef,
      args: t.Args.optional(),
      title: t.Label.optional(),
      /** The row's link and caption, and optionally its description and thumbnail (both URLs follow `hosts`). */
      fields: z.object({ url: z.string(), title: z.string(), description: z.string().optional(), thumbnail: z.string().optional() }).strict(),
      variant: z.enum(MEDIA_VARIANTS).optional(),
      /** Hosts a link or thumbnail may point to (https only), a subset of the tenant's `link_hosts`. */
      hosts: z
        .array(
          role(
            z
              .string()
              .regex(MEDIA_LINK_HOST)
              .refine((h) => {
                const p = parsedHost(h);
                return p !== null && !localOrIp(p);
              }, 'a host name, not an IP literal or localhost'),
            'host',
          ),
        )
        .max(MEDIA_MAX_HOSTS)
        .optional(),
      /** Registry icon shown on a card without a thumbnail; unknown draws nothing. */
      icon: IconName.optional(),
    })
    .strict();
}
