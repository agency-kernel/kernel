// The shell's toast stack, platform-neutral: which toasts are shown, how long each stays, how a command result
// becomes one. The web renderer (toasts.tsx) draws the list this keeps; tones come from the tone registry.
import type { ToneName } from '@s4/runtime';

/** The tones a toast can take (a subset of the tone registry). */
export const TOAST_TONES = ['success', 'danger', 'info'] as const satisfies readonly ToneName[];
export type ToastTone = (typeof TOAST_TONES)[number];

export type Toast = { id: number; text: string; tone: ToastTone };

/** At most this many toasts are shown at once. */
export const TOAST_MAX = 3;
/** A success or info toast closes itself after this long; a danger toast stays until closed. */
export const TOAST_MS = 5000;

/** A tone name, or `info` for anything a toast does not take (unknown renders plain, never an error). */
export function toastTone(name: unknown): ToastTone {
  return typeof name === 'string' && (TOAST_TONES as readonly string[]).includes(name) ? (name as ToastTone) : 'info';
}

/** How long a toast stays on its own, in ms; null for one that stays until closed. */
export const toastLifetime = (tone: ToastTone): number | null => (tone === 'danger' ? null : TOAST_MS);

/** Whether a toast is announced assertively (a refusal) rather than politely. */
export const toastAssertive = (tone: ToastTone): boolean => tone === 'danger';

/** The list after adding `t` as the newest. Over TOAST_MAX, the oldest toast that would close by itself goes first,
 * so a refusal still waiting to be read is not pushed out by later successes; only when every toast shown is a
 * refusal does the oldest refusal go. */
export function pushToast(list: readonly Toast[], t: Toast): Toast[] {
  const out = [...list, t];
  while (out.length > TOAST_MAX) {
    const i = out.findIndex((x) => toastLifetime(x.tone) !== null);
    out.splice(i >= 0 && i < out.length - 1 ? i : 0, 1);
  }
  return out;
}

/** The list without the toast `id` (closed by its button or its timer). */
export const dismissToast = (list: readonly Toast[], id: number): Toast[] => list.filter((x) => x.id !== id);

/** The toast a command result message makes: the shell's own "done" text is a success, any other text a refusal. */
export function toastOfResult(text: string, doneText: string | undefined): Omit<Toast, 'id'> {
  return { text, tone: doneText !== undefined && text === doneText ? 'success' : 'danger' };
}
