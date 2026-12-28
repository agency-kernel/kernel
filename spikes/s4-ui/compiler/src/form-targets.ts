// Load checks of a form's variants (`applies_when` on a group or a field): the targets exist, and no role that may
// send the form is left without a field it needs.
import { audienceOf, layoutFor, type ReasonCode } from '@s4/schema';
import { decide } from '@s4/runtime';
import type { RecordContract, TenantFiles } from './load.ts';

const fieldOf = (f: any): string => (typeof f === 'string' ? f : f.field);

export function targetProblems(files: TenantFiles, props: any, node: string, rc: RecordContract | undefined, command: string | undefined): ReasonCode[] {
  const layout: any[] = Array.isArray(props.layout) ? props.layout : [];
  const targets = layout.flatMap((g) => [g.applies_when, ...(g.fields ?? []).map((f: any) => f?.applies_when)]).filter(Boolean);
  if (!targets.length) return [];
  const roles: string[] = files.tenant.roles ?? [];
  const unknown = [...new Set(targets.flatMap(audienceOf))].filter((a) => !roles.includes(a));
  if (unknown.length) return unknown.map((value) => ({ code: 'ui.form.unknown_target', params: { node, dimension: 'audience', value } }));
  if (!rc || props.mode === 'filter') return [];
  // Each role alone, on each platform: a person who holds more roles gets every field that each of them gets.
  const needed = command ? [...rc.needs.commands[command], ...rc.needs.ruled] : [...(props.mode === 'create' ? rc.needs.create : []), ...rc.needs.ruled];
  const names = (l: any[]) => new Set(l.flatMap((g) => (g.fields ?? []).map(fieldOf)));
  // A prefilled value is no excuse: it goes with the field (`variantFor`).
  const asked = [...names(layout)].filter((f) => needed.includes(f));
  const sends = props.command ?? `${props.entity}.${props.mode === 'edit' ? 'update' : 'create'}`;
  const out: ReasonCode[] = [];
  for (const role of roles.filter((r) => decide(files.cedar, [r], 'command', sends)))
    for (const platform of ['web', 'mobile'] as const) {
      const shown = names(layoutFor(layout, { roles: [role], platform }));
      for (const field of asked) if (!shown.has(field)) out.push({ code: 'ui.form.target_hides_needed', params: { node, field, role, platform } });
    }
  return out;
}
