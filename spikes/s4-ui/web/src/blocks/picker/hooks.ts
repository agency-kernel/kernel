// What a picker with a declared source does by itself (ADR 035), on both renderers: it chooses the only option left once
// its parents are set, and drops from a list what no longer fits a changed parent. Each is asked once per state of the
// parents; the answer of an earlier state is ignored.
import { useEffect, useRef, useState } from 'react';
import { interpolate, refusalParams, type EntityMeta, type RecordsApi, type Row, type Suggestion } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { addedRecord, keptArgs, likeArgs, onlyArgs, optionText, sameText, sourceOf } from './logic.ts';

type Given = {
  m: unknown;
  /** The picker's records query. */
  query: string;
  target: EntityMeta | null;
  /** The form's values, the parents among them. */
  values: Record<string, unknown>;
  ctx: RenderCtx;
  /** The user is filling this in (a create, or a parent they changed): a record opened as it is stays as it is. */
  filling: boolean;
};

const parents = (m: unknown, values: Record<string, unknown>) => JSON.stringify((sourceOf(m)?.depends ?? []).map((d) => (d.on === undefined ? null : (values[d.on] ?? null))));

/** Reads `args` once per `key`; `then` gets the rows, unless the state moved on or the read failed. */
function useOnce(g: Given, key: string | null, args: () => Record<string, string> | null, then: (rows: Row[]) => void) {
  const latest = useRef(then);
  latest.current = then;
  useEffect(() => {
    const a = key === null || g.ctx.api.kind !== 'records' ? null : args();
    if (!a) return;
    let on = true;
    (g.ctx.api as RecordsApi)
      .query(g.query, a)
      .then((r) => on && !r.error && latest.current(r.rows as Row[]))
      .catch(() => undefined); // the server's preview still names what does not fit
    return () => {
      on = false;
    };
  }, [key, g.query, g.target]);
}

export function useOnlyOption(g: Given, value: unknown, choose: (r: Row) => void) {
  const s = sourceOf(g.m);
  const open = g.filling && (value === undefined || value === null || value === '');
  useOnce(g, open && s?.auto_select ? parents(g.m, g.values) : null, () => onlyArgs(s, value, g.values, g.target), (rows) => rows.length === 1 && choose(rows[0]));
}

export function usePruned(g: Given, ids: string[], keep: (ids: string[]) => void) {
  const s = sourceOf(g.m);
  const key = parents(g.m, g.values);
  const first = useRef(key);
  const moved = g.filling && !!s?.depends.length && key !== first.current && ids.length > 0;
  // Nothing can fit (an emptied parent): cleared without asking.
  const none = moved && g.target !== null && keptArgs(s!, g.values, g.target, ids) === null;
  useEffect(() => {
    if (none) keep([]);
  }, [none]);
  // The answer is about the ids it was asked for: one chosen meanwhile is not in it, and stays.
  const asked = useRef<string[]>([]);
  useOnce(g, moved && !none ? key : null, () => ((asked.current = ids), keptArgs(s!, g.values, g.target, ids)), (rows) => {
    const fit = new Set(rows.map((r) => String(r.id)));
    const left = ids.filter((x) => fit.has(x) || !asked.current.includes(x));
    if (left.length !== ids.length) keep(left);
  });
}

/** Adding what was typed to the list (`picker.create`): `offer` while the text is new to the options shown; `add` looks
 *  once more, archived entries included, then creates it and chooses it. `note` says why it did not. */
export function useAdded(g: Given, create: { command: string; field: string } | undefined, typed: string, shown: string[], choose: (r: Row, text: string) => void) {
  const [state, setState] = useState<{ of: string; note?: string }>();
  const s = sourceOf(g.m);
  const text = typed.trim();
  const rec = create && text ? addedRecord(s, g.values, create.field, text) : null;
  const busy = state?.of === text && state.note === undefined;
  const add = async () => {
    if (!create || !rec || busy) return;
    setState({ of: text });
    const say = (note: string) => setState({ of: text, note });
    const failed = () => say(g.ctx.s('picker.add_failed', 'Could not be added.'));
    try {
      const api = g.ctx.api as RecordsApi;
      // Every page of the entries that hold these words: the one that is these words may be on any of them.
      let same: string | undefined;
      for (let read = 0, more = true; more && same === undefined; ) {
        const like = await api.query(g.query, { ...likeArgs(s, g.values, g.target, text), offset: String(read) });
        if (like.error) return failed();
        same = (like.rows as Row[]).map((r) => optionText(s, g.target, r, g.ctx.locale)).find((x) => sameText(x, text));
        read += like.rows.length;
        more = like.rows.length > 0 && read < (like.total ?? 0);
      }
      if (same !== undefined) return say(interpolate(g.ctx.s('picker.exists', 'Already in the list: {label}'), { label: same }));
      const r = await api.command(create.command, {}, rec);
      if (r.ok && r.record) return (setState(undefined), choose(r.record, optionText(s, g.target, r.record, g.ctx.locale)));
      const e = r.ok ? undefined : r.error;
      if (!e) return failed();
      say(interpolate(g.ctx.s(`reason.${e.code}`, g.target?.messages?.[`reason.${e.code}`] ?? e.code), refusalParams(g.target, create.command, e.params as Record<string, string>)));
    } catch {
      failed();
    }
  };
  return { offer: !!rec && !shown.some((x) => sameText(x, text)), text, note: state?.of === text ? state.note : undefined, add };
}

/** Wait after the last letter before an outside lookup is asked (each one counts against the person's limit). */
const LOOKUP_DEBOUNCE_MS = 300;

/** The suggestions for `text` while `asking`; the answer for an earlier text is dropped. The server decides whether the
 *  text is long enough and the lookup on: without an answer the field is a plain text field. */
export function useSuggestions(ctx: RenderCtx, connector: string | undefined, text: string, asking: boolean): Suggestion[] {
  const [items, setItems] = useState<Suggestion[]>([]);
  useEffect(() => {
    setItems([]);
    if (!connector || !asking || !text.trim() || ctx.api.kind !== 'records') return;
    let on = true;
    const t = setTimeout(() => void (ctx.api as RecordsApi).lookup(connector, text).then((r) => on && setItems(r)), LOOKUP_DEBOUNCE_MS);
    return () => {
      on = false;
      clearTimeout(t);
    };
  }, [connector, text, asking]);
  return items;
}
