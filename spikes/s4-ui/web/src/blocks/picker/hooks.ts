// What a picker with a declared source does by itself (ADR 035), on both renderers: it chooses the only option left once
// its parents are set, and drops from a list what no longer fits a changed parent. Each is asked once per state of the
// parents; the answer of an earlier state is ignored.
import { useEffect, useRef } from 'react';
import type { EntityMeta, RecordsApi, Row } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { keptArgs, onlyArgs, sourceOf } from './logic.ts';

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
