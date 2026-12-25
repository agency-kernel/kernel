import type { Key, T } from '../i18n';
import type { Loaded } from '../source';
import { Resourced, SupportName } from './state';
import { environmentOf } from './tenants';

/** One agency of `GET /v1/platform/connections` (crates/server/src/platform/connections.rs, ADR 029 and 037): the
 *  state of each of its connections and nothing else of them, no setting, key or recipient. */
export type AgencyHealth = {
  id: string; name: string; environment: string; suspended_at: string | null;
  /** false: its data did not answer in time just now (2 s; a database silent twice is not asked again for its other
   *  agencies). Its connections are then unknown, never none. */
  reachable: boolean;
  connections: { kind: string; provider: string; state: string; last_failure: string | null; changed_at: string }[];
};
export type Health = { items: AgencyHealth[] };

const STATE: Record<string, Key> = { off: 'connections.state.off', testing: 'connections.state.testing', on: 'connections.state.on', failing: 'connections.state.failing' };

/** Every agency's connections, for the three operator roles: a failing one stands out, an agency whose data did not
 *  answer says so and can be asked again, and an agency with no connection is told apart from one not reachable. */
export function HealthPage({ v, t, locale, again }: { v: Loaded<Health>; t: T; locale: string; again: () => void }) {
  const when = (at: string) => t('activity.at', { at: new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' }).format(new Date(at)) });
  return (
    <Resourced v={v} t={t}>
      {(d) => {
        const away = d.items.filter((a) => !a.reachable).length;
        const failing = d.items.filter((a) => a.connections.some((c) => c.state === 'failing')).length;
        return (
          <section className="card" data-section="health">
            <h2>{t('health.title')}</h2>
            <p className="muted">{t('health.note')}</p>
            <p data-testid="health-summary">
              {t('health.summary', { n: d.items.length, failing, away })}{' '}
              {away > 0 && <button type="button" className="btn quiet" onClick={again}>{t('health.again')}</button>}
            </p>
            {d.items.length === 0 ? <p className="muted">{t('health.none')}</p> : (
              <div className="table-box">
                <table>
                  <thead>
                    <tr>
                      <th scope="col">{t('health.col.agency')}</th>
                      <th scope="col">{t('connections.col.kind')}</th>
                      <th scope="col">{t('connections.col.provider')}</th>
                      <th scope="col">{t('connections.col.state')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {d.items.flatMap((a) => {
                      const head = (span: number) => (
                        <th scope="row" rowSpan={span}>
                          {a.name}
                          <p className="muted">{environmentOf(a, t)}{a.suspended_at && ` · ${t('health.suspended')}`}</p>
                        </th>
                      );
                      if (!a.reachable)
                        return [<tr key={a.id} data-agency={a.id} data-reachable="false">{head(1)}<td colSpan={3}>{t('health.away')}</td></tr>];
                      if (!a.connections.length)
                        return [<tr key={a.id} data-agency={a.id}>{head(1)}<td colSpan={3} className="muted">{t('health.no_connection')}</td></tr>];
                      return a.connections.map((c, i) => (
                        <tr key={`${a.id}:${c.kind}`} data-agency={a.id} data-kind={c.kind}>
                          {i === 0 && head(a.connections.length)}
                          <td>{c.kind}</td>
                          <td>{c.provider}</td>
                          <td>
                            <span className={`chip state-${c.state}`}>{STATE[c.state] ? t(STATE[c.state]) : c.state}</span>
                            <p className="muted">{when(c.changed_at)}</p>
                            {c.last_failure && <SupportName name={c.last_failure} t={t} />}
                          </td>
                        </tr>
                      ));
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        );
      }}
    </Resourced>
  );
}
