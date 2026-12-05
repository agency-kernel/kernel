// A weekly availability slot (G62) edited on oakridge's learners page: its edit drawer is turned into the edit form of
// an `availability` (the pack blueprint: `start_minute`, `end_minute`, ints of minutes after local midnight), with
// the time-of-day widget on both minute fields. Shared by the unit test and the e2e spec.

export const SLOT_QUERY = 'q.availability.one';
export const SLOT_COMMAND = 'availability.update';

/** The learners page's edit form (`edit_form`). */
export function slotForm(files: any): any {
  let hit: any = null;
  const visit = (x: any) => {
    if (hit || !x || typeof x !== 'object') return;
    if (Array.isArray(x)) return x.forEach(visit);
    if (x.type === 'block' && x.id === 'edit_form') hit = x;
    Object.values(x).forEach(visit);
  };
  visit(files.pages['page.learners']);
  if (!hit) throw new Error('the learners page has its edit form');
  return hit;
}

/** Makes the learners edit drawer an availability edit form with `widget: minutes` on both minute fields. */
export function withSlotForm(files: any, roles: string[] = ['coordinator']): any {
  files.tenant.queries[SLOT_QUERY] = { entity: 'availability', kind: 'one', fields: ['id', 'start_minute', 'end_minute', 'note', 'status'], params: { id: 'string' } };
  files.tenant.commands = [...new Set([...(files.tenant.commands ?? []), SLOT_COMMAND])];
  for (const role of roles) {
    const r = files.cedar.roles[role];
    r.queries = [...new Set([...r.queries, SLOT_QUERY])];
    r.commands = [...new Set([...r.commands, SLOT_COMMAND])];
  }
  const form = slotForm(files);
  form.props = {
    ...form.props,
    entity: 'availability',
    command: SLOT_COMMAND,
    record: { query: SLOT_QUERY, args: { id: 'params.edit' } },
    layout: [{ fields: [{ field: 'start_minute', widget: 'minutes' }, { field: 'end_minute', widget: 'minutes' }, 'note'] }],
  };
  return files;
}
