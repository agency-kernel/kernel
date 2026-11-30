// `mode-switch@1` logic shared by web and native: which options remain, their target arguments, which one is current.

export type ModeOption = { label: string; route: string; args?: Record<string, string>; icon?: string };

/** An option's arguments: a quoted literal, or a path into the page scope (as route actions read them). */
export function optionArgs(o: ModeOption, scope: Record<string, unknown>): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(o.args ?? {})) {
    const val = /^"[^"]*"$/.test(v) ? v.slice(1, -1) : v.split('.').reduce<any>((x, p) => (x == null ? undefined : x[p]), scope);
    out[k] = String(val ?? '');
  }
  return out;
}

/** The current option: the open route, and each of the option's arguments equal to the open page's. */
export function isCurrent(o: ModeOption, route: string, params: Record<string, string>, args: Record<string, string>): boolean {
  return o.route === route && Object.entries(args).every(([k, v]) => (params[k] ?? '') === v);
}

/** The options to draw: well-formed ones only, and none at all when fewer than two remain (nothing to switch). */
export function shownOptions(options: unknown): ModeOption[] {
  const ok = (Array.isArray(options) ? options : []).filter((o): o is ModeOption => !!o && typeof o === 'object' && typeof o.route === 'string' && typeof o.label === 'string');
  return ok.length >= 2 ? ok : [];
}
