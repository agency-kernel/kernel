import type { Key, T } from '../i18n';
import type { Loaded } from '../source';
import { ACTION, type AuditPage } from './activity';
import { failed, Resourced } from './state';

/** `GET /v1/platform/overview` (crates/server/src/platform/overview.rs, ADR 029): counts only, no agency and no person.
 *  `unreachable`: agencies whose data did not answer; their support grants are not in the support numbers. */
export type Overview = {
  tenants_active: number; tenants_suspended: number; support_live: number; support_waiting: number;
  operator_requests_waiting: number; unreachable: number;
};

const NEWEST = 3;

/** The platform team's home: what waits for a second person, how many agencies stand where, the newest changes. A
 *  number the server did not count is never shown as a count: with agencies not reachable, "at least". */
export function PlatformHome({ v, log, t, locale, again }: { v: Loaded<Overview>; log: Loaded<AuditPage>; t: T; locale: string; again: () => void }) {
  const at = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  return (
    <div className="platform-home">
      <Resourced v={v} t={t}>
        {(d) => {
          const away = d.unreachable > 0;
          const things = d.support_waiting + d.operator_requests_waiting;
          // what waits on an operator, each with where to answer it
          const rows: [number, Key, string][] = [
            [d.support_waiting, away ? 'home.platform.support_waiting_least' : 'home.platform.support_waiting', '#/platform/support'],
            [d.operator_requests_waiting, 'home.platform.requests_waiting', '#/platform/support'],
          ];
          return (
            <>
              <header className="home-head">
                <h2 data-things={things}>
                  {things ? t(away ? 'home.platform.things_least' : 'home.platform.things', { n: things }) : t(away ? 'home.platform.nothing_counted' : 'home.platform.nothing')}
                </h2>
                <a className="btn primary" href="#/platform/agencies">{t('home.platform.add')}</a>
              </header>
              {away && (
                <p className="card note" role="note" data-state="unreachable">
                  {t(d.unreachable === 1 ? 'home.platform.unreachable_one' : 'home.platform.unreachable', { n: d.unreachable })}{' '}
                  <button type="button" className="btn quiet" onClick={again}>{t('home.platform.again')}</button>
                </p>
              )}
              {things > 0 && (
                <section className="card" aria-label={t('home.platform.needs')}>
                  {rows.filter(([n]) => n > 0).map(([n, key, href]) => (
                    <p key={key} className="need">
                      <span>{t(key, { n })}</span> <a href={href}>{t('home.platform.answer')}</a>
                    </p>
                  ))}
                </section>
              )}
              <section className="card" data-card="agencies">
                <h3><a href="#/platform/agencies">{t('menu.platform.agencies')}</a></h3>
                <p>{t('home.platform.agencies', { active: d.tenants_active, suspended: d.tenants_suspended })}</p>
                <p>{t(away ? 'home.platform.support_live_least' : 'home.platform.support_live', { n: d.support_live })}</p>
              </section>
            </>
          );
        }}
      </Resourced>
      <section className="card" data-card="last-changes">
        <h3>{t('home.platform.last_changes')}</h3>
        {log.state === 'ok' ? (
          log.data.items.length ? (
            <ul>
              {log.data.items.slice(0, NEWEST).map((r) => (
                <li key={r.id}>
                  {ACTION[r.action] ? t(ACTION[r.action]) : r.action}: {r.actor_email ?? t('activity.person', { id: r.actor })}{' '}
                  <span className="muted">{t('activity.at', { at: at.format(new Date(r.at)) })}</span>
                </li>
              ))}
            </ul>
          ) : <p className="muted">{t('home.platform.no_change')}</p>
        ) : log.state === 'error' ? <p className="error" role="alert">{failed(log, t)}</p> : <p className="muted">{t('state.loading')}</p>}
        <a href="#/platform/support">{t('home.platform.see_all')}</a>
      </section>
    </div>
  );
}
