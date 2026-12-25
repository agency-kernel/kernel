// Several references in one field (G79): a form field whose picker says `multiple: true` holds a list of ids of its
// target (e.g. reference items of one kind), chosen by searching the picker query (a records list of the target, so
// the choice runs under the caller's view of it) and shown as removable chips. The form sends the list of ids; the
// server checks each one again (visible to the writer, of the field's kind, not repeated). Generic: no entity, kind
// or field is named here.
import { useEffect, useMemo, useRef, useState } from 'react';
import { describedIds, fieldHelp, interpolate, type EntityMeta, type FieldMeta, type Row } from '@s4/runtime';
import { useBinding, type RenderCtx } from '@s4/runtime/host';
import { pickerArgs, sourceOf } from './blocks/picker/logic.ts';
import { pickerHint } from './blocks/picker/hint.ts';
import { usePruned } from './blocks/picker/hooks.ts';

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

export function MultiPicker({ m, f, value, set, id, err, described, ctx, text, target = null, values = {}, filling = false, meta }: { target?: EntityMeta | null; values?: Record<string, unknown>; filling?: boolean; meta?: EntityMeta | null; m: FieldMeta | undefined; f: any; value: unknown; set: (v: string[]) => void; id: string; err?: string; /** The ids it is described by, where the caller shows more than the error. */ described?: string; ctx: RenderCtx; text: (r: Row) => string }) {
  const [q, setQ] = useState('');
  const [open, setOpen] = useState(false);
  const chosen = idsOf(value);
  // Every row of the picker query read so far names its item: the chips keep their labels while the list is searched.
  const known = useRef(new Map<string, string>());
  // With a declared source (ADR 035) the list is read as it fits the form's values, and the chosen ids are named by a
  // read of their own: one kept from before may no longer be offered.
  const source = sourceOf(m);
  const [first, some] = [pickerArgs(source, values, target, ''), pickerArgs(source, values, target, q)];
  const hint = pickerHint(m, meta, values, q, ctx);
  // While a source's list loads, the rows held are the old parent's: none is offered.
  const held = (b: { res: { rows: unknown[] }; loading: boolean }) => (source && b.loading ? [] : b.res.rows) as Row[];
  const all = held(useBinding({}, ctx, first ?? {}, first ? f.picker.query : undefined));
  const searched = held(useBinding({}, ctx, some ?? {}, open && q && some ? f.picker.query : undefined));
  const named = useBinding({}, ctx, { filter: JSON.stringify({ field: 'id', op: 'in', values: chosen }) }, source && chosen.length ? f.picker.query : undefined).res.rows as Row[];
  usePruned({ m, query: f.picker.query, target, values, ctx, filling }, chosen, set);
  for (const r of [...all, ...searched, ...named]) if (r.id !== undefined && r.id !== null) known.current.set(String(r.id), text(r));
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
        aria-describedby={described ?? describedIds(id, { help: fieldHelp(f), err })}
        aria-required={m?.required || undefined}
        placeholder={f.picker.placeholder ?? (name ? interpolate(ctx.s('picker.search', 'Search: {label}'), { label: name }) : ctx.s('picker.search_plain', 'Search…'))}
        disabled={hint?.waiting || undefined}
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
      {hint && (hint.waiting || open) && <span className="ff-hint">{hint.text}</span>}
    </div>
  );
}
