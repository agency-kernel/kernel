import { LANGUAGES, useLang, type T } from './i18n';
import { hashFor, PAGES, SECTIONS, type Page, type Where } from './routes';

/** The first page of a menu item: where its link goes. */
const first = (w: Where, section: string): Page => PAGES.find((p) => p.console === w.console && p.section === section)!;

const to = (w: Where, page: string) => hashFor(w.console === 'agency' ? { ...w, page } : { console: 'platform', page });

/**
 * The menu of the console the route is in. The agency console names the agency and has its six items; the platform
 * console has its own. Neither links to the other: the platform team reaches an agency from Agencies.
 */
export function Nav({ where, t, open, onSignOut }: { where: Where; t: T; open: boolean; onSignOut: () => void }) {
  const section = PAGES.find((p) => p.console === where.console && p.id === where.page)?.section;
  return (
    <nav className={`side${open ? ' open' : ''}`} aria-label={t('nav.label')} id="console-nav">
      <ul>
        {SECTIONS.filter((s) => s.console === where.console).map((s) => (
          <li key={s.id}>
            <a className="nav-link" href={to(where, first(where, s.id).id)} aria-current={s.id === section ? 'page' : undefined}>
              {t(s.label)}
            </a>
          </li>
        ))}
      </ul>
      <LanguageChoice />
      <button type="button" className="sign-out" onClick={onSignOut}>
        {t('signout.action')}
      </button>
    </nav>
  );
}

/** The pages of a menu item that has more than one, as tabs above the page (none for a single page). */
export function Tabs({ where, t }: { where: Where; t: T }) {
  const page = PAGES.find((p) => p.console === where.console && p.id === where.page);
  const pages = PAGES.filter((p) => p.console === where.console && p.section === page?.section);
  const section = SECTIONS.find((s) => s.console === where.console && s.id === page?.section);
  if (pages.length < 2 || !section) return null;
  return (
    <nav className="tabs" aria-label={t(section.label)}>
      {pages.map((p) => (
        <a key={p.id} href={to(where, p.id)} aria-current={p.id === where.page ? 'page' : undefined}>
          {t(p.label)}
        </a>
      ))}
    </nav>
  );
}

/** Over every page of an agency the platform team opened: whose console this is, and the way back. */
export function OperatorBanner({ name, t }: { name: string; t: T }) {
  return (
    <p className="operator-banner" role="note" data-testid="operator-banner">
      <span>{t('operator.banner', { agency: name })}</span>
      <a href={hashFor({ console: 'platform', page: 'agencies' })}>{t('operator.back')}</a>
    </p>
  );
}

/**
 * The console's language, in both consoles and when signed out: every language it has text for, each named in
 * itself. Separate from the languages of the agency's own texts, which their pages choose.
 */
export function LanguageChoice() {
  const { t, locale, setLocale } = useLang();
  return (
    <label className="language">
      <span>{t('lang.label')}</span>
      <select value={locale} onChange={(e) => setLocale(e.target.value)} data-testid="console-language">
        {LANGUAGES.map((l) => (
          <option key={l.code} value={l.code} lang={l.code}>
            {l.name}
          </option>
        ))}
      </select>
    </label>
  );
}
