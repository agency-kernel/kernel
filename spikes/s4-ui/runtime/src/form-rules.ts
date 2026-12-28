// Form rules on screen (ADR 033): the conditions `/v1/meta` serves per field, already resolved for the caller's roles,
// evaluated over the form's values as the person types. A field is hidden, marked required or read-only here; the
// server applies the same rules to the write, and its preview is the authority when the two disagree. Both evaluators
// run the shared cases in crates/manifest/tests/form-rules.cases.json.
import { evaluate } from '@marcbachmann/cel-js';
import { commandOf } from './preview.ts';
import type { EntityMeta } from './records.ts';

/** A field's conditions, as served. `when_hidden`: what the write does with the value of a hidden field. */
export type FieldForm = { visible?: string; required?: string; read_only?: string; when_hidden: 'clear' | 'keep' | 'refuse' };
/** A single relation the conditions read: the record of `entity` whose `to` equals this record's `on`. */
export type FormRelation = { name: string; entity: string; on: string; to: string; where: Record<string, string>; also: Record<string, string> };
/** Per entity: the relations read, the default each read or ruled field starts from (`"now"`: the time of the write),
 *  the tenant's time zone, which decides `today`, and its value of each setting the conditions read. */
export type EntityForm = { relations: FormRelation[]; defaults: Record<string, unknown>; time_zone: string; settings?: Record<string, unknown> };
/** `related`: each relation's record, null for none; a relation left out is not known (still read, or the read failed).
 *  `today`: `YYYY-MM-DD` in the tenant's time zone. */
export type FormContext = { related?: Record<string, Record<string, unknown> | null>; now: Date; today: string; /** A create: a value nobody gave is the field's default. */ create?: boolean; /** The record as stored, on an edit. */ stored?: Record<string, unknown> };
/** `sent`: the write carries the field. A hidden one is not sent, save one that had to be emptied first (`refuse`), nor
 *  a read-only one: it keeps its `stored` value (a create's: its default), whatever was typed before it locked. */
export type FieldState = { visible: boolean; required: boolean; read_only: boolean; sent: boolean; stored?: unknown };

/** Does the condition hold? One that fails (an order comparison with null) counts as true: an error never opens the
 *  form (decision 11), the opposite of a display-only `show_if`. */
export function ruleHolds(expr: string, ctx: Record<string, unknown>): boolean {
  try {
    return evaluate(expr, ctx as any) !== false;
  } catch {
    return true;
  }
}

/** A form value as the server would read it: an empty input is null, a number typed as text a number, a timestamp a
 *  date. */
function typed(type: string, v: unknown): unknown {
  if (v === undefined || v === null || v === '') return null;
  if (typeof v !== 'string') return v;
  if (type === 'int' || type === 'decimal') return Number.isNaN(Number(v)) ? v : Number(v);
  if (type === 'timestamp') return Number.isNaN(Date.parse(v)) ? v : new Date(v);
  return v;
}

/** A record with the values its fields hold for a condition. */
export const formRecord = (meta: EntityMeta, values: Record<string, unknown>) => Object.fromEntries(meta.fields.map((f) => [f.name, typed(f.type, values[f.name])]));

/** Each field, and each input of `command`, with a rule, for the form's `values` (its record, then what the person
 *  changed). A field hidden with `clear` reads as empty for the others, one hidden with `keep` or read-only as stored: as the write leaves it. A
 *  field's own `read_only` reads it as stored, so typing never locks it. A field hidden with `refuse` stays while it
 *  holds a value: the person has to empty it. A condition on a related record that is not known decides nothing (the
 *  field shows, not required, not read-only): the server's preview answers. */
export function formStates(meta: EntityMeta | null, values: Record<string, unknown>, ctx: FormContext, command?: string): Record<string, FieldState> {
  const ruled = (meta?.fields ?? []).filter((f) => f.form);
  const inputs = commandOf(meta, command)?.inputs ?? [];
  const asked = inputs.filter((i) => i.form);
  if (!meta || !(ruled.length || asked.length)) return {};
  // What a field holds when nobody gave it a value, or once the write clears it.
  const empty = formRecord(meta, Object.fromEntries(Object.entries(meta.form?.defaults ?? {}).map(([f, d]) => [f, d === 'now' ? ctx.now : d])));
  // the time of the write is not known before it: nothing to show
  const start = (f: string) => (meta.form?.defaults[f] === 'now' ? undefined : meta.form?.defaults[f]);
  const given = formRecord(meta, values);
  const base = ctx.create ? Object.fromEntries(Object.entries(given).map(([f, v]) => [f, v ?? empty[f]])) : given;
  const kept = ctx.create ? empty : formRecord(meta, ctx.stored ?? {});
  const env = (rec: Record<string, unknown>) => ({ record: rec, related: ctx.related ?? {}, settings: meta.form?.settings ?? {}, now: ctx.now, today: ctx.today });
  const unknown = (meta.form?.relations ?? []).filter((r) => ctx.related?.[r.name] === undefined).map((r) => new RegExp(`\\brelated\\.${r.name}\\b`));
  const holds = (expr: string, e: Record<string, unknown>, open: boolean) => (unknown.some((r) => r.test(expr)) ? open : ruleHolds(expr, e));
  const fields = settle(ruled, { given, base, empty, kept, stored: (f) => (ctx.create ? start(f) : ctx.stored?.[f]) }, env, holds);
  // A command's inputs (`inputs.<name>`): a hidden one reads as not given. The record is the one before the command,
  // with the fields the form sends.
  const before = { ...base, ...Object.fromEntries(ruled.filter((f) => !fields[f.name].sent).map((f) => [f.name, kept[f.name]])) };
  const said = Object.fromEntries(inputs.map((i) => [i.name, typed(i.type, values[i.name])]));
  const none = Object.fromEntries(inputs.map((i) => [i.name, null]));
  return { ...fields, ...settle(asked, { given: said, base: said, empty: none, kept: none, stored: () => undefined }, (now) => ({ ...env(before), inputs: now }), holds) };
}

type Ruled = { name: string; form?: FieldForm | null };
type Values = Record<string, unknown>;

/** The state of each of `ruled`: `given` what the form holds, `base` with the defaults, `empty` what a cleared one
 *  reads as, `kept` one the write leaves alone (`stored`: as drawn), `env` the variables of a condition for the values
 *  at hand. */
function settle(ruled: Ruled[], { given, base, empty, kept, stored }: { given: Values; base: Values; empty: Values; kept: Values; stored: (f: string) => unknown }, env: (now: Values) => Values, holds: (expr: string, e: Values, open: boolean) => boolean): Record<string, FieldState> {
  // Load refuses a cycle, so the chain settles within as many rounds as there are fields.
  let hidden = new Set<string>();
  let locked = new Set<string>();
  let rec = base;
  for (let i = 0; i <= 2 * ruled.length; i++) {
    const e = env(rec);
    const next = new Set(ruled.filter((f) => f.form!.visible && !holds(f.form!.visible, e, true)).map((f) => f.name));
    const lock = new Set(ruled.filter((f) => !next.has(f.name) && f.form!.read_only && holds(f.form!.read_only, env({ ...rec, [f.name]: kept[f.name] }), false)).map((f) => f.name));
    const same = [...ruled].every((f) => next.has(f.name) === hidden.has(f.name) && lock.has(f.name) === locked.has(f.name));
    hidden = next;
    locked = lock;
    if (same && i > 0) break;
    const left = (f: (typeof ruled)[number]) => (locked.has(f.name) || f.form!.when_hidden === 'keep' ? kept : empty)[f.name];
    rec = { ...base, ...Object.fromEntries(ruled.filter((f) => locked.has(f.name) || (hidden.has(f.name) && f.form!.when_hidden !== 'refuse')).map((f) => [f.name, left(f)])) };
  }
  const e = env(rec);
  const filled = (v: unknown) => v !== null && !(Array.isArray(v) && v.length === 0);
  return Object.fromEntries(
    ruled.map((f) => {
      const shown = !hidden.has(f.name);
      return [
        f.name,
        {
          visible: shown || (f.form!.when_hidden === 'refuse' && filled(given[f.name])),
          required: shown && !!f.form!.required && holds(f.form!.required, e, false),
          read_only: locked.has(f.name),
          sent: shown ? !locked.has(f.name) : f.form!.when_hidden === 'refuse',
          ...(locked.has(f.name) ? { stored: stored(f.name) } : {}),
        },
      ];
    }),
  );
}

/** The related records the conditions read for these values: the relation, and what its record's fields must equal;
 *  null when the field it follows is empty (no record). The caller reads each through the ordinary records API, so the
 *  form knows only what its reader may see. */
export function relationLookups(meta: EntityMeta | null, values: Record<string, unknown>): { name: string; entity: string; equals: Record<string, unknown> | null }[] {
  return (meta?.form?.relations ?? []).map((r) => {
    const own = Object.entries({ [r.to]: r.on, ...r.also }).map(([to, on]) => [to, values[on]] as const);
    const empty = own.some(([, v]) => v === undefined || v === null || v === '');
    return { name: r.name, entity: r.entity, equals: empty ? null : { ...Object.fromEntries(own), ...r.where } };
  });
}

/** `states` with the fields of `shut` locked as a read-only rule locks them: drawn as stored, never sent. */
export const shutStates = (states: Record<string, FieldState>, shut: string[], stored: Record<string, unknown>): Record<string, FieldState> => ({
  ...states,
  ...Object.fromEntries(shut.map((f) => [f, { visible: states[f]?.visible !== false, required: false, read_only: true, sent: false, stored: stored[f] }])),
});

/** The laid-out fields a form shows. */
export const shownFields = (fields: string[], states: Record<string, FieldState>) => fields.filter((f) => states[f]?.visible !== false);
/** The form's values as drawn: a read-only field shows what is stored, not what was typed before it locked. */
export const drawnValues = <T>(values: Record<string, T>, states: Record<string, FieldState>): Record<string, T> => ({ ...values, ...Object.fromEntries(Object.entries(states).filter(([, s]) => s.read_only).map(([f, s]) => [f, s.stored as T])) });
/** A write body without the fields a rule hides or locks: the server keeps or decides their value. */
export const sentBody = (body: Record<string, unknown>, states: Record<string, FieldState>) => {
  const sent = (o: object) => Object.fromEntries(Object.entries(o).filter(([f]) => states[f]?.sent !== false));
  return typeof body.inputs === 'object' && body.inputs ? { ...sent(body), inputs: sent(body.inputs) } : sent(body);
};

/** The fields a form does not draw, by its own `show_if` (`hidden`) or by a form rule: a create sends none of them. */
export const undrawn = (fields: string[], hidden: ReadonlySet<string>, states: Record<string, FieldState>) => new Set(fields.filter((f) => hidden.has(f) || states[f]?.visible === false));
