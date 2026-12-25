// What a popup offers (ADR 036), shared by the web and native renderers.
import type { Popup, PopupAction, PopupState } from '@s4/runtime';

export type PopupButton = { key: string; label: string; what: PopupAction | 'snooze'; primary: boolean };
type Texts = Record<string, string | undefined>;
const text = (s: Texts, k: string) => s[k] ?? k;

/** The buttons in order: the declared ones, then "later" and a way to close, never either on a blocking popup. The
 *  first one that does something is the main one. */
export function popupButtons(p: Popup, s: Texts): PopupButton[] {
  const own = p.actions.filter((a) => !(p.blocking && a.close));
  const main = own.find((a) => !a.close);
  const out: PopupButton[] = own.map((a, i) => ({ key: `a${i}`, label: a.label ?? text(s, 'shell.popup.close'), what: a, primary: a === main }));
  if (p.blocking) return out;
  if (p.snooze) out.push({ key: 'snooze', label: text(s, 'shell.popup.snooze'), what: 'snooze', primary: false });
  if (!own.some((a) => a.close)) out.push({ key: 'close', label: text(s, 'shell.popup.close'), what: { close: true }, primary: false });
  return out;
}

/** The words of a refused button, for the popup it belongs to. */
export function popupError(p: Popup, error: PopupState['error'], s: Texts): string | null {
  if (error?.id !== p.id) return null;
  return s[`reason.${error.reason.code}`] ?? text(s, 'shell.popup.failed');
}
