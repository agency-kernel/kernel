// Hooks both renderers of `filter-panel@1` share.
import { useEffect, useState } from 'react';
import type { EntityMeta } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';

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
  }, [entity]);
  return m;
}
