// `media-card@1`'s data hook, shared by the web and native renderers: the rows as cards (only loadable addresses kept)
// and the status labels from the entity metadata. `assets: false` (native) loads no pack asset: an app on a device
// has no base to resolve `asset_base` against, so those cards show the "Not shown" note.
import { useEffect, useState } from 'react';
import type { Row } from '@s4/runtime';
import { useBinding, type RenderCtx } from '@s4/runtime/host';
import { useEntityMeta } from '../filter-panel/hooks.ts';
import { cardsOf, type Card, type MediaFields } from './logic.ts';

export function useCards(node: any, ctx: RenderCtx, opts: { assets?: boolean } = {}) {
  const p = node.props;
  const f: MediaFields | undefined = p.fields;
  const meta = useEntityMeta(ctx, p.query);
  const { res, loading } = useBinding(p, ctx);
  const cards = f ? cardsOf((res.rows ?? []) as Row[], f, { hosts: p.hosts, assetBase: opts.assets === false ? undefined : p.asset_base, videoKinds: p.video_kinds }) : [];
  const statusLabel = (s: string) => meta?.states.find((x) => x.value === s)?.label ?? s;
  const entity: string | undefined = (ctx.api as any)?.queries?.[p.query]?.entity;
  const at = (c: Card): PictureAt | null => (c.picture !== null && entity && f?.picture ? { entity, id: c.id, field: f.picture, digest: c.picture } : null);
  return { ok: !!f, loading, cards: cards.map((c) => ({ ...c, at: at(c) })), statusLabel };
}

export type PictureAt = { entity: string; id: string; field: string; digest: string };

/** An uploaded picture's bytes, read with the person's own sign-in once `on` (there is no public address): null while
 *  it loads, `false` when it cannot be read. A new upload has another digest, so it is read again. */
export function usePicture(ctx: RenderCtx, at: PictureAt, on = true): Blob | null | false {
  const [got, setGot] = useState<Blob | null | false>(null);
  const api = ctx.api as any;
  const { entity, id, field, digest } = at;
  useEffect(() => {
    if (!on) return;
    let live = true;
    setGot(null);
    api.getFile(entity, id, field).then(
      (r: { ok: true; blob: Blob } | { ok: false }) => live && setGot(r.ok ? r.blob : false),
      () => live && setGot(false),
    );
    return () => void (live = false);
  }, [api, entity, id, field, digest, on]);
  return got;
}
