// The fields a tenant adds (ADR 038), as the rest of the renderer sees them: plain fields named `x.<code>`. The API
// holds them under `x`; they are taken apart when a record or the metadata arrives and put together when one is sent,
// so a label, a refusal or a format finds them as it finds any field.
import type { EntityMeta, FieldMeta } from './records.ts';
import { formWrite, type FormWriteProps } from './preview.ts';
import { TABLE_MAX_COLUMNS, TABLE_OWN_FIELDS } from '@s4/schema';

const MEMBER = 'x';
const NAME = /^x\.([a-z][a-z0-9_]*)$/;
/** One of a tenant's fields as `/v1/meta/<entity>` serves it. */
type Served = { name: string; type: string; label: string; required: boolean; by_person?: boolean; rules?: FieldMeta['rules'] & { scale?: number }; options?: FieldMeta['options'] };

const DECIMALS = 4;
/** A day with its year: the page does not know what the field means. */
const DAY = 'date-numeric';
/** `meta` with the tenant's fields among its own. */
export function withTenantFields(meta: EntityMeta & { own_fields?: Served[] }): EntityMeta {
  if (!meta?.own_fields?.length) return meta;
  const own = meta.own_fields.map((f): FieldMeta => {
    const many = f.type === 'choices';
    const base = { name: f.name, label: f.label, required: f.required, nullable: !f.required, tenant: true, by_person: f.by_person === true };
    return { ...base, type: many ? 'json' : f.type === 'choice' ? 'text' : f.type, options: f.options ?? [], rules: { ...f.rules, ...(many ? { multiple: true } : {}), ...(f.type === 'decimal' ? { scale: DECIMALS } : {}) } };
  });
  return { ...meta, fields: [...meta.fields, ...own] };
}

/** A record with each entry of its `x` as a field of its own. */
export function flattened<R extends Record<string, unknown>>(row: R): R {
  const x = row?.[MEMBER];
  if (!x || typeof x !== 'object' || Array.isArray(x)) return row;
  return { ...row, ...Object.fromEntries(Object.entries(x).map(([k, v]) => [`${MEMBER}.${k}`, v])) };
}

/** A write's `x.<code>` fields under `x`; one emptied is cleared. The same object when it has none. */
export function nested(body: Record<string, unknown>): Record<string, unknown> {
  const own = Object.entries(body).filter(([k]) => NAME.test(k));
  if (!own.length) return body;
  const rest = Object.fromEntries(Object.entries(body).filter(([k]) => !NAME.test(k)));
  return { ...rest, [MEMBER]: Object.fromEntries(own.map(([k, v]) => [NAME.exec(k)![1], v === '' ? null : v])) };
}

const empty = (v: unknown) => (v === '' || v === undefined ? null : v);
/**
 * An edit's body without the tenant's fields the form leaves as they are stored (`x` of the values it edits): the
 * rules of a definition hold for what a write names, so a field made required or shorter since would refuse a change
 * of any other. A create sends what it holds.
 */
export function changedOwn(body: Record<string, unknown>, mode: string, values: Record<string, unknown>): Record<string, unknown> {
  const stored = values[MEMBER] as Record<string, unknown> | undefined;
  if (mode === 'create' || !stored) return body;
  const same = (k: string, v: unknown) => NAME.test(k) && JSON.stringify(empty(v)) === JSON.stringify(empty(stored[NAME.exec(k)![1]]));
  return Object.fromEntries(Object.entries(body).filter(([k, v]) => !same(k, v)));
}

/** A form that stays after its save: its values against what is stored now, the version and the tenant's fields. */
export function savedOver<V extends Record<string, any>>(values: V, record: Record<string, unknown>): V {
  return { ...values, version: record.version, ...(record[MEMBER] ? { [MEMBER]: record[MEMBER] } : {}) };
}

/** The tenant's fields the caller reads on `row` (none given: on some record). */
const ownFields = (meta: EntityMeta, row: Record<string, unknown> | undefined) => meta.fields.filter((f) => f.tenant && (!row || f.name in row));

type FormProps = FormWriteProps & { layout: any[]; own_fields?: Record<string, unknown> };
/**
 * A form that shows the tenant's fields (`own_fields`: the group they are in): that group after its own. An edit
 * waits for its record, which says which of them the caller reads. A self edit has those the agency gives to the
 * person, theirs to send with their own fields. A retired choice is offered only where the record holds it.
 */
export function tenantForm<P extends FormProps>(p: P, meta: EntityMeta | null, row: Record<string, unknown> | undefined): { p: P; meta: EntityMeta | null } {
  if (!p.own_fields || !meta || (p.mode !== 'create' && !row)) return { p, meta };
  const write = formWrite(p, row as any);
  // By the row's own flag: a self edit of answers that have closed writes nothing else, and the added fields stay open.
  const theirs = write !== 'full' && !!(p.self_update ?? p.self_answers) && p.command === `${p.entity}.update` && (row as any)?.can?.[`${p.entity}.self_update`] === true;
  if (write !== 'full' && !theirs) return { p, meta };
  const own = ownFields(meta, p.mode === 'create' ? undefined : row).filter((f) => write === 'full' || f.by_person);
  if (!own.length) return { p, meta };
  const held = (f: FieldMeta) => [row?.[f.name]].flat().map(String);
  const offered = (f: FieldMeta) => (f.tenant ? { ...f, options: f.options.filter((o) => !o.retired || held(f).includes(o.value)) } : f);
  const names = own.map((f) => f.name);
  const sent = !theirs ? {} : p.self_answers ? { self_answers: { ...p.self_answers, own: [...p.self_answers.own, ...names] } } : { self_update: [...(p.self_update ?? []), ...names] };
  return { p: { ...p, ...sent, layout: [...p.layout, { ...p.own_fields, fields: names }] }, meta: { ...meta, fields: meta.fields.map(offered) } };
}

/** A record page that shows the tenant's fields (`own_fields`: their section), after its own sections. */
export function tenantDetail<P extends { sections?: any[]; own_fields?: Record<string, unknown> }>(p: P, meta: EntityMeta | null, row: Record<string, unknown> | undefined): { p: P; meta: EntityMeta | null } {
  if (!p.own_fields || !meta || !row) return { p, meta };
  const own = ownFields(meta, row);
  if (!own.length) return { p, meta };
  const fields = own.map((f) => (f.type === 'date' ? { field: f.name, format: DAY } : f.name));
  return { p: { ...p, sections: [...(p.sections ?? []), { ...p.own_fields, fields }] }, meta };
}

type TableProps = { columns: any[]; own_fields?: { max?: number }; export?: { fields?: string[] } };
/**
 * A list that shows the tenant's fields (`own_fields`): the first of them as columns after its own, and in the file it
 * exports. They hide first where the list does not fit (priority 9 on the web, `fitting` on native). The metadata names only fields the reader reads
 * on some record; a row where they do not has no value.
 */
export function tenantTable<P extends TableProps>(p: P, meta: EntityMeta | null): P {
  if (!p.own_fields || !meta) return p;
  const room = Math.min(p.own_fields.max ?? TABLE_OWN_FIELDS, TABLE_MAX_COLUMNS - p.columns.length);
  const own = ownFields(meta, undefined).slice(0, Math.max(0, room));
  if (!own.length) return p;
  const columns = own.map((f) => ({ field: f.name, priority: 9, tenant: true, ...(f.type === 'date' ? { format: DAY } : {}) }));
  const file = p.export?.fields ? { export: { ...p.export, fields: [...p.export.fields, ...own.map((f) => f.name)] } } : {};
  return { ...p, columns: [...p.columns, ...columns], ...file };
}

const isOwn = (c: any) => c?.tenant === true;
/** The columns a card made from a list's columns shows: never the tenant's, which a card shows without their labels. */
export function cardColumns<C>(cols: C[]): C[] {
  const rest = cols.filter((c) => !isOwn(c));
  return rest.length ? rest : cols;
}

/** The narrowest a column may be for the tenant's to stay beside the others. */
const NARROWEST = 96;
/** `cols` without the last of the tenant's that leave a column under `NARROWEST` in `width`; `others`: columns beside them. */
export function fitting<C>(cols: C[], width: number, others: number): C[] {
  const room = Math.max(1, Math.floor(width / NARROWEST) - others);
  const over = Math.max(0, cols.length - room);
  const own = cols.filter(isOwn);
  const gone = new Set(own.slice(Math.max(0, own.length - over)));
  const left = cols.filter((c) => !gone.has(c));
  return left.length ? left : cols.slice(0, 1);
}
