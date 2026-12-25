// G9: a page data entry that only a drawer reads waits for the drawer. A drawer is open while its route argument
// (`open_on`) is set; an entry whose arguments read that argument (`params.<open_on>`) is not run while it is absent,
// so a closed drawer sends no query (no empty-id request, no warning) and the entry reads as no rows.

/** The route arguments that open a drawer somewhere in the page tree. */
export function drawerParams(root: unknown): Set<string> {
  const out = new Set<string>();
  const visit = (n: any) => {
    if (!n || typeof n !== 'object') return;
    if (Array.isArray(n)) return n.forEach(visit);
    if (typeof n.drawer?.open_on === 'string') out.add(n.drawer.open_on);
    if (Array.isArray(n.children)) n.children.forEach(visit);
  };
  visit(root);
  return out;
}

/** The route arguments an entry's argument expressions read (`params.<name>`, bare or inside an expression). */
function paramsRead(args: Record<string, string> | undefined): string[] {
  return Object.values(args ?? {}).flatMap((e) => [...String(e).matchAll(/\bparams\.([A-Za-z_]\w*)/g)].map((m) => m[1]));
}

/** The page data entries that wait on a closed drawer: they read a drawer's `open_on` argument, which is absent. */
export function idleEntries(root: unknown, data: Record<string, { args?: Record<string, string> }>, params: Record<string, unknown>): Set<string> {
  const opens = drawerParams(root);
  const absent = (p: string) => opens.has(p) && (params[p] === undefined || params[p] === null || params[p] === '');
  return new Set(Object.entries(data).filter(([, b]) => paramsRead(b.args).some(absent)).map(([n]) => n));
}

/** A list's own wording of option and state values (`option_labels`), by field then value. */
export type ValueWording = Record<string, Record<string, string>>;

/**
 * G-PCL-16: the wording a drawer's blocks take from the lists that open it, so a value reads the same in the list and in
 * the record opened from it. An opener is a list of the page whose row link (`row_action`) or create link (`create`)
 * sets the drawer's `open_on` argument; a link inside another drawer (a detail's edit action) leads back to that
 * drawer's own openers. The drawer is worded only when every opener words values the same (equal `option_labels`,
 * none empty): a drawer opened from two lists that word it differently, or from one that words nothing, keeps the
 * entity's own labels (rev5 #197). `queries` are the openers' queries; the caller checks they list one entity.
 */
export function openerWording(root: unknown, openOn: string): { queries: string[]; labels: ValueWording } | undefined {
  const openers: { query: string; labels: ValueWording | undefined }[] = [];
  collectOpeners(root, openOn, new Set(), openers);
  if (openers.length === 0) return undefined;
  const key = (l: ValueWording | undefined) => (l && Object.keys(l).length ? stable(l) : '');
  const first = key(openers[0].labels);
  if (!first || openers.some((o) => key(o.labels) !== first)) return undefined;
  return { queries: [...new Set(openers.map((o) => o.query))], labels: openers[0].labels! };
}

/** Every list that opens `openOn`, directly or through a drawer whose link opens it; a drawer already met adds none. */
function collectOpeners(root: unknown, openOn: string, seen: Set<string>, out: { query: string; labels: ValueWording | undefined }[]) {
  if (seen.has(openOn)) return;
  seen.add(openOn);
  const sets = (link: any) => !!link && typeof link === 'object' && !!link.args && typeof link.args === 'object' && openOn in link.args;
  const via: string[] = [];
  const visit = (n: any, drawer: string | undefined) => {
    if (!n || typeof n !== 'object') return;
    if (Array.isArray(n)) return n.forEach((x) => visit(x, drawer));
    const inside = typeof n.drawer?.open_on === 'string' ? n.drawer.open_on : drawer;
    if (n.type === 'block') {
      const p = n.props ?? {};
      if (typeof p.query === 'string' && (sets(p.row_action) || sets(p.create))) out.push({ query: p.query, labels: p.option_labels });
      if (inside && (n.actions ?? []).some(sets)) via.push(inside);
    }
    for (const v of Object.values(n)) if (v && typeof v === 'object') visit(v, inside);
  };
  visit(root, undefined);
  for (const d of via) collectOpeners(root, d, seen, out);
}

/** A JSON text of a wording with its keys in order, so two equal wordings compare equal. */
function stable(l: ValueWording): string {
  return JSON.stringify(Object.keys(l).sort().map((f) => [f, Object.keys(l[f]).sort().map((v) => [v, l[f][v]])]));
}
