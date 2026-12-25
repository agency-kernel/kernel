import type { ReactNode } from 'react';
import type { Key, T } from '../i18n';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import { agencyHash } from '../routes';
import type { Loaded } from '../source';
import type { MessagesConfig } from './messages';
import type { ModulesConfig } from './modules';
import { zonedTime, type Versions } from './publish';
import type { Explain } from './settings';
import { failed } from './state';
import type { AuditPage } from './activity';
import { environmentOf, placementOf, TenantState, type TenantList } from './tenants';
import { Find, LastChange, ToLookAt, type FailedMessages } from './home';

export type OverviewSources = {
  /** the platform team's agency list: only when the platform team opened the agency */
  tenants?: Loaded<TenantList>;
  settings: Loaded<Explain>;
  modules: Loaded<ModulesConfig>;
  messages: Loaded<MessagesConfig>;
  versions: Loaded<Versions>;
  failed: Loaded<FailedMessages>;
  audit: Loaded<AuditPage>;
};
type Edit = { connected: boolean; server?: { state: string; message?: string; status?: number }; draft: Draft };

/**
 * The agency's home (bo-ux-home): what would you like to change, what to look at, the last change, then one card per
 * area, each a summary of what its own page reads, linking to it. A card whose endpoint has not landed says so on its
 * own; the others still show (never a number the endpoint did not give). Setup steps wait for an endpoint. The
 * agency card (its state, environment, where its data lives) shows only to the platform team that opened it.
 */
export function OverviewPage({ s, t, tenant, locale, edit }: { s: OverviewSources; t: T; tenant: string; locale: string; edit: Edit }) {
  // times read in the tenant's live zone and name it, as on Publish: the zone setting, else UTC
  const zone = (s.settings.state === 'ok' && s.settings.data.items.find((x) => x.key === 'tenant.time_zone')?.value) || 'UTC';
  const when = zonedTime(locale, String(zone));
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
              <strong>{row.name}</strong> <TenantState r={row} t={t} locale={locale} />
            </p>
            <p>{t('overview.tenant_line', { environment: environmentOf(row, t), placement: placementOf(row, t) })}</p>
          </>
        );
      }))}
      <Find t={t} tenant={tenant} settings={s.settings} />
      <ToLookAt t={t} v={s.failed} />
      <LastChange t={t} v={s.audit} tenant={tenant} locale={locale} />
      {card('publish', 'overview.changes', (
        <>
          {edit.connected ? (
            <p data-pending={pending}>{pending ? t('overview.pending', { n: pending }) : t('overview.pending_none')}</p>
          ) : (
            <>
              {edit.server?.state === 'absent' && <p className="muted" data-state="not-wired">{t('overview.draft_not_wired', { endpoint: DRAFT_ENDPOINT })}</p>}
              {edit.server?.state === 'error' && <p className="error" role="alert" data-state="draft-unavailable">{failed(edit.server as { message: string; status?: number }, t)}</p>}
            </>
          )}
          {summary(s.versions, t, (d) => {
            const live = d.items.find((h) => h.version === d.live);
            return (
              <>
                <p>{live ? t('overview.live', { version: live.version, at: when(live.at) }) : t('overview.never')}</p>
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
        const texts = d.templates.flatMap((tpl) => Object.values(tpl.texts ?? {}).flatMap((byLocale) => Object.values(byLocale)));
        return <p>{t('overview.messages', { n: texts.filter((x) => x.tenant !== null).length, total: texts.length })}</p>;
      }))}
    </div>
  );
}

/** A card's line for one source: its summary once loaded, else the state in one line. */
function summary<D>(v: Loaded<D>, t: T, body: (d: D) => ReactNode): ReactNode {
  if (v.state === 'not-connected') return <p className="muted" data-state="not-connected">{t('overview.not_connected', { endpoint: v.endpoint })}</p>;
  if (v.state === 'loading') return <p className="muted">{t('state.loading')}</p>;
  if (v.state === 'error') return <p className="error" role="alert">{failed(v, t)}</p>;
  return body(v.data);
}
