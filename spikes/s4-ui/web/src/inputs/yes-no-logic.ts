// A yes/no field of a records form (G-PCW-20): a checkbox whose value is a boolean, and "not set" while it is none.
// No DOM: the web and the native renderer share it.
import { commandOf, formFieldMeta, type EntityMeta } from '@s4/runtime';

/** The value a yes/no box shows and sends: a boolean, `null` while there is none (a form's `values` are texts). */
export const yesNoOf = (v: unknown): boolean | null => (v === true || v === 'true' ? true : v === false || v === 'false' ? false : null);

/**
 * The form's values with its yes/no fields as booleans. One a create or a command must send starts at "no", as its
 * empty box shows. Every other field without a value stays without: an optional one may be left empty, and one with a
 * default is the server's to fill, so the box says "not set" rather than a "no" nobody chose. A value that is no yes/no
 * ("TRUE", 1) stays as given: the server refuses it at the field, where a "no" would hide the mistake.
 */
export function yesNoValues<V extends Record<string, any>>(meta: EntityMeta | null, p: { command?: string; mode: string }, fields: string[], values: V): V {
  const out: Record<string, any> = { ...values };
  const inputs = new Set((commandOf(meta, p.command)?.inputs ?? []).map((i) => i.name));
  for (const n of fields) {
    const m = formFieldMeta(meta, p.command, n);
    if (m?.type !== 'bool') continue;
    const given = values[n];
    const v = yesNoOf(given);
    if (v !== null) out[n] = v;
    else if ((given ?? '') === '' && m.required && (p.mode === 'create' || inputs.has(n))) out[n] = false;
  }
  return out as V;
}
