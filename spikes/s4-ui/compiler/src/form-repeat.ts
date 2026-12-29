// Load checks of forms inside a repeat (ADR 033 decision 23): one form per row, each saved by its own write.
import { REPEAT_ITEM, type ReasonCode } from '@s4/schema';
import { distinctFields } from '@s4/runtime';

/** Every form of the page, with the query of the repeat it sits in (null outside one). */
export function repeatProblems(page: any, queries: Record<string, any>): ReasonCode[] {
  const out: ReasonCode[] = [];
  const visit = (n: any, q: string | null) => {
    if (Array.isArray(n)) return n.forEach((c) => visit(c, q));
    if (!n || typeof n !== 'object') return;
    if (n.type === 'repeat') return visit(n.template, String(page.data?.[n.source]?.query ?? ''));
    if (n.type === 'block') {
      for (const b of [n, n.fallback]) if (typeof b?.block === 'string' && b.block.startsWith('form@')) out.push(...formProblems(b.props ?? {}, String(n.id), q, queries));
      return;
    }
    for (const k of ['children', 'primary', 'secondary', 'tabs']) visit(n[k], q);
  };
  visit(page.layout, null);
  return out;
}

function formProblems(props: any, node: string, q: string | null, queries: Record<string, any>): ReasonCode[] {
  const read = [props.values, props.record?.args, props.args].flatMap((m) => Object.entries<any>(m ?? {})).flatMap(([k, v]) => (typeof v === 'string' && v.startsWith(`${REPEAT_ITEM}.`) ? [[k, v.slice(REPEAT_ITEM.length + 1)]] : []));
  if (q === null) {
    if (props.item_title) return [{ code: 'ui.form.not_in_repeat', params: { node, field: 'item_title' } }];
    return [...read.map(([field]) => field), ...distinctFields(props.layout)].map((field) => ({ code: 'ui.form.not_in_repeat', params: { node, field } }));
  }
  const out: ReasonCode[] = [];
  // Several forms on one page are told apart by name, and by the row's id across a re-read.
  if (!props.item_title) out.push({ code: 'ui.form.repeat_needs_item_title', params: { node } });
  if (props.title) out.push({ code: 'ui.form.repeat_two_titles', params: { node } });
  // A save that left the page would take the other forms' unsaved input with it.
  if (props.on_success) out.push({ code: 'ui.form.repeat_leaves_page', params: { node } });
  const known = queries[q]?.fields;
  if (known) for (const f of new Set(['id', props.item_title, ...read.map(([, f]) => f)])) if (f && !known.includes(f)) out.push({ code: 'ui.ref.unknown_field', params: { node, field: `${REPEAT_ITEM}.${f}` } });
  return out;
}
