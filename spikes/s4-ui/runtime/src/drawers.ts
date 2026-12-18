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
