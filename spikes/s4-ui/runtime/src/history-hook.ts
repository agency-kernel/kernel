import { useEffect, useState } from 'react';
import { displayOf, type RecordsApi } from './records.ts';

/** The names of records (`nameKey`), read as the caller, each once per API; null for one with no name to show. */
export function useRecordNames(api: { kind: string }, keys: string[]): Record<string, string | null> {
  const [names, setNames] = useState<Record<string, string | null>>({});
  const wanted = keys.filter((k) => !(k in names)).join(' ');
  useEffect(() => {
    if (!wanted || api.kind !== 'records') return;
    let live = true;
    const a = api as RecordsApi;
    const name = async (key: string): Promise<[string, string | null]> => {
      const [entity, id] = key.split('/');
      const [meta, row] = await Promise.all([a.meta(entity), a.related(entity, { id })]);
      return [key, (meta?.display && row && displayOf(meta.display, row)) || null];
    };
    void Promise.all(wanted.split(' ').map((k) => name(k).catch((): [string, null] => [k, null]))).then((l) => live && setNames((n) => ({ ...n, ...Object.fromEntries(l) })));
    return () => {
      live = false;
    };
  }, [api, wanted]);
  return names;
}
