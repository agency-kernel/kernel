// RULE-LST-004: a list's search box; with `chips`, Enter keeps a search as a chip and Backspace in an empty box takes the
// last one away. The rules are runtime/src/search-chips.ts.
import { useRef } from 'react';
import { addChip, chipsOf, dropChip, typedOf, typeOver } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { Icon } from '../icons.tsx';

export function ListSearch({ search, q, setQ, ctx }: { search: { label?: string; chips?: boolean }; q: string; setQ: (q: string) => void; ctx: RenderCtx }) {
  const box = useRef<HTMLInputElement>(null);
  const label = search.label ?? ctx.s('table.search', 'Search');
  if (!search.chips) return <input type="search" aria-label={label} placeholder={label} value={q} onChange={(e) => setQ(e.target.value)} />;
  const chips = chipsOf(q);
  const drop = (i: number) => (setQ(dropChip(q, i)), box.current?.focus());
  return (
    <div className="multi-picker search-chips">
      <input
        ref={box}
        type="search"
        aria-label={label}
        placeholder={label}
        value={typedOf(q)}
        onChange={(e) => setQ(typeOver(q, e.target.value))}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing) return;
          if (e.key === 'Enter') (e.preventDefault(), setQ(addChip(q)));
          else if (e.key === 'Backspace' && !typedOf(q) && chips.length) (e.preventDefault(), drop(chips.length - 1));
        }}
      />
      <ul className="mp-chips" aria-label={ctx.s('table.search_chips', 'Searches')}>
        {chips.map((c, i) => (
          <li key={c}>
            <button type="button" className="chip" aria-label={`${ctx.s('table.search_drop', 'Remove search')}: ${c}`} onClick={() => drop(i)}>
              {c} <Icon name="x" />
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
