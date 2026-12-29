// k-overlay-in-apps (ADR 030 decision 11): the tenant's published screen changes applied over a compiled screen
// document. Drop and reorder only: a node or field the document lacks is ignored, so nothing a change names can be
// added, and a field a create requires stays in its form. The same function serves web, phone web and native.
import type { DocNode, ScreenDoc } from '@s4/schema';
import { servedFields, type ServedBlock } from './served-filters.ts';

/** One live change on a node of a page (ADR 030 decision 2), as the reader route answers it. */
export type LiveNodeEntry = { page: string; node: string; hidden?: boolean; hide_fields?: string[]; field_order?: string[]; child_order?: string[] };
/** The caller's live changes: node entries, label texts (i18n key -> text, already resolved in the reader's language),
 *  the menu by page id (the server maps the pack's routes to their pages): its order and hidden pages, no text. */
export type LiveOverlay = { version: number; nodes: LiveNodeEntry[]; labels: Record<string, string>; menu: { order?: string[]; hidden?: string[] }; filters?: ServedBlock[] };

/** `items` with those `order` names first, in that order, then the rest in their own order (ADR 030 decision 2). */
export function partialOrder<T>(items: readonly T[], order: readonly string[] | undefined, idOf: (t: T) => string): T[] {
  if (!order?.length) return [...items];
  const rank = new Map(order.map((id, i) => [id, i]));
  const listed = items.filter((t) => rank.has(idOf(t))).sort((a, b) => rank.get(idOf(a))! - rank.get(idOf(b))!);
  return [...listed, ...items.filter((t) => !rank.has(idOf(t)))];
}

const nameOf = (f: unknown): string => (typeof f === 'string' ? f : String((f as { field?: unknown })?.field ?? ''));

/** A field list with the entry's hidden fields dropped (but those `keep` holds) and its order applied. */
function fieldsOf<T>(list: readonly T[], e: LiveNodeEntry, keep: (field: string) => boolean): T[] {
  const hide = new Set(e.hide_fields ?? []);
  return partialOrder(list.filter((f) => !hide.has(nameOf(f)) || keep(nameOf(f))), e.field_order, nameOf);
}

/** A block's props with the entry's field changes: table columns, form fields (required ones kept), detail section
 *  fields, filter fields. Other blocks have no fields to change. */
function blockProps(block: string, props: Record<string, any>, e: LiveNodeEntry, required: (entity: string, field: string) => boolean): Record<string, any> {
  const p = { ...props };
  const none = () => false;
  if (block.startsWith('table@') && Array.isArray(p.columns)) {
    const cols = fieldsOf(p.columns, e, none);
    if (cols.length) p.columns = cols;
  } else if (block.startsWith('form@') && Array.isArray(p.layout)) {
    const keep = (f: string) => required(String(p.entity ?? ''), f);
    const groups = p.layout.map((g: any) => ({ ...g, fields: fieldsOf(g.fields ?? [], e, keep) })).filter((g: any) => g.fields.length);
    if (groups.length) p.layout = groups;
  } else if (block.startsWith('detail@') && Array.isArray(p.sections)) {
    p.sections = p.sections.map((s: any) => ({ ...s, fields: fieldsOf(s.fields ?? [], e, none) })).filter((s: any) => s.fields.length);
  } else if ((block.startsWith('filter-panel@') || block.startsWith('filter-bar@')) && Array.isArray(p.fields)) {
    const fs = fieldsOf(p.fields, e, none);
    if (fs.length) p.fields = fs;
  }
  return p;
}

/**
 * The document with the live changes of its page applied: hidden nodes removed (never the root), fields dropped and
 * reordered, children reordered, labels replaced in the document's strings, the menu ordered and hidden.
 * `required(entity, field)` names a field a create of the entity requires: it stays in a form whatever the change.
 */
export function applyOverlay(doc: ScreenDoc, o: LiveOverlay | null | undefined, required: (entity: string, field: string) => boolean = () => false): ScreenDoc {
  if (!o) return doc;
  const entries = new Map(o.nodes.filter((e) => e.page === doc.page).map((e) => [e.node, e]));
  const served = new Map((Array.isArray(o.filters) ? o.filters : []).filter((f) => f?.page === doc.page && Array.isArray(f.items)).map((f) => [f.node, f]));
  const kids = (list: DocNode[], e: LiveNodeEntry | undefined): DocNode[] =>
    partialOrder(
      list.filter((c) => !entries.get(c.id)?.hidden).map(walk),
      e?.child_order,
      (c) => c.id,
    );
  const walk = (n: DocNode): DocNode => {
    const e = entries.get(n.id);
    switch (n.type) {
      case 'stack':
      case 'region':
        return { ...n, children: kids(n.children, e) } as DocNode;
      case 'grid':
        return { ...n, children: kids(n.children, e) as any };
      case 'split':
        return { ...n, primary: kids(n.primary, e), secondary: kids(n.secondary, e) };
      case 'tabs':
        return { ...n, tabs: n.tabs.map((t) => ({ ...t, children: kids(t.children, entries.get(t.id)) })) };
      case 'repeat':
        return { ...n, template: walk(n.template) };
      case 'block': {
        const b = e ? { ...n, props: blockProps(n.block, n.props, e, required) } : n;
        // k-filter-ui (ADR 039): the agency's filters replace a filter panel's own, even when none is left
        const f = served.get(n.id);
        if (!f || !n.block.startsWith('filter-panel@')) return b;
        const { fields, more_after } = servedFields(f.items);
        const { more_after: _, ...props } = b.props;
        return { ...b, props: { ...props, fields, ...(more_after ? { more_after } : {}) } };
      }
    }
  };
  const label = (key: string, text: string) => (Object.hasOwn(o.labels, key) ? o.labels[key] : text);
  const strings = Object.fromEntries(Object.entries(doc.strings).map(([k, v]) => [k, label(k, v)]));
  const hidden = new Set(o.menu.hidden ?? []);
  const menuId = (i: { id: string; route?: string }) => i.route ?? i.id;
  const items = partialOrder(
    doc.nav.items.filter((i) => !hidden.has(menuId(i))),
    o.menu.order,
    menuId,
  );
  return { ...doc, root: walk(doc.root), strings, nav: { ...doc.nav, items, more: doc.nav.more.filter((i) => !hidden.has(menuId(i))) } };
}

/** G-PCL-17: whether a query reads a blueprint's records (kinds list, one, count, history, and directory: the
 *  compiler refuses a directory whose entity the server does not serve), the only entities with screens. An inbox or
 *  settings query names a source of its own: asking for its live changes is refused (entity.unknown), a console error
 *  on every page that has the bell. */
export function readsBlueprint(q: { entity?: string; kind?: string } | undefined): q is { entity: string; kind?: string } {
  return !!q?.entity && ['list', 'one', 'count', 'history', 'directory'].includes(q.kind ?? 'list');
}

/** The entities a page reads: those of the queries its blocks and page data name (where its live changes live). */
export function pageEntities(doc: ScreenDoc, queries: Record<string, { entity?: string; kind?: string }>): string[] {
  const out = new Set<string>();
  const q = (id: unknown) => typeof id === 'string' && readsBlueprint(queries[id]) && out.add(queries[id].entity!);
  for (const d of Object.values(doc.data ?? {})) q(d.query);
  const walk = (n: DocNode) => {
    if (n.type === 'block') q(n.props?.query);
    if (n.type === 'repeat') walk(n.template);
    for (const c of [...((n as any).children ?? []), ...((n as any).primary ?? []), ...((n as any).secondary ?? []), ...((n as any).tabs ?? []).flatMap((t: any) => t.children)]) walk(c);
  };
  walk(doc.root);
  return [...out].sort();
}

/** The live changes of several entities as one: their node entries and labels together, the menu of the first. */
export function mergeLive(list: readonly (LiveOverlay | null)[], menu?: LiveOverlay['menu'] | null): LiveOverlay | null {
  const got = list.filter((x): x is LiveOverlay => !!x && Array.isArray(x.nodes));
  if (!got.length && !menu) return null;
  return {
    version: Math.max(0, ...got.map((x) => x.version ?? 0)),
    nodes: got.flatMap((x) => x.nodes),
    filters: got.flatMap((x) => (Array.isArray(x.filters) ? x.filters : [])),
    labels: Object.assign({}, ...got.map((x) => x.labels ?? {})),
    // the menu is the principal's, the same whichever entity was read
    menu: menu ?? got[0]?.menu ?? {},
  };
}
