// What a form posting to a declared module route shows and sends (`route-form@1`). Pure: the block renders it.
import type { CallInput, DocCall } from '@s4/schema';

type Values = Record<string, string>;

/** The inputs shown now: those the page lays out (all when it names none), each only while its `only_if` holds. */
export function shownInputs(decl: DocCall, layout: string[] | undefined, values: Values): CallInput[] {
  const pick = layout ? layout.map((n) => decl.input.find((i) => i.name === n)).filter((i): i is CallInput => !!i) : decl.input;
  return pick.filter((i) => !i.only_if || Object.entries(i.only_if).every(([k, vs]) => vs.includes(values[k] ?? '')));
}

/** The request body: every shown input with a value, typed as the route reads it (an int as a number, a time with
 * seconds). An emptied input is left out: the route keeps what is stored. */
export function bodyOf(inputs: CallInput[], values: Values): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const i of inputs) {
    const v = (values[i.name] ?? '').trim();
    if (v === '') continue;
    out[i.name] = i.type === 'int' ? Number(v) : i.type === 'time' && /^\d{2}:\d{2}$/.test(v) ? `${v}:00` : v;
  }
  return out;
}


/** A path argument: one id-shaped segment. Anything else (empty, `.`, `..`, a slash, an encoded one) could name
 * another route once the URL is parsed, so it is never sent. */
const SEGMENT = /^[A-Za-z0-9_-]+$/;

/** The route's path with each `{name}` filled from `args`, or null when any is missing or not one plain segment. */
export function callPath(path: string, args: Record<string, string>): string | null {
  let ok = true;
  const out = path.replace(/\{([a-z_]+)\}/g, (_, k) => {
    const v = args[k];
    if (typeof v !== 'string' || !SEGMENT.test(v)) ok = false;
    return ok ? v : '';
  });
  return ok ? out : null;
}
