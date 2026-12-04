// Tabs as filter presets over one table (G64), not on any fixture page yet: the tests wrap oakridge's sessions list in
// a tab strip whose tabs filter it by kind (all, tutorials, meetings, field events).
type Files = any;

export const KIND_PRESETS = [
  { id: 'all', label: 'All' },
  { id: 'tutorials', label: 'Tutorials', where: { field: 'kind', op: 'eq', value: 'tutorial' } },
  { id: 'meetings', label: 'Meetings', where: { field: 'kind', op: 'eq', value: 'meeting' } },
  { id: 'events', label: 'Field events', where: { field: 'kind', op: 'in', values: ['field_event', 'joint'] } },
];

/** The sessions list (and its filter bar) inside a tabs node whose tabs are the presets above. */
export function addKindTabs(files: Files, items: any[] = KIND_PRESETS) {
  const kids = files.pages['page.sessions'].layout.children;
  const at = kids.findIndex((n: any) => n.id === 'filters');
  const wrapped = kids.splice(at, 2);
  kids.splice(at, 0, { type: 'tabs', id: 'kinds', tabs: [{ id: 'kinds_list', label: 'Sessions', children: wrapped }], presets: { target: 'list', items } });
  return files;
}
