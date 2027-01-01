// Hooks both renderers of `filter-panel@1` share.
import { useEffect, useMemo, useRef, useState } from 'react';
import { displayOf, relabelMeta, stateKey, stateOfTable, tableFilter, type EntityMeta, type RecordsApi, type Term, type ValueInUse } from '@s4/runtime';
import type { ReasonCode } from '@s4/schema';
import { bindingArgs, readTick, type RenderCtx } from '@s4/runtime/host';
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

/** Typed letters are sent once the reader pauses. */
const FIND_WAIT_MS = 300;

/** The choices of a `values` widget over the list `target`: read when it is `open`, again when the words or the filter
 * beside it change (`others`), the most used first. `known` keeps every name read, for the values chosen. */
export function useValuesInUse(ctx: RenderCtx, target: string | undefined, field: string, others: string, open: boolean, find: string) {
  const node = target ? targetNode(ctx.doc.root, target) : undefined;
  // the list as it stands: its own arguments, its tab, the page's period and the panel's other fields
  const beside = target ? tableFilter({ ...stateOfTable(ctx.doc.root, target, ctx.state, ctx.scope.params as Record<string, string>), [stateKey.filter(target)]: others }, target) : '';
  const args = node ? bindingArgs(node.props, ctx, { filter: beside }) : null;
  // read again with the list itself: a refresh names the list, never this panel, which reads no query of its own
  const tick = readTick({ ...ctx, nodeTick: ctx.ticks?.[target ?? ''] });
  const key = JSON.stringify([node?.props.query, field, args, tick]);
  const [st, setSt] = useState<{ items: ValueInUse[]; more: boolean; error?: ReasonCode; loading: boolean }>({ items: [], more: false, loading: false });
  const known = useRef<Record<string, string>>({});
  const asked = useRef(0);
  const read = async (offset: number, before: ValueInUse[]) => {
    if (!node || !args) return;
    const mine = ++asked.current;
    setSt((x) => ({ ...x, loading: true }));
    const r = await (ctx.api as RecordsApi).valuesInUse(node.props.query, field, args, { find: find.trim(), offset });
    // a later question was asked: its answer is the one shown
    if (mine !== asked.current) return;
    if (!r.ok) return setSt((x) => ({ ...x, loading: false, error: r.error }));
    for (const v of r.items) if (v.label !== null) known.current[v.value] = v.label;
    setSt({ items: [...before, ...r.items.filter((v) => !before.some((b) => b.value === v.value))], more: r.more, loading: false });
  };
  const typed = useRef(find);
  useEffect(() => {
    if (!open) return;
    const wait = typed.current === find ? 0 : FIND_WAIT_MS;
    typed.current = find;
    const timer = setTimeout(() => void read(0, []), wait);
    return () => {
      clearTimeout(timer);
      asked.current++;
    };
  }, [open, key, find.trim()]);
  return { ...st, known: known.current, next: () => void read(st.items.length, st.items) };
}

/** What a `values` widget says instead of, or above, its choices: a refusal in words, that it is loading, or that
 * nothing matches. */
export function valuesNote(ctx: RenderCtx, r: { items: ValueInUse[]; error?: ReasonCode; loading: boolean }): string {
  if (r.error?.code === 'filter.find_too_short') return ctx.s('filter.values.short', 'Type at least {min} letters').replace('{min}', r.error.params.min ?? '');
  if (r.error) return ctx.s('filter.values.failed', 'The choices could not be read. Try again.');
  if (r.loading) return ctx.s('filter.values.loading', 'Loading…');
  return r.items.length ? '' : ctx.s('filter.values.none', 'No value found');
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
 *  filters. `read`: null while they are read, when they are not read from the server, or when they could not be read
 *  (`failed`). `held`: for a linked filter, what it holds, named, drawn while its choices are read or when they could
 *  not be (review #454, 4). */
export function useServedValues(
  ctx: RenderCtx,
  entity: string | undefined,
  f: PanelField,
  need: boolean,
  holds: string[] = [],
  by: Term | null = null,
  ref: string | null = null,
): { read: { value: string; label: string }[] | null; held: { value: string; label: string }[]; failed: boolean } {
  const a: any = ctx.api;
  // a linked filter's choices are read under its parent's value
  const filter = valuesFilter(f, by);
  type V = { value: string; label: string };
  const [got, setGot] = useState<{ key: string; values: V[] | null } | null>(null);
  const key = `${entity}|${f.field}|${filter ?? ''}`;
  useEffect(() => {
    let on = true;
    if (!need || !entity || a?.kind !== 'records' || typeof a.values !== 'function') return;
    // review #469, 1: a read that fails keeps the values read before under the same key; none read: failed
    a.values(entity, f.field, { filter }).then((r: { values: V[] } | null) => on && setGot((g) => (r ? { key, values: r.values } : g?.key === key && g.values ? g : { key, values: null })));
    return () => {
      on = false;
    };
  }, [key, need, readTick(ctx)]);
  // a value the widget holds (a default, a kept choice) past the values read is read by itself, so it shows by name
  const done = need && got?.key === key;
  const values = done ? got!.values : null;
  const failed = done && values === null;
  // a linked filter reads what it holds by itself while its choices are read and when they could not be, so the value
  // that filters the list is drawn
  const missing = values ? holds.filter((h) => !values.some((x) => x.value === h)) : need && (by || failed) ? holds : [];
  const want = missing.join('\u0000');
  const [extra, setExtra] = useState<{ key: string; values: V[] } | null>(null);
  useEffect(() => {
    let on = true;
    if (!want || !entity) return;
    // review #469, 3: a read that fails is kept as none found, so a held record is then named from the record itself
    a.values(entity, f.field, { filter: JSON.stringify({ field: f.field, op: 'in', values: missing }) }).then((r: { values: V[] } | null) => on && setExtra({ key: `${key}|${want}`, values: r ? r.values : [] }));
    return () => {
      on = false;
    };
  }, [key, want]);
  const extraIn = !!extra && extra.key === `${key}|${want}`;
  const more = extraIn ? extra!.values.filter((x) => !(values ?? []).some((y) => y.value === x.value)) : [];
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
  if (!ref) {
    const words = [...more, ...missing.filter((h) => !more.some((x) => x.value === h)).map((h) => ({ value: h, label: h }))];
    return { read: values && more.length ? [...values, ...more] : values, held: words, failed };
  }
  const namesIn = named && named.key === `${key}|${ask}` ? named.names : null;
  const wait = ctx.s('filter.panel.naming', '…');
  const word = ctx.s('filter.panel.unnamed', 'A record not found');
  // a held record still being read is drawn by a word, so its id never shows
  const pending = extraIn ? [] : missing.map((h) => ({ value: h, label: wait }));
  const kept = unheld.map((h) => ({ value: h, label: namesIn ? (namesIn.get(h) ?? word) : wait }));
  const heldNamed = [...more, ...pending, ...kept];
  return { read: values ? [...values, ...heldNamed] : null, held: heldNamed, failed };
}
