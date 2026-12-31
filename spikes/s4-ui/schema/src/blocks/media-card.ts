// `media-card@1` (gap G100): one list's rows as image and video cards: a thumbnail, a play affordance for a video, a
// caption (also the image's alt text) and a status badge, from fields named in config. A row's address is
// loaded only when it is an https URL on a host the block lists (`hosts`: exact names, no user info, no port other
// than the default) or, on the web, a pack asset path (`asset:<path>`, resolved under `asset_base` relative to the
// page; native loads no asset: a device has no base for it); any other address loads nothing and the card says so.
// A row with no address may hold an uploaded picture (`fields.picture`, a file field: ADR 031): it is read as the person
// signed in, from the platform alone. Pictures are uploaded in the record's own form, not here.
// Prototype against the planned F0-a layout: shared types are passed in until the schema split lands.
import { z } from 'zod';

/** A host the cards may load from: a plain DNS name, lowercase, no port, no trailing dot. */
export const MEDIA_HOST = /^(?=.{1,253}$)[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+$/;
/** Where pack assets are served from on the client: a relative path (no scheme, no `..`, no leading `/`). */
export const MEDIA_ASSET_BASE = /^(?!\/)(?!.*\.\.)[a-z0-9_./-]*\/$/;

export function mediaCardProps(t: { Label: z.ZodTypeAny; QueryRef: z.ZodTypeAny; Args: z.ZodTypeAny }) {
  return z
    .object({
      /** A records list whose rows are media items. */
      query: t.QueryRef,
      args: t.Args.optional(),
      title: t.Label.optional(),
      /** The row's address, caption and, optionally, uploaded picture (a file field), kind and status fields. */
      fields: z.object({ url: z.string(), caption: z.string(), picture: z.string().optional(), kind: z.string().optional(), status: z.string().optional() }).strict(),
      /** Values of the kind field that are videos (default: `video`); every other row is an image. */
      video_kinds: z.array(z.string()).min(1).max(10).optional(),
      /** Hosts https addresses may be loaded from (none: only pack assets). */
      hosts: z.array(z.string().regex(MEDIA_HOST)).max(20).optional(),
      /** The client path pack assets are served under (`asset:<path>` loads `<asset_base><path>`); none: assets are not loaded. */
      asset_base: z.string().max(200).regex(MEDIA_ASSET_BASE).optional(),
    })
    .strict();
}
