// Plain words on the Screens pages (bo-ux-plain-words): a screen goes by its name, and the ids support asks for sit
// under a "Details" fold.
import type { ST } from './i18n';
import type { Overlays } from './model';

/** A screen's plain name in the console's language: its entity's label, never its id. */
export function screenName(s: Overlays['screens'][number] | undefined, locale: string, t: ST): string {
  return s?.names?.[locale] ?? s?.names?.en ?? t('screens.unnamed');
}

/** The ids support asks for, folded under "Details" so nobody reads them by accident. */
export function SupportDetails({ t, names }: { t: ST; names: string[] }) {
  return (
    <details className="support">
      <summary>{t('screens.details')}</summary>
      <span className="muted small">{t('screens.support_name', { name: names.join(', ') })}</span>
    </details>
  );
}
