// The Screens page's data (ADR 030): the shapes of `GET /v1/screen-overlays` and `GET /v1/screen-overlays/{route}`,
// and the pure edits of a `screen-overlays/1` draft. The server applies the overlay to what users see; the console
// only mirrors it on its preview (`narrowPreview`, the same drop-and-permute rule), so an unsaved change shows at once.

export type NodeEntry = {
  page: string;
  node: string;
  hidden?: boolean;
  hide_fields?: string[];
  field_order?: string[];
  child_order?: string[];
};
export type Doc = {
  format: 'screen-overlays/1';
  labels: Record<string, Record<string, string>>;
  nodes?: NodeEntry[];
  menu?: { order?: string[]; hidden?: string[] };
};
export type Overlays = {
  version: number;
  draft: Doc;
  live: Doc;
  stale: string[];
  draft_stale: string[];
  languages: string[];
  screens: { route: string; page: string; entity: string | null; draft_changed: boolean }[];
  menu: { route: string; hidden: boolean }[];
  /** The roles a preview can be shown for (the pack's audience values). */
  roles?: string[];
};
export type ElementField = { name: string; key: string | null; required: boolean; internal: boolean };
export type Element = { id: string; block: string; fields: ElementField[]; draft: NodeEntry | null; children: Element[] };
export type PreviewNode = {
  id: string;
  block: string;
  variant: string | null;
  fields: { name: string; label: string; internal?: boolean }[];
  children: PreviewNode[];
};
export type Screen = {
  route: string;
  page: string;
  entity: string;
  version: number;
  languages: string[];
  texts: { key: string; pack: Record<string, string>; draft: Record<string, string>; live: Record<string, string> }[];
  elements: Element;
  preview: PreviewNode;
};

export const emptyDoc = (): Doc => ({ format: 'screen-overlays/1', labels: {} });

/** How many changes the draft holds against live: one per text, one per node entry, one for the menu. */
export function changeCount(draft: Doc, live: Doc): number {
  let n = 0;
  for (const lang of new Set([...Object.keys(draft.labels), ...Object.keys(live.labels)]))
    for (const k of new Set([...Object.keys(draft.labels[lang] ?? {}), ...Object.keys(live.labels[lang] ?? {})]))
      if (draft.labels[lang]?.[k] !== live.labels[lang]?.[k]) n += 1;
  const key = (e: NodeEntry) => `${e.page}\u0000${e.node}`;
  const before = new Map((live.nodes ?? []).map((e) => [key(e), JSON.stringify(e)]));
  const after = new Map((draft.nodes ?? []).map((e) => [key(e), JSON.stringify(e)]));
  for (const k of new Set([...before.keys(), ...after.keys()])) if (before.get(k) !== after.get(k)) n += 1;
  if (JSON.stringify(draft.menu ?? {}) !== JSON.stringify(live.menu ?? {})) n += 1;
  return n;
}

/** `items` with those `order` names first, in its order; the others after, in their own order. */
export function partialOrder<T>(items: readonly T[], order: readonly string[] | undefined, id: (x: T) => string): T[] {
  const at = (x: T) => {
    const i = (order ?? []).indexOf(id(x));
    return i < 0 ? Number.MAX_SAFE_INTEGER : i;
  };
  return items.map((x, i) => ({ x, i })).sort((a, b) => at(a.x) - at(b.x) || a.i - b.i).map((e) => e.x);
}

export const entryOf = (d: Doc, page: string, node: string): NodeEntry | undefined =>
  d.nodes?.find((e) => e.page === page && e.node === node);

/** An entry without anything set is no entry: removing the last change of a node is its reset to the pack. */
const empty = (e: NodeEntry) => !e.hidden && !e.hide_fields?.length && !e.field_order?.length && !e.child_order?.length;

/** The draft with `change` applied to the entry of (`page`, `node`). */
export function setEntry(d: Doc, page: string, node: string, change: (e: NodeEntry) => NodeEntry): Doc {
  const rest = (d.nodes ?? []).filter((e) => !(e.page === page && e.node === node));
  const next = change({ ...(entryOf(d, page, node) ?? { page, node }) });
  for (const k of ['hide_fields', 'field_order', 'child_order'] as const) if (next[k]?.length === 0) delete next[k];
  if (!next.hidden) delete next.hidden;
  return { ...d, nodes: empty(next) ? rest : [...rest, next] };
}

/** The draft with the label of `key` in `lang` set, or (`undefined`, or the pack's text) back to the pack. */
export function setLabel(d: Doc, lang: string, key: string, text: string | undefined): Doc {
  const labels = { ...d.labels, [lang]: { ...(d.labels[lang] ?? {}) } };
  if (text === undefined) delete labels[lang][key];
  else labels[lang][key] = text;
  if (Object.keys(labels[lang]).length === 0) delete labels[lang];
  return { ...d, labels };
}

/** Moves `id` one place up (-1) or down (+1) in the order of `all`, giving the full order as the entry's list. */
export function move(all: readonly string[], order: readonly string[] | undefined, id: string, by: -1 | 1): string[] {
  const now = partialOrder(all, order, (x) => x);
  const i = now.indexOf(id);
  const j = i + by;
  if (i < 0 || j < 0 || j >= now.length) return now;
  [now[i], now[j]] = [now[j], now[i]];
  return now;
}

/**
 * The preview with the draft applied, the server's rule: hidden nodes and fields out (a required field stays in a
 * form), the ordered ones first. It only drops and permutes, like the server's `narrow`. Labels are the draft's
 * text in `lang` where it has one (`keys`: field name to label key).
 */
export function narrowPreview(n: PreviewNode, page: string, d: Doc, lang: string, keys: Map<string, ElementField>): PreviewNode {
  const e = entryOf(d, page, n.id);
  const keep = (f: { name: string }) => !e?.hide_fields?.includes(f.name) || (n.block === 'form' && !!keys.get(f.name)?.required);
  const fields = partialOrder(n.fields.filter(keep), e?.field_order, (f) => f.name).map((f) => {
    const key = keys.get(f.name)?.key;
    const text = key ? d.labels[lang]?.[key] : undefined;
    return text ? { ...f, label: text } : f;
  });
  const children = partialOrder(n.children, e?.child_order, (c) => c.id)
    .filter((c) => !entryOf(d, page, c.id)?.hidden)
    .map((c) => narrowPreview(c, page, d, lang, keys));
  return { ...n, fields, children };
}

/** Every field of the element tree by name (the label keys and required flags the preview needs). */
export function fieldIndex(e: Element, out = new Map<string, ElementField>()): Map<string, ElementField> {
  for (const f of e.fields) if (!out.has(f.name) || f.required) out.set(f.name, f);
  for (const c of e.children) fieldIndex(c, out);
  return out;
}
