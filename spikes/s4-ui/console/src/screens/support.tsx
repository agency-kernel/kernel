// Plain words on the Screens pages (bo-ux-plain-words): a screen goes by its name, and the ids support asks for sit
// under a "Details" fold.
import { useLang } from '../i18n';
import { SupportName } from '../pages/state';
import type { ST } from './i18n';
import type { Overlays } from './model';

/** A screen's plain name in the console's language: its entity's label, never its id. */
export function screenName(s: Overlays['screens'][number] | undefined, locale: string, t: ST): string {
  return s?.names?.[locale] ?? s?.names?.en ?? t('screens.unnamed');
}

/** The ids support asks for, under the console's shared "Details" fold so nobody reads them by accident. */
export function SupportDetails({ names }: { names: string[] }) {
  const { t } = useLang();
  return <SupportName name={names.join(', ')} t={t} />;
}
