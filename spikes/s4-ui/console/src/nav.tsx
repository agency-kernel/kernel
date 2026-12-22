import type { T } from './i18n';
import { hashFor, PAGES, SECTIONS, type Page, type Where } from './routes';

/** The first page of a menu item: where its link goes. */
const first = (w: Where, section: string): Page => PAGES.find((p) => p.console === w.console && p.section === section)!;

const to = (w: Where, page: string) => hashFor(w.console === 'agency' ? { ...w, page } : { console: 'platform', page });

/**
 * The menu of the console the route is in: the agency console's six items, or the platform console's. Neither links
 * to the other.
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
      <button type="button" className="sign-out" onClick={onSignOut}>
        {t('signout.action')}
      </button>
    </nav>
  );
}
