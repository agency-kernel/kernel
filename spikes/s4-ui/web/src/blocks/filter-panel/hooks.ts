// Hooks both renderers of `filter-panel@1` share.
import { useEffect, useMemo, useState } from 'react';
import { displayOf, relabelMeta, type EntityMeta } from '@s4/runtime';
import { readTick, type RenderCtx } from '@s4/runtime/host';
import { targetNode, valuesFilter, type PanelField } from './logic.ts';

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

/** The entity of the list a panel filters (its first target's query), for the records API only. */
export function targetEntity(ctx: RenderCtx, target: string | undefined): string | undefined {
  const a: any = ctx.api;
  const node = target ? targetNode(ctx.doc.root, target) : undefined;
  const q = typeof node?.props?.query === 'string' ? node.props.query : undefined;
  return a?.kind === 'records' && q ? a.queries?.[q]?.entity : undefined;
}

/** The metadata of the panel's target list, worded as that list words its values (G-PCA-21: its `option_labels`). */
export function useTargetMeta(ctx: RenderCtx, target: string | undefined): EntityMeta | null {
  const node = target ? targetNode(ctx.doc.root, target) : undefined;
  const meta = useEntityMeta(ctx, typeof node?.props?.query === 'string' ? node.props.query : undefined);
  const labels = node?.props?.option_labels;
  return useMemo(() => relabelMeta(meta, labels), [meta, labels]);
}

/** k-filter-ui: the metadata of the linked records whose fields a served filter names (ADR 039 decision 6), by entity. */
export function useLinkedMetas(ctx: RenderCtx, fields: readonly PanelField[]): { metas: Map<string, EntityMeta>; settled: boolean } {
  const a: any = ctx.api;
  const want = [...new Set(fields.map((f) => f.served?.entity).filter((e): e is string => !!e))].sort().join(',');
  // `settled` once every read has answered, a failed one too: the defaults wait for it, never for one that failed
  const [m, setM] = useState<{ want: string; metas: Map<string, EntityMeta> }>({ want: '', metas: new Map() });
  useEffect(() => {
    let on = true;
    if (a?.kind !== 'records' || !want) return;
    Promise.all(want.split(',').map(async (e) => [e, await a.meta(e).catch(() => null)] as const)).then((got) => on && setM({ want, metas: new Map(got.filter((x): x is [string, EntityMeta] => !!x[1])) }));
    return () => {
      on = false;
    };
  }, [want, readTick(ctx)]);
  return { metas: m.metas, settled: !want || m.want === want };
}

/** The metadata that describes a field of the panel: a linked record's for a field of one, else the list's. */
export const metaFor = (f: PanelField, list: EntityMeta | null, linked: Map<string, EntityMeta>): EntityMeta | null => (f.served?.entity ? (linked.get(f.served.entity) ?? null) : list);

/** k-filter-ui: a served filter's choices read from the server (`/v1/records/{entity}/values`), for the list the panel
 *  filters: null while they are read, when they are not read from the server, or when they could not be read. */
export function useServedValues(ctx: RenderCtx, entity: string | undefined, f: PanelField, need: boolean, holds: string[] = [], ref: string | null = null): { value: string; label: string }[] | null {
  const a: any = ctx.api;
  const filter = valuesFilter(f);
  type V = { value: string; label: string };
  const [got, setGot] = useState<{ key: string; values: V[] } | null>(null);
  const key = `${entity}|${f.field}|${filter ?? ''}`;
  useEffect(() => {
    let on = true;
    if (!need || !entity || a?.kind !== 'records' || typeof a.values !== 'function') return;
    a.values(entity, f.field, { filter }).then((r: { values: V[] } | null) => on && r && setGot({ key, values: r.values }));
    return () => {
      on = false;
    };
  }, [key, need, readTick(ctx)]);
  // a value the widget holds (a default, a kept choice) past the values read is read by itself, so it shows by name
  const values = need && got?.key === key ? got.values : null;
  const missing = values ? holds.filter((h) => !values.some((x) => x.value === h)) : [];
  const want = missing.join('\u0000');
  const [extra, setExtra] = useState<{ key: string; values: V[] } | null>(null);
  useEffect(() => {
    let on = true;
    if (!want || !entity) return;
    a.values(entity, f.field, { filter: JSON.stringify({ field: f.field, op: 'in', values: missing }) }).then((r: { values: V[] } | null) => on && r && setExtra({ key: `${key}|${want}`, values: r.values }));
    return () => {
      on = false;
    };
  }, [key, want]);
  const extraIn = !!extra && extra.key === `${key}|${want}`;
  const more = extraIn ? extra!.values.filter((x) => !values!.some((y) => y.value === x.value)) : [];
  // review #452, 1: a held record that no row holds is named from the record itself, read by its id, never shown by
  // its id: "…" while it is read, a plain word when it cannot be
  const unheld = ref && extraIn ? missing.filter((h) => !more.some((x) => x.value === h)) : [];
  const ask = unheld.join('\u0000');
  const [named, setNamed] = useState<{ key: string; names: Map<string, string | null> } | null>(null);
  useEffect(() => {
    let on = true;
    if (!ask || !ref || typeof a?.related !== 'function') return;
    Promise.all([a.meta(ref).catch(() => null), ...unheld.map((id) => a.related(ref, { id }).catch(() => undefined))]).then(([m, ...recs]: any[]) => {
      if (!on) return;
      const names = new Map<string, string | null>(unheld.map((id, i) => [id, recs[i] && m?.display ? displayOf(m.display, recs[i]) || null : null]));
      setNamed({ key: `${key}|${ask}`, names });
    });
    return () => {
      on = false;
    };
  }, [key, ask, ref]);
  if (!values) return null;
  if (!ref) return more.length ? [...values, ...more] : values;
  const namesIn = named && named.key === `${key}|${ask}` ? named.names : null;
  const wait = ctx.s('filter.panel.naming', '…');
  const word = ctx.s('filter.panel.unnamed', 'A record not found');
  // a held record still being read is drawn by a word, so its id never shows
  const pending = extraIn ? [] : missing.map((h) => ({ value: h, label: wait }));
  const kept = unheld.map((h) => ({ value: h, label: namesIn ? (namesIn.get(h) ?? word) : wait }));
  return [...values, ...more, ...pending, ...kept];
}
