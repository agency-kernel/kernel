// Hooks both renderers of `filter-panel@1` share.
import { useEffect, useMemo, useState } from 'react';
import { relabelMeta, type EntityMeta } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { targetNode } from './logic.ts';

/** The entity metadata of a query's entity (fields, operators, spans), from the records API; null elsewhere. */
export function useEntityMeta(ctx: RenderCtx, query: string | undefined): EntityMeta | null {
  const a: any = ctx.api;
  const entity: string | undefined = a?.kind === 'records' && query ? a.queries?.[query]?.entity : undefined;
  const [m, setM] = useState<EntityMeta | null>(null);
  useEffect(() => {
    let on = true;
    if (entity) a.meta(entity).then((x: EntityMeta | null) => on && setM(x));
    return () => {
      on = false;
    };
  }, [entity, ctx.tick]);
  return m;
}

/** The metadata of the panel's target list, worded as that list words its values (G-PCA-21: its `option_labels`). */
export function useTargetMeta(ctx: RenderCtx, target: string | undefined): EntityMeta | null {
  const node = target ? targetNode(ctx.doc.root, target) : undefined;
  const meta = useEntityMeta(ctx, typeof node?.props?.query === 'string' ? node.props.query : undefined);
  const labels = node?.props?.option_labels;
  return useMemo(() => relabelMeta(meta, labels), [meta, labels]);
}
