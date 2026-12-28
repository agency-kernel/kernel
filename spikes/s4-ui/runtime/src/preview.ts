// Live form validation through the server's preview (`?dry_run=true` on every write): the form sends what the
// user typed, the kernel runs the write's unit of work with every check and rolls it back, and the form shows the
// refusal at the field it names. No field rule is evaluated here: the reason code, its params and the labels all
// come from the server, so the screen can never disagree with the write. Generic for every records form.
import { type ReasonCode, REPEAT_ITEM } from '@s4/schema';
import { type FieldForm, type FieldState } from './form-rules.ts';
import type { EntityMeta, FieldMeta } from './records.ts';
import { celBool, evalArgs, fieldOf } from './core.ts';
import { repeatItem } from './repeat.ts';

/** Wait after the last change before previewing (a UI timing, not a rule: the server decides validity). */
export const PREVIEW_DEBOUNCE_MS = 350;

/** A write's answer as the records API gives it: accepted, or refused with the field the first refusal names;
 *  `errors` holds every refusal of the answer (the server answers them all at once), `error` is the first. */
export type WriteOutcome = { ok: true } | { ok: false; error: ReasonCode; errors?: ReasonCode[]; field?: string };

/** A command's declared input as the meta endpoint serves it. */
/** `choices` (G66): the options of the input offered for each value of the record's `by` field (a session's mode),
 *  as the tenant holds them; the server refuses one outside the record's list. `ref` and `source` (ADR 035): the input
 *  writes a reference, and this is its target and what it offers for this command, as a field's are served. */
export type InputMeta = { name: string; type: string; label: string; required: boolean; options: { value: string; label: string }[]; choices?: { by: string; lists: Record<string, string[]> | null } | null; ref?: string | null; source?: unknown; /** ADR 033: its conditions, over `inputs` and the record. */ form?: FieldForm | null };

/** The blueprint command a form runs (`<entity>.<name>`), or null for a plain create or update. */
export function commandOf(meta: EntityMeta | null, command: string | undefined): (EntityMeta['commands'][string] & { inputs?: InputMeta[] }) | null {
  const name = command?.split('.')[1];
  if (!meta || !name || name === 'create' || name === 'update') return null;
  return (meta.commands[name] as any) ?? null;
}

/** The name a reference picker shows for field `n`: the one the reader picked (`labels`, set on every pick and
 *  cleared to '' with the value), else the record's own label column (`values`) while the reader has made no choice of
 *  their own. A read-only field always shows the stored record's (`stored`; the form draws its stored value, and an
 *  earlier clear emptied the label column in `values`). A cleared choice never shows the record's old name again,
 *  even when the record arrives after the clear (pre-review of G-PCW-31). */
export function pickedName(n: string, labels: Readonly<Record<string, string>>, values: Readonly<Record<string, unknown>>, labelColumn: string | null | undefined, readOnly = false, stored?: Readonly<Record<string, unknown>>): string | undefined {
  if (!readOnly && labels[n]) return labels[n];
  if (!readOnly && n in labels) return undefined;
  const from = readOnly && stored ? stored : values;
  const v = labelColumn ? from[labelColumn] : undefined;
  return typeof v === 'string' && v !== '' ? v : undefined;
}

/** What a form field is: a blueprint field, or one of the command's declared inputs (shown with the same widgets).
 *  An input named as a field of the record that writes the same reference takes that field's `label_column`
 *  (G-PCW-31): it is filled with the field's value, so its picker opens on the record's label, not on a bare id. */
export function formFieldMeta(meta: EntityMeta | null, command: string | undefined, name: string, row?: Record<string, unknown>): FieldMeta | undefined {
  const input = commandOf(meta, command)?.inputs?.find((i) => i.name === name);
  if (input) {
    const same = input.ref ? meta?.fields.find((f) => f.name === name && f.ref === input.ref)?.label_column : null;
    return { name, type: input.type, nullable: !input.required, required: input.required, label: input.label, rules: {}, options: offered(input, row), ...(input.source ? { ref: input.ref, source: input.source } : {}), ...(same ? { label_column: same } : {}) } as FieldMeta;
  }
  return meta?.fields.find((f) => f.name === name);
}

/** The options an input offers for the record `row` (G66): with `choices`, only those of the list of the row's `by`
 *  value (none while that value is unknown); otherwise all of them. */
export function offered(input: InputMeta, row?: Record<string, unknown>): InputMeta['options'] {
  const ch = input.choices;
  if (!ch) return input.options;
  const v = row?.[ch.by];
  const list = typeof v === 'string' ? ch.lists?.[v] : undefined;
  return list ? input.options.filter((o) => list.includes(o.value)) : [];
}

/** A form field's `required_if` (form@2, G66) holds for the form's values: the field is shown required. A display
 *  hint: the server refuses the write all the same. */
export function requiredIf(f: unknown, values: Record<string, unknown>): boolean {
  const r = typeof f === 'object' && f ? (f as { required_if?: { field: string; equals: unknown } }).required_if : undefined;
  return !!r && values[r.field] === r.equals;
}

/** The write body of a form: the command's declared inputs under `inputs`, every other shown field as a field.
 *  A create leaves out empty values (an absent field is the server's to refuse or default). An edit or a command
 *  carries the `version` of the record it was computed from, so a change made meanwhile is refused (`record.stale`)
 *  instead of overwritten. */
export function writeBody(meta: EntityMeta | null, command: string | undefined, mode: string, shown: string[], values: Record<string, unknown>): Record<string, unknown> {
  const declared = new Set((commandOf(meta, command)?.inputs ?? []).map((i) => i.name));
  const body: Record<string, unknown> = {};
  const inputs: Record<string, unknown> = {};
  for (const n of shown) {
    const v = values[n];
    if (v === undefined) continue;
    if (declared.has(n)) {
      if (v !== '') inputs[n] = v;
    } else if (!(mode === 'create' && v === '')) body[n] = v;
  }
  if (Object.keys(inputs).length) body.inputs = inputs;
  if (mode !== 'create' && values.version !== undefined && values.version !== null) body.version = values.version;
  return body;
}

/** The shown form field a refusal names: `field` for field rules, `input` for a command's declared inputs. */
export function refusalField(r: ReasonCode, shown: string[]): string | undefined {
  const f = r.params.field ?? r.params.input;
  return f !== undefined && shown.includes(f) ? f : undefined;
}

/** The refusals a form shows for the latest answer, every one of them: a refusal at the field it names once the user
 *  has touched that field (or tried to submit), anything else at form level once the user has changed something. An
 *  untouched field's refusal (a create's still-empty required field) waits for the submit. */
export function visibleRefusals(out: WriteOutcome | null, shown: string[], touched: ReadonlySet<string>, submitted: boolean): { field?: string; error: ReasonCode }[] {
  if (!out || out.ok) return [];
  const all = out.errors?.length ? out.errors : [out.error];
  const res: { field?: string; error: ReasonCode }[] = [];
  for (const error of all) {
    const f = refusalField(error, shown);
    if (f) {
      if (submitted || touched.has(f)) res.push({ field: f, error });
    } else if (submitted || touched.size > 0) res.push({ error });
  }
  return res;
}

/** The first refusal `visibleRefusals` would show, or null. */
export function visibleErrors(out: WriteOutcome | null, shown: string[], touched: ReadonlySet<string>, submitted: boolean): { field?: string; error: ReasonCode } | null {
  return visibleRefusals(out, shown, touched, submitted)[0] ?? null;
}

/** Text of a refusal: the screen's strings, else the pack's refusal texts; `{field}`, `{input}` and `{command}`
 *  shown by their labels. */
export function refusalParams(meta: EntityMeta | null, command: string | undefined, params: Record<string, string>): Record<string, string> {
  const out = { ...params };
  for (const k of ['field', 'input'])
    if (params[k] !== undefined) out[k] = formFieldMeta(meta, command, params[k])?.label ?? params[k];
  if (params.command !== undefined) out.command = meta?.commands[params.command]?.label ?? params.command;
  return out;
}

export type PreviewState = 'idle' | 'pending' | 'ok' | 'refused';

/** Debounced, latest-wins previews: `schedule` restarts the wait; only the answer about the latest edit is
 *  reported, so a slow early answer never overwrites a later one, nor stands for an edit still waiting to be sent.
 *  `supersede` drops whatever is in flight (a submit is about to answer instead). `dispose` stops it on unmount and
 *  `resume` re-arms it on mount. */
export function createPreview<B>(opts: { run: (body: B) => Promise<WriteOutcome>; onState: (s: PreviewState, out: WriteOutcome | null) => void; delay?: number }) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;
  let disposed = false;
  const fire = async (body: B) => {
    const mine = ++seq;
    opts.onState('pending', null);
    let out: WriteOutcome;
    try {
      out = await opts.run(body);
    } catch {
      out = { ok: false, error: { code: 'internal.error', params: {} } };
    }
    if (mine === seq && !disposed) opts.onState(out.ok ? 'ok' : 'refused', out);
  };
  return {
    schedule(body: B) {
      if (disposed) return;
      clearTimeout(timer);
      seq++; // an answer still in flight is about a value the user has since changed: drop it
      timer = setTimeout(() => void fire(body), opts.delay ?? PREVIEW_DEBOUNCE_MS);
    },
    supersede() {
      clearTimeout(timer);
      seq++;
    },
    dispose() {
      disposed = true;
      clearTimeout(timer);
    },
    /** Mounted again (React's StrictMode unmounts and remounts every component once in development). */
    resume() {
      disposed = false;
    },
  };
}

/** What one form state belongs to: the record it edits, the target its command writes to (a create form has no
 *  record, only args), the values it is given (`values`: its parent, from the route or the row), the command, entity
 *  and mode. A form rendered for anything else starts afresh. */
export function formKey(p: Record<string, any>, page: Record<string, unknown>): string {
  // Inside a repeat a field the form lays out may change with its own save, which does not start it afresh: there the
  // row counts by its id. What the form writes to and the fixed values it sends count whole: another one is another form.
  const item = repeatItem(page);
  const typed = item?.id == null ? page : { ...page, [REPEAT_ITEM]: { id: item.id } };
  const laid = new Set((p.layout ?? []).flatMap((g: any) => (g.fields ?? []).map(fieldOf)));
  const values = Object.entries<string | string[]>(p.values ?? {}).map(([k, v]) => [k, formValues({ [k]: v }, laid.has(k) ? typed : page)[k]]);
  return JSON.stringify([evalArgs(p.record?.args, page), evalArgs(p.args, page), values, p.entity ?? null, p.command ?? null, p.mode ?? null]);
}

/** A records form's `values` (G26) read in `scope`: a binding gives its value, a list of options (G-PCA-1, a
 *  multi-select field) is taken as it is. */
export function formValues(values: Record<string, string | string[]> | undefined, scope: Record<string, unknown>): Record<string, string | string[]> {
  const entries = Object.entries(values ?? {});
  const bound = evalArgs(Object.fromEntries(entries.filter((e): e is [string, string] => typeof e[1] === 'string')), scope);
  return { ...bound, ...Object.fromEntries(entries.filter(([, v]) => Array.isArray(v)).map(([k, v]) => [k, [...(v as string[])]])) };
}

/** A form's props as far as its write goes: `self_update` is set by the compiler (G89) on an edit form of the
 *  entity's own update whose every field the record's own person may change themself (`access.self_update`);
 *  `self_answers` instead where some of them are theirs for a while only: its fields of each kind. */
export type FormWriteProps = { entity: string; mode: string; command?: string; self_update?: string[]; self_answers?: { own: string[]; answers: string[] } };
type FormRow = { can?: Record<string, boolean> } | undefined;

/** The fields the record's own person may change now, each kind by its own flag of the row: `_can.self_update` for
 *  those always theirs, `_can.self_answers` for the answers that close at a step. */
function openToSelf(p: FormWriteProps, row: FormRow): string[] {
  if (p.mode !== 'edit' || p.command !== `${p.entity}.update`) return [];
  const own = row?.can?.[`${p.entity}.self_update`] === true ? (p.self_answers?.own ?? p.self_update ?? []) : [];
  const answers = row?.can?.[`${p.entity}.self_answers`] === true ? (p.self_answers?.answers ?? []) : [];
  return [...own, ...answers];
}

/**
 * Which write a form may make on its record, from the server's flags on the row: `full` for a create or where the
 * caller may run the form's command (`_can.edit` or the command's flag); `self` for a self-edit form (G89) where the
 * caller may set some of its fields as the record's own person (`_can.self_update`, `_can.self_answers`); null
 * otherwise. The server decides the write either way.
 */
export function formWrite(p: FormWriteProps, row: FormRow): 'full' | 'self' | null {
  if (!p.command) return null;
  if (p.mode === 'create' || row?.can?.[p.command] === true) return 'full';
  return openToSelf(p, row).length ? 'self' : null;
}

/** What a self edit knows of its answers: the values at hand, and those the server holds (as read, then as saved). */
export type AnswersEdit = { values: Record<string, unknown>; stored: Record<string, unknown> };
const held = (v: unknown) => JSON.stringify(v === undefined || v === '' || (Array.isArray(v) && !v.length) ? null : v);

/** The fields a write sends: on a self edit only those open to the person on `row` (a plain update of those), and an
 *  answer only when it is not what the server holds. An agency may leave some answers to its staff, which the row's
 *  one flag does not tell: sent back as it is, empty and required included, such an answer would have the whole write
 *  refused. */
export function writeFields(p: FormWriteProps, write: 'full' | 'self' | null, shown: string[], row: FormRow, edit?: AnswersEdit): string[] {
  if (write !== 'self') return shown;
  const open = openToSelf(p, row);
  const asIs = (f: string) => !!edit && !!p.self_answers?.answers.includes(f) && held(edit.values[f]) === held(edit.stored[f]);
  return shown.filter((f) => open.includes(f) && !asIs(f));
}

/** The fields a form shows, may change and requires that are still empty. */
export const unanswered = (meta: EntityMeta | null, shown: string[], states: Record<string, FieldState>, values: Record<string, unknown>): string[] =>
  shown.filter((f) => !states[f]?.read_only && held(values[f]) === 'null' && (states[f]?.required || !!meta?.fields.find((m) => m.name === f)?.required));

/** The answer to a self edit that asks answers and changes nothing, `null` for any other: there is no write to make (the
 *  server refuses an empty one). It holds what the form holds, never a newer read: the next save is checked against
 *  the version the person was shown. A required answer nobody gave is asked for here, as no server call does. */
export function savedAsIs<R extends Record<string, unknown>>(p: FormWriteProps, body: Record<string, unknown>, holds: R, empty: string[]): { ok: true; record: R } | Extract<WriteOutcome, { ok: false }> | null {
  if (p.mode !== 'edit' || !p.self_answers || Object.keys(body).some((k) => k !== 'version')) return null;
  const errors = empty.map((field) => ({ code: 'form.field_required', params: { field } }));
  return errors.length ? { ok: false, error: errors[0], errors } : { ok: true, record: holds };
}

/** The laid-out fields a form draws locked for the record's own person: those that are not theirs on `row`, or no
 *  more. None while the record is on its way. */
export const shutFields = (p: FormWriteProps, write: 'full' | 'self' | null, all: string[], row: FormRow): string[] => {
  if (!row || write === 'full' || !p.self_answers) return [];
  const open = write === 'self' ? openToSelf(p, row) : [];
  return all.filter((f) => !open.includes(f));
};

/** A form@2 layout field: a name, or a field with its presentation rules. */
type LayoutField = string | { field: string; show_if?: string };

/**
 * The fields a form hides under its current values: those whose `show_if` (CEL over `form`, the form's values) does
 * not hold. A presentation rule only: the server decides what it accepts.
 */
export function hiddenFields(layout: { fields: LayoutField[] }[], values: Record<string, unknown>): Set<string> {
  const out = new Set<string>();
  for (const g of layout) for (const f of g.fields) if (typeof f === 'object' && f.show_if && !celBool(f.show_if, { form: values })) out.add(fieldOf(f));
  return out;
}

/**
 * The laid-out fields a write sends: a create leaves out the fields its form hides (a value typed before the field
 * was hidden is not sent); an edit sends them, so a hidden field keeps what the record holds.
 */
export function sentFields(mode: string | undefined, all: string[], hidden: ReadonlySet<string>): string[] {
  return mode === 'create' ? all.filter((f) => !hidden.has(f)) : all;
}
