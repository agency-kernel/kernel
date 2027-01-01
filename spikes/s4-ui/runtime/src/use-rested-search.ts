// The search a list reads with and keeps in its address: typed text counts once it rests, a chip kept or taken away
// (RULE-LST-004) at once, so leaving the page right after it loses nothing.
import { useEffect, useState } from 'react';
import { chipsOf } from './search-chips.ts';

const chips = (q: string) => chipsOf(q).join('\n');

export function useRestedSearch(q: string, ms: number): string {
  const [rested, setRested] = useState(q);
  const now = chips(q) !== chips(rested);
  if (now) setRested(q);
  useEffect(() => {
    const t = setTimeout(() => setRested(q), ms);
    return () => clearTimeout(t);
  }, [q, ms]);
  return now ? q : rested;
}
