// The segmented widget's logic, shared by the web and native renderers: when it fits, and how the keyboard moves.
import { SEGMENTED_MAX_OPTIONS } from '@s4/schema';

export type SegOption = { value: string; label: string };

/** Whether a field shows as a segmented row: 2 to SEGMENTED_MAX_OPTIONS options, each with a label. */
export function segmentedFits(options: unknown): options is SegOption[] {
  return Array.isArray(options) && options.length >= 2 && options.length <= SEGMENTED_MAX_OPTIONS && options.every((o) => o && typeof o.value === 'string' && typeof o.label === 'string' && o.label !== '');
}

/** The option a key moves to from `i` (radio group: arrows wrap, Home / End jump); null for any other key. */
export function moveTo(i: number, key: string, n: number): number | null {
  if (n <= 0) return null;
  const from = i < 0 ? 0 : i;
  switch (key) {
    case 'ArrowRight':
    case 'ArrowDown':
      return i < 0 ? 0 : (from + 1) % n;
    case 'ArrowLeft':
    case 'ArrowUp':
      return i < 0 ? n - 1 : (from - 1 + n) % n;
    case 'Home':
      return 0;
    case 'End':
      return n - 1;
    default:
      return null;
  }
}

/** The value after choosing `v`: a nullable field takes a second press on the chosen option as clearing it. */
export const choose = (current: unknown, v: string, nullable: boolean): string | null => (nullable && current === v ? null : v);
