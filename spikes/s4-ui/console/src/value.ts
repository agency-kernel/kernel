import type { T } from './i18n';

/** A setting's value in words, on Settings and on Changes & publish alike: a list joined, a map counted, never "[object Object]". */
export function show(t: T, v: unknown): string {
  if (v === null || v === undefined) return '—';
  if (typeof v === 'boolean') return t(v ? 'settings.yes' : 'settings.no');
  if (Array.isArray(v)) return v.length ? v.join(', ') : t('settings.empty_list');
  if (typeof v === 'object') {
    // a map, such as messaging.texts (template, variant, channel, language: text): how many it holds, never "[object Object]"
    const n = leaves(v as object);
    return n ? t('settings.map_count', { n }) : t('settings.map_none');
  }
  return String(v);
}

function leaves(v: object): number {
  return Object.values(v).reduce<number>((n, x) => n + (x && typeof x === 'object' && !Array.isArray(x) ? leaves(x) : 1), 0);
}
