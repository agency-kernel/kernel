// The records API's `/v1/meta/{entity}` answer, built from the repository's blueprints and the packs' English labels,
// for specs that mock the API with page.route.
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';

const PACKS = new URL('../../../../packs/', import.meta.url).pathname;
const i18n: Record<string, string> = {};
export const blueprints: Record<string, any> = {};
for (const p of readdirSync(PACKS)) {
  const t = join(PACKS, p, 'i18n', 'en.yaml');
  if (existsSync(t)) Object.assign(i18n, parse(readFileSync(t, 'utf8')));
  const d = join(PACKS, p, 'blueprints');
  if (existsSync(d)) for (const f of readdirSync(d)) {
    const b = parse(readFileSync(join(d, f), 'utf8'), { merge: true });
    blueprints[b.entity] = b;
  }
}
const label = (k: string) => i18n[k] ?? k;
export function meta(entity: string) {
  const b = blueprints[entity];
  return {
    entity, label: label(b.label), display: b.display ?? null, status_field: b.lifecycle?.field ?? null,
    fields: (b.fields ?? []).map((f: any) => ({ name: f.name, type: String(f.type), nullable: !!f.nullable, required: false, label: label(f.label), rules: f.rules ?? {}, ref: f.ref ?? null, label_column: null, options: (f.rules?.options ?? []).map((v: string) => ({ value: v, label: v })) })),
    states: (b.lifecycle?.states ?? []).map((s: any) => ({ value: s.id, label: label(s.label) })),
    commands: Object.fromEntries(Object.entries(b.commands ?? {}).map(([n, c]: [string, any]) => [n, { label: label(c.label), from: c.from ?? [], fields: c.fields ?? [], inputs: [] }])),
    list: { search: b.list?.search ?? [], filter: b.list?.filter ?? [], sort: b.list?.sort ?? [], default_sort: b.list?.default_sort ?? null },
  };
}
