import type { ReactNode } from 'react';
import type { Key, T } from '../i18n';
import type { Draft } from '../draft';
import { agencyHash } from '../routes';
import type { Loaded } from '../source';
import type { MessagesConfig } from './messages';
import type { ModulesConfig } from './modules';
import type { Versions } from './publish';
import type { Explain } from './settings';
import type { TenantList } from './tenants';

export type OverviewSources = {
  /** the platform team's agency list: only when the platform team opened the agency */
  tenants?: Loaded<TenantList>;
  settings: Loaded<Explain>;
  modules: Loaded<ModulesConfig>;
  messages: Loaded<MessagesConfig>;
  versions: Loaded<Versions>;
};
type Edit = { connected: boolean; draft: Draft };

const STATUS = { live: 'tenants.status.live', setup: 'tenants.status.setup', suspended: 'tenants.status.suspended' } as const;
const DRAFT_ENDPOINT = 'GET /v1/config/draft';

/**
 * The tenant's home: one card per area, each a summary of what its own page reads, linking to it. A card whose
 * endpoint has not landed says so on its own; the others still show (never a number the endpoint did not give).
 */
export function OverviewPage({ s, t, tenant, locale, edit }: { s: OverviewSources; t: T; tenant: string; locale: string; edit: Edit }) {
  // times read in the tenant's live zone and name it, as on Publish: the zone setting, else the tenant list's, else UTC
  const zone = (s.settings.state === 'ok' && s.settings.data.items.find((x) => x.key === 'tenant.time_zone')?.value) ||
    (s.tenants?.state === 'ok' && s.tenants.data.items.find((r) => r.id === tenant)?.time_zone) || 'UTC';
  const shownZone = String(zone);
  const date = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: shownZone });
  const when = (iso: string) => `${date.format(new Date(iso))} ${shownZone}`;
  const card = (page: string, label: Key, body: ReactNode) => (
    <section className="card" data-card={page}>
      {/* the agency card is this page: no link to itself */}
      <h2>{page === 'home' ? t(label) : <a href={agencyHash(tenant, page)}>{t(label)}</a>}</h2>
      {body}
    </section>
  );
  const pending = Object.keys(edit.draft).length;
  return (
    <div className="overview">
      {s.tenants && card('home', 'overview.tenant', summary(s.tenants, t, (d) => {
        const row = d.items.find((r) => r.id === tenant);
        if (!row) return <p>{t('overview.tenant_unknown', { tenant })}</p>;
        return (
          <>
            <p>
              <strong>{row.name}</strong> <span className={`chip status-${row.status}`}>{t(STATUS[row.status])}</span>
            </p>
            <p>{t('overview.tenant_line', { domain: row.domain, pack: `${row.pack.name} ${row.pack.version}`, zone: row.time_zone })}</p>
          </>
        );
      }))}
      {card('publish', 'overview.changes', (
        <>
          {edit.connected ? (
            <p data-pending={pending}>{pending ? t('overview.pending', { n: pending }) : t('overview.pending_none')}</p>
          ) : (
            <p className="muted">{t('overview.not_connected', { endpoint: DRAFT_ENDPOINT })}</p>
          )}
          {summary(s.versions, t, (d) => {
            const live = d.items.find((h) => h.version === d.live);
            const next = d.items.filter((h) => h.scheduled && h.version > d.live).sort((a, b) => a.version - b.version)[0];
            return (
              <>
                <p>{live ? t('overview.live', { version: live.version, at: when(live.at), by: live.by }) : t('overview.never')}</p>
                {next?.scheduled && <p>{t('overview.next', { version: next.version, at: when(next.scheduled) })}</p>}
              </>
            );
          })}
        </>
      ))}
      {card('settings', 'page.tenant.settings', summary(s.settings, t, (d) => (
        <p>{t('overview.settings', { n: d.items.filter((i) => i.source === 'tenant').length, total: d.items.length })}</p>
      )))}
      {card('modules', 'page.tenant.modules', summary(s.modules, t, (d) => {
        const on = new Set(d.enabled.tenant ?? d.enabled.pack);
        const paused = new Set([...d.paused.platform, ...d.paused.tenant]);
        return (
          <>
            <p>{t('overview.modules', { n: d.modules.filter((m) => on.has(m.id)).length, total: d.modules.length })}</p>
            <p>{t('overview.paused', { n: d.automations.filter((a) => paused.has(a.id)).length, total: d.automations.length })}</p>
          </>
        );
      }))}
      {card('messages', 'menu.agency.messages', summary(s.messages, t, (d) => {
        const texts = d.templates.flatMap((tpl) => Object.values(tpl.texts).flatMap((byLocale) => Object.values(byLocale)));
        return <p>{t('overview.messages', { n: texts.filter((x) => x.tenant !== null).length, total: texts.length })}</p>;
      }))}
    </div>
  );
}

/** A card's line for one source: its summary once loaded, else the state in one line. */
function summary<D>(v: Loaded<D>, t: T, body: (d: D) => ReactNode): ReactNode {
  if (v.state === 'not-connected') return <p className="muted" data-state="not-connected">{t('overview.not_connected', { endpoint: v.endpoint })}</p>;
  if (v.state === 'loading') return <p className="muted">{t('state.loading')}</p>;
  if (v.state === 'error') return <p className="error" role="alert">{t('state.error', { message: v.message })}</p>;
  return body(v.data);
}
