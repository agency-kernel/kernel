// Several references in one field (G79): a form field whose picker says `multiple: true` holds a list of ids of its
// target (e.g. reference items of one kind), chosen by searching the picker query (a records list of the target, so
// the choice runs under the caller's view of it) and shown as removable chips. The form sends the list of ids; the
// server checks each one again (visible to the writer, of the field's kind, not repeated). Generic: no entity, kind
// or field is named here.
import { useEffect, useMemo, useRef, useState } from 'react';
import { displayOf, interpolate, type FieldMeta, type Row } from '@s4/runtime';
import { useBinding, type RenderCtx } from '@s4/runtime/host';

/** The ids a value holds: a json list of strings (as the server answers it), else none. */
export function idsOf(v: unknown): string[] {
  const list = typeof v === 'string' && v.trim().startsWith('[') ? safeParse(v) : v;
  return Array.isArray(list) ? list.filter((x): x is string => typeof x === 'string' && x !== '') : [];
}

function safeParse(s: string): unknown {
  try {
    return JSON.parse(s);
  } catch {
    return null;
  }
}

/** The list after adding `id` (once, at the end) or removing it. */
export const added = (ids: string[], id: string) => (ids.includes(id) ? ids : [...ids, id]);
export const removed = (ids: string[], id: string) => ids.filter((x) => x !== id);

export function MultiPicker({ m, f, value, set, id, err, ctx, display }: { m: FieldMeta | undefined; f: any; value: unknown; set: (v: string[]) => void; id: string; err?: string; ctx: RenderCtx; display?: string | null }) {
  const [q, setQ] = useState('');
  const [open, setOpen] = useState(false);
  const chosen = idsOf(value);
  // Every row of the picker query read so far names its item: the chips keep their labels while the list is searched.
  const known = useRef(new Map<string, string>());
  const all = useBinding({}, ctx, {}, f.picker.query).res.rows as Row[];
  const searched = useBinding({}, ctx, q ? { q } : {}, open && q ? f.picker.query : undefined).res.rows as Row[];
  const text = (r: Row) => displayOf(display, r as Record<string, unknown>);
  for (const r of [...all, ...searched]) if (r.id !== undefined && r.id !== null) known.current.set(String(r.id), text(r));
  const offered = useMemo(() => (q ? searched : all).filter((r) => !chosen.includes(String(r.id))), [q, searched, all, chosen.join(',')]);
  const list = `${id}-options`;
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => box.current && !box.current.contains(e.target as Node) && setOpen(false);
    document.addEventListener('mousedown', away);
    return () => document.removeEventListener('mousedown', away);
  }, [open]);
  const name = m?.label ?? '';
  return (
    <div className="ref-picker multi-picker" data-ref={m?.ref ?? undefined} data-multiple ref={box}>
      <ul className="mp-chips" aria-label={interpolate(ctx.s('picker.chosen', 'Chosen: {label}'), { label: name })}>
        {chosen.map((c) => {
          const label = known.current.get(c) ?? c;
          return (
            <li key={c} className="mp-chip" data-id={c}>
              <span>{label}</span>
              <button type="button" aria-label={interpolate(ctx.s('picker.remove', 'Remove {label}'), { label })} onClick={() => set(removed(chosen, c))}>
                ×
              </button>
            </li>
          );
        })}
      </ul>
      <input
        id={id}
        role="combobox"
        aria-expanded={open}
        aria-controls={list}
        aria-autocomplete="list"
        aria-invalid={err ? true : undefined}
        aria-describedby={err ? `${id}-err` : undefined}
        aria-required={m?.required || undefined}
        placeholder={f.picker.placeholder ?? (name ? interpolate(ctx.s('picker.search', 'Search: {label}'), { label: name }) : ctx.s('picker.search_plain', 'Search…'))}
        value={q}
        onFocus={() => setOpen(true)}
        onClick={() => setOpen(true)}
        onKeyDown={(e) => e.key === 'Escape' && setOpen(false)}
        onChange={(e) => (setOpen(true), setQ(e.target.value))}
      />
      {open && (
        <ul id={list} role="listbox" aria-multiselectable className="ref-options">
          {offered.map((r) => (
            <li key={String(r.id)} role="option" aria-selected={false}>
              <button type="button" onClick={() => (set(added(chosen, String(r.id))), setQ(''), setOpen(false))}>
                {text(r)}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
