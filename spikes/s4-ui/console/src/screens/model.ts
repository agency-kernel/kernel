// The Screens page's data (ADR 030): the shapes of `GET /v1/screen-overlays` and `GET /v1/screen-overlays/{route}`,
// and the pure edits of a `screen-overlays/1` draft. The server applies the overlay to what users see; the console
// only mirrors it on its preview (`narrowPreview`, the same drop-and-permute rule), so an unsaved change shows at once.
import type { FilterBlock } from './filters-model';

/** Who an entry is for (ADR 030, k-screen-targeting): a dimension to a value (`role`, `mode`, `programme`,
 *  `platform`, `kind`), or `audience` to a list. Absent or `{}`: everyone, the general entry. An empty audience list
 *  is no target: the server refuses it (`applies_when` in manifest targets.rs), so it is never "everyone" here. */
export type AppliesWhen = Record<string, string | string[]>;
export type NodeEntry = {
  page: string;
  node: string;
  applies_when?: AppliesWhen;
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
  /** The glossary (ADR 030 decision 10): the tenant's words for the pack's declared terms. */
  terms?: Record<string, TermEntry>;
  /** The filters the agency chose per filter block (ADR 039, filters-model.ts). */
  filters?: FilterBlock[];
};
export type Surface = 'back_office' | 'app' | 'onboarding' | 'messages';
export const SURFACES: readonly Surface[] = ['back_office', 'app', 'onboarding', 'messages'];
export type Words = { one: string; other: string };
export type TermEntry = { uses: Surface[]; words: Record<string, Words> };
/** A term the pack declares: its words per language and a few pack texts that hold it. */
export type TermDecl = { id: string; words: Record<string, Words>; samples: { key: string; pack: Record<string, string> }[] };
/** A help text the tenant may reword (ADR 030 decision 12): its audience, label key, names and pack text per language. */
export type HelpDecl = { audience: string; key: string; names: Record<string, string>; pack: Record<string, string> };
/** A page people see before they sign in: its parts (title, text, maybe a button), each label key and pack text. */
export type PublicDecl = { page: string; parts: { part: 'title' | 'text' | 'button'; key: string; pack: Record<string, string> }[] };
export type Overlays = {
  version: number;
  draft: Doc;
  live: Doc;
  stale: string[];
  draft_stale: string[];
  languages: string[];
  /** `names`: the screen's name per language (its entity's label); the ids stay under Details. */
  screens: { route: string; page: string; entity: string | null; names?: Record<string, string>; draft_changed: boolean }[];
  menu: { route: string; hidden: boolean }[];
  /** The roles a preview can be shown for (the pack's audience values). */
  roles?: string[];
  /** The platforms a preview can be shown for (the pack's platform values). */
  platforms?: string[];
  /** The pack's declared terms; absent while the server has no glossary (bos/screen-terminology). */
  terms?: TermDecl[];
  /** The help texts per audience; absent while the server has no help (bos/help-content). */
  help?: HelpDecl[];
  /** The public pages' texts (ADR 030 decision 13); absent while the server lists none (bos/public-pages). */
  public?: PublicDecl[];
};
/**
 * Where a field's choices come from (ADR 035), as the server declares it (crates/server/src/screens.rs source_json):
 * the pack's fixed list, records of an entity (one of the agency's lists when they are its shared-list values,
 * matched by code), or an outside lookup.
 */
export type FieldSource = {
  kind: 'options' | 'records' | 'connector';
  of: string[];
  saves: 'value' | 'id' | 'text';
  fills: string[];
  follows: string[];
  live_only: boolean;
  other: string | null;
  /** The label key of each field of the record it names (follows, fills, other); the page's texts hold their words. */
  keys: Record<string, string>;
  /** The values a record must match (its ref_where, else those a followed answer picks): a shared list's codes. */
  matches: string[];
};
export type ElementField = { name: string; key: string | null; required: boolean; internal: boolean; source?: FieldSource | null };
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

/** `applies_when` as one text, the same for the same target whatever the order of its keys and audience ('' for
 *  everyone): with page and node, what tells one entry from another, as the server's check does. */
export const targetOf = (e: NodeEntry): string =>
  JSON.stringify(
    Object.entries(e.applies_when ?? {})
      .map(([k, v]) => [k, Array.isArray(v) ? [...v].sort() : v] as const)
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
  ).replace(/^\[\]$/, '');
/** An entry for everyone. The Screens pages edit only these; an entry made for a target is kept as it is. */
export const general = (e: NodeEntry) => targetOf(e) === '';
const keyOf = (e: NodeEntry) => `${e.page}\u0000${e.node}\u0000${targetOf(e)}`;

/** How many changes the draft holds against live: one per text, node entry, term and filter block, one for the menu. */
export function changeCount(draft: Doc, live: Doc): number {
  let n = 0;
  for (const lang of new Set([...Object.keys(draft.labels), ...Object.keys(live.labels)]))
    for (const k of new Set([...Object.keys(draft.labels[lang] ?? {}), ...Object.keys(live.labels[lang] ?? {})]))
      if (draft.labels[lang]?.[k] !== live.labels[lang]?.[k]) n += 1;
  const before = new Map((live.nodes ?? []).map((e) => [keyOf(e), JSON.stringify(e)]));
  const after = new Map((draft.nodes ?? []).map((e) => [keyOf(e), JSON.stringify(e)]));
  for (const k of new Set([...before.keys(), ...after.keys()])) if (before.get(k) !== after.get(k)) n += 1;
  if (JSON.stringify(draft.menu ?? {}) !== JSON.stringify(live.menu ?? {})) n += 1;
  const blocks = (d: Doc) => new Map((d.filters ?? []).map((b) => [`${b.page}\u0000${b.node}`, JSON.stringify(b.items)]));
  const [was, now] = [blocks(live), blocks(draft)];
  for (const k of new Set([...was.keys(), ...now.keys()])) if (was.get(k) !== now.get(k)) n += 1;
  for (const id of new Set([...Object.keys(draft.terms ?? {}), ...Object.keys(live.terms ?? {})]))
    if (JSON.stringify(draft.terms?.[id] ?? null) !== JSON.stringify(live.terms?.[id] ?? null)) n += 1;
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

/** The general entry of (`page`, `node`): what the pages show and edit. */
export const entryOf = (d: Doc, page: string, node: string): NodeEntry | undefined =>
  d.nodes?.find((e) => e.page === page && e.node === node && general(e));

/** An entry without anything set is no entry: removing the last change of a node is its reset to the pack. */
const empty = (e: NodeEntry) => !e.hidden && !e.hide_fields?.length && !e.field_order?.length && !e.child_order?.length;

/** The draft with `change` applied to the general entry of (`page`, `node`); entries for a target stay. */
export function setEntry(d: Doc, page: string, node: string, change: (e: NodeEntry) => NodeEntry): Doc {
  const rest = (d.nodes ?? []).filter((e) => !(e.page === page && e.node === node && general(e)));
  const next = change({ ...(entryOf(d, page, node) ?? { page, node }) });
  // each name once: publish refuses a repeat (ui.overlay.unknown_id), which a double press would make (review #102)
  for (const k of ['hide_fields', 'field_order', 'child_order'] as const) if (next[k]) next[k] = [...new Set(next[k])];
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

/**
 * A form's or bar's hidden names with `name` shown again or hidden, planned on the newest document answered. The last
 * one shown is never hidden, as a form or bar with none left shows them all (blockProps); two hidden at once while
 * the first is saved are caught here, where the buttons cannot know yet (reviews #105, #107).
 */
export function setHidden(names: readonly string[], hidden: string[] | undefined, name: string, show: boolean): string[] | undefined {
  if (show) return hidden?.filter((n) => n !== name);
  const next = [...(hidden ?? []), name]; // each name once is setEntry's
  return names.some((n) => !next.includes(n)) ? next : hidden;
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

/** `doc` with the glossary entry of `id` set (`null`: removed, the pack's words again). */
export function setTerm(doc: Doc, id: string, entry: TermEntry | null): Doc {
  const terms = { ...(doc.terms ?? {}) };
  if (entry && Object.keys(entry.words).length > 0) terms[id] = entry;
  else delete terms[id];
  const { terms: _, ...rest } = doc;
  return Object.keys(terms).length ? { ...rest, terms } : rest;
}

const capital = (w: string) => w.charAt(0).toUpperCase() + w.slice(1);

/** The (pack word, tenant word) pairs of one term in `lang`, each also with a leading capital, longest first. */
export function termPairs(decl: TermDecl, entry: TermEntry | undefined, lang: string): [string, string][] {
  const from = decl.words[lang];
  const to = entry?.words[lang];
  if (!from || !to) return [];
  const out: [string, string][] = [];
  for (const f of ['one', 'other'] as const) if (from[f]) out.push([capital(from[f]), capital(to[f])], [from[f], to[f]]);
  return out.sort((a, b) => [...b[0]].length - [...a[0]].length);
}

const WORD = /[\p{L}\p{N}]/u;

/** `text` cut where whole words of `pairs` are replaced (the server's rule: a boundary is not a letter or digit). */
export function replaceWords(text: string, pairs: [string, string][]): { text: string; replaced: boolean }[] {
  const out: { text: string; replaced: boolean }[] = [];
  const push = (t: string, replaced: boolean) => {
    const last = out[out.length - 1];
    if (last && !last.replaced && !replaced) last.text += t;
    else out.push({ text: t, replaced });
  };
  let i = 0;
  let prevWord = false;
  while (i < text.length) {
    const rest = text.slice(i);
    const hit = prevWord ? undefined : pairs.find(([f]) => rest.startsWith(f) && !WORD.test([...rest.slice(f.length)][0] ?? ''));
    if (hit) {
      push(hit[1], true);
      i += hit[0].length;
      prevWord = true;
      continue;
    }
    const c = [...rest][0];
    push(c, false);
    prevWord = WORD.test(c);
    i += c.length;
  }
  return out;
}
