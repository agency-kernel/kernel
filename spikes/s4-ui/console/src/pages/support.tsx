import { useState } from 'react';
import type { Key, T } from '../i18n';
import type { Loaded } from '../source';
import { AccessTab, type Grants } from './access';
import { Activity } from './activity';
import type { TenantList } from './tenants';
import { Resourced, SupportName } from './state';

/** `GET /v1/platform/operators` (crates/server/src/platform/mod.rs): the platform team, with who is asking (`you`). */
export type OperatorList = { items: { id: string; email: string; role: string; created_at: string; you: boolean }[] };

/**
 * Each role by name. Not what it may do: the operator policies (crates/kernel/src/platform/operators.cedar) decide
 * that, and today every role has the same single right, so a list of rights here would claim more than is granted.
 */
const ROLE: Record<string, Key> = {
  platform_admin: 'support.role.platform_admin',
  support: 'support.role.support',
  read_only: 'support.role.read_only',
};
const TABS = ['access', 'activity', 'team'] as const;
type Tab = (typeof TABS)[number];
const TAB: Record<Tab, Key> = { access: 'support.tab.access', activity: 'support.tab.activity', team: 'support.tab.team' };

/**
 * Support & team: support access to an agency's data, the platform's activity, and the team; the page opens on the team.
 */
export function SupportPage({ team, grants, changed, t, locale, token, agencies }: { team: Loaded<OperatorList>; grants: Loaded<Grants>; changed: () => void; t: T; locale: string; token?: string; agencies: Loaded<TenantList> }) {
  const [tab, setTab] = useState<Tab>('team');
  return (
    <div className="support-page">
      <div className="pills tabs-row" role="group" aria-label={t('support.sections')}>
        {TABS.map((x) => (
          <button key={x} type="button" aria-pressed={x === tab} onClick={() => setTab(x)}>
            {t(TAB[x])}
          </button>
        ))}
      </div>
      {tab === 'access' && <AccessTab v={grants} t={t} locale={locale} token={token} agencies={agencies} team={team} changed={changed} />}
      {tab === 'activity' && <Activity t={t} locale={locale} token={token} agencies={agencies} />}
      {tab === 'team' && <Team v={team} t={t} locale={locale} />}
    </div>
  );
}

function Team({ v, t, locale }: { v: Loaded<OperatorList>; t: T; locale: string }) {
  const date = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeZone: 'UTC' });
  return (
    <section className="card" data-section="team">
      <div className="card-head">
        <h2>{t('support.team.title')}</h2>
        <button type="button" className="btn primary" disabled aria-describedby="invite-later">
          {t('support.team.invite')}
        </button>
      </div>
      <p className="muted" id="invite-later">
        {t('support.team.invite_later')}
      </p>
      <Resourced v={v} t={t}>
        {(d) => (
          <div className="table-box">
            <table>
              <thead>
                <tr>
                  <th scope="col">{t('support.team.col.who')}</th>
                  <th scope="col">{t('support.team.col.can')}</th>
                  <th scope="col">{t('support.team.col.added')}</th>
                </tr>
              </thead>
              <tbody>
                {d.items.map((o) => (
                  <tr key={o.id} data-operator={o.id} aria-current={o.you ? 'true' : undefined}>
                    <th scope="row">
                      {o.email}
                      {o.you && ` ${t('support.team.you')}`}
                    </th>
                    <td>{ROLE[o.role] ? t(ROLE[o.role]) : <>{t('support.role.other')} <SupportName name={o.role} t={t} /></>}</td>
                    <td>{date.format(new Date(o.created_at))}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Resourced>
      <p className="muted">{t('support.team.apart')}</p>
    </section>
  );
}
