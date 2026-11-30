// `chooser@1` logic shared by both renderers: which options are shown (a label and exactly one target), and the
// action each runs. Options arrive already pruned by the compiler's access walk; anything malformed (an older or
// hand-edited document) is skipped, never an error.
import type { DocAction } from '@s4/schema';

export type ChooserOption = { id: string; label: string; description?: string; icon?: string; tone?: string; route?: string; command?: string; call?: string; args?: Record<string, string> };

/** The options a renderer shows: an id, a label, and a route or a command (a call always comes with its route). */
export function shownOptions(options: unknown): ChooserOption[] {
  if (!Array.isArray(options)) return [];
  return options.filter((o): o is ChooserOption => !!o && typeof o === 'object' && typeof o.id === 'string' && typeof o.label === 'string' && o.label !== '' && (typeof o.route === 'string') !== (typeof o.command === 'string'));
}

/** What choosing an option does: open its route (a call's form is a route), or run its command. */
export function actionOf(o: ChooserOption): DocAction {
  return o.command ? { kind: 'command', command: o.command, ...(o.args ? { args: o.args } : {}), label: o.label } : { kind: 'route', route: o.route!, ...(o.args ? { args: o.args } : {}), label: o.label, ...(o.call ? { call: o.call } : {}) };
}
