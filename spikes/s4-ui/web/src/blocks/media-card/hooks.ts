// `media-card@1`'s data hook, shared by the web and native renderers: the rows as cards (only loadable addresses kept)
// and the status labels from the entity metadata. `assets: false` (native) loads no pack asset: an app on a device
// has no base to resolve `asset_base` against, so those cards show the "Not shown" note.
import type { Row } from '@s4/runtime';
import { useBinding, type RenderCtx } from '@s4/runtime/host';
import { useEntityMeta } from '../filter-panel/hooks.ts';
import { cardsOf, type MediaFields } from './logic.ts';

export function useCards(node: any, ctx: RenderCtx, opts: { assets?: boolean } = {}) {
  const p = node.props;
  const f: MediaFields | undefined = p.fields;
  const meta = useEntityMeta(ctx, p.query);
  const { res, loading } = useBinding(p, ctx);
  const cards = f ? cardsOf((res.rows ?? []) as Row[], f, { hosts: p.hosts, assetBase: opts.assets === false ? undefined : p.asset_base, videoKinds: p.video_kinds }) : [];
  const statusLabel = (s: string) => meta?.states.find((x) => x.value === s)?.label ?? s;
  return { ok: !!f, loading, cards, statusLabel };
}
