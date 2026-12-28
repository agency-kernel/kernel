// The form rules of a records form, for both renderers (ADR 033): reads the related records the conditions need, as the
// ordinary records API serves them to this reader, and gives each field's state for the values at hand.
import { useEffect, useRef, useState } from 'react';
import { drawnValues, formRecord, shutStates, formStates, relationLookups, type FieldState } from './form-rules.ts';
import type { EntityMeta, RecordsApi } from './records.ts';
import { localDay } from './core.ts';

export type FormRules = {
  /** The states for the values drawn. */
  states: Record<string, FieldState>;
  /** The states for the latest values: a handler never reads a render's copy. */
  of(values: Record<string, unknown>): Record<string, FieldState>;
  /** Changes when a related record arrived, so the form previews again. */
  known: number;
};

/** `stored`: the record edited (`{}` while it is read), null on a create. `command`: the one the form runs. `shut`: the
 *  fields its reader may not change on this record, whatever the rules say. */
export function useFormRules(meta: EntityMeta | null, values: Record<string, unknown>, api: Pick<RecordsApi, 'related' | 'meta'>, stored: Record<string, unknown> | null, command?: string, shut: string[] = []): FormRules {
  const [known, setKnown] = useState(0);
  const cache = useRef(new Map<string, Record<string, unknown> | null>());
  /** The states of `v`, the related records being those `by` points at. */
  const statesBy = (v: Record<string, unknown>, by: Record<string, unknown>) => {
    const related: Record<string, Record<string, unknown> | null> = {};
    for (const l of relationLookups(meta, by)) {
      const row = l.equals ? cache.current.get(JSON.stringify([l.entity, l.equals])) : null;
      if (row !== undefined) related[l.name] = row;
    }
    const now = new Date();
    return shutStates(formStates(meta, v, { related, now, today: localDay(now, meta?.form?.time_zone), ...(stored ? { stored } : { create: true }) }, command), shut, stored ?? {});
  };
  // a locked reference points at the stored record, not at the one chosen before it locked
  const kept = (v: Record<string, unknown>) => drawnValues(v, statesBy(v, v));
  const of = (v: Record<string, unknown>) => statesBy(v, kept(v));
  const lookups = relationLookups(meta, kept(values));
  const wanted = JSON.stringify(lookups);
  useEffect(() => {
    let gone = false;
    for (const l of lookups) {
      const key = JSON.stringify([l.entity, l.equals]);
      if (!l.equals || cache.current.has(key)) continue;
      void Promise.all([api.related(l.entity, l.equals), api.meta(l.entity)])
        .then(([row, m]) => {
          // a failed read (the row or the meta) leaves the relation unknown: the preview decides
          if (row === undefined || !m) return;
          cache.current.set(key, row && formRecord(m, row));
          if (!gone) setKnown((n) => n + 1);
        })
        .catch(() => undefined);
    }
    return () => void (gone = true);
  }, [wanted, api]);
  return { states: of(values), of, known };
}
