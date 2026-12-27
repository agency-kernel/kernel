// The shell's modes (`mode-switch@1`, G-PCC-PW11), shared by the web and native blocks and the host: which options
// remain, their target arguments, which one is current, and the mode last chosen in a tab. The host reads the shell
// switch's current mode into the page scope as `context.mode` (k-query-context-args), so a query's args can name it.

export type ModeOption = { label: string; route: string; args?: Record<string, string>; icon?: string; id?: string };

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

/** The navigation items a page's mode is read from: their route and the modes they name (G-PCC-PW11). */
export type ModeItem = { route?: string; contexts?: string[] };

/**
 * G-PCC-PW11: the option to mark on the open page, or -1. In order:
 * - an option whose own route and arguments are open (`isCurrent`);
 * - else the modes of the navigation items for the open route (their `contexts`): the one shown option they name;
 * - else the mode last chosen in this tab, while the page names it or names no mode.
 * `fixed` says the mode came from the page itself (keep it as the last one chosen), not from the memory.
 */
export function currentMode(
  options: ModeOption[],
  route: string,
  params: Record<string, string>,
  argsOf: (o: ModeOption) => Record<string, string>,
  items: ModeItem[],
  last: string | undefined,
): { index: number; fixed: boolean } {
  const own = options.findIndex((o) => isCurrent(o, route, params, argsOf(o)));
  if (own >= 0) return { index: own, fixed: true };
  const named = new Set(items.filter((i) => i.route === route).flatMap((i) => i.contexts ?? []));
  const hits = options.flatMap((o, i) => (o.id !== undefined && named.has(o.id) ? [i] : []));
  if (hits.length === 1) return { index: hits[0], fixed: true };
  const kept = last === undefined ? -1 : options.findIndex((o) => o.id === last);
  if (kept >= 0 && (named.size === 0 || hits.includes(kept))) return { index: kept, fixed: false };
  return { index: -1, fixed: false };
}

const lastInMemory = new Map<string, string>();
const lastKey = (node: string) => `s4.mode.${node}`;
/** The mode last chosen in this tab on one switch (its node id: the shell's, or a block's): the tab's session storage
 * where there is one (the web), else memory (native). */
export function lastMode(node: string): string | undefined {
  try {
    return globalThis.sessionStorage?.getItem(lastKey(node)) ?? lastInMemory.get(node);
  } catch {
    return lastInMemory.get(node);
  }
}
export function keepMode(node: string, id: string | undefined): void {
  if (id === undefined) return;
  lastInMemory.set(node, id);
  try {
    globalThis.sessionStorage?.setItem(lastKey(node), id);
  } catch {
    // storage refused (private mode): memory only
  }
}

/** The node id the web and native shells give their mode switch (`nav.mode_switch`). */
export const SHELL_MODE_SWITCH = 'shell-mode-switch';

/**
 * k-query-context-args: the id of the shell mode switch's current option, as the switch marks it (`currentMode`), or
 * '' when the navigation has no switch, fewer than two options remain or none is current. A page's query args read
 * it as `context.mode`; it narrows what the page asks for, the server still decides what may be read.
 */
export function contextMode(nav: { mode_switch?: { options?: unknown }; items?: ModeItem[]; more?: ModeItem[] } | undefined, route: string, scope: Record<string, unknown>): string {
  const options = shownOptions(nav?.mode_switch?.options);
  if (!options.length) return '';
  const params = (scope.params ?? {}) as Record<string, string>;
  const items = [...(nav?.items ?? []), ...(nav?.more ?? [])];
  const mode = currentMode(options, route, params, (o) => optionArgs(o, scope), items, lastMode(SHELL_MODE_SWITCH));
  return options[mode.index]?.id ?? '';
}
