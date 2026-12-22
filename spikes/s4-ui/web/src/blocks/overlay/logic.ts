// G-RESP-4: keyboard rules of a modal overlay (drawer, dialog), shared by the web overlay and its tests (no DOM here).

/** What can take focus inside an overlay (disabled controls and tabindex -1 left out). */
export const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * Where Tab goes at the edges of a modal overlay: from the last focusable to the first, Shift+Tab from the first (or
 * from the overlay itself, `at` -1) to the last. `null`: not at an edge, the browser moves focus as usual. An overlay
 * with nothing focusable keeps focus on itself (-1).
 */
export function wrapTab(at: number, count: number, shift: boolean): number | null {
  if (count === 0) return -1;
  if (shift) return at <= 0 ? count - 1 : null;
  return at === count - 1 ? 0 : null;
}
