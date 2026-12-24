import { useEffect, useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES, load, type Loaded } from '../source';
import type { TenantList } from './tenants';
import { failed, SupportName } from './state';

/** One row of `GET /v1/platform/audit` (crates/server/src/platform/audit.rs), newest first. */
export type AuditRow = {
  id: string;
  /** null: the platform's own */
  tenant: string | null;
  at: string;
  by_operator: boolean;
  actor: string;
  /** an operator's address; a tenant's own people are named by id only */
  actor_email: string | null;
  action: string;
  object: string;
  from: unknown;
  to: unknown;
  reason: string;
  /** the server wrote the reason: the request carried none */
  reason_generated: boolean;
};
export type AuditPage = { items: AuditRow[]; next: string | null };

const ACTION: Record<string, Key> = {
  'tenant.create': 'activity.action.tenant_create',
  'tenant.set_status': 'activity.action.tenant_set_status',
  'settings.set': 'activity.action.settings_set',
  'settings.unset': 'activity.action.settings_unset',
  'settings.set_for_unit': 'activity.action.settings_set_for_unit',
  'screens.publish': 'activity.action.screens_publish',
};

/** `tenant=`: one agency's rows, `platform` the platform's own, none: all. `before=`: the page after that row. */
async function page(token: string | undefined, scope: string, before: string): Promise<AuditPage> {
  if (FIXTURES) {
    // the fixture is one page, the last
    if (before) return { items: [], next: null };
    const v = await load('audit', token);
    if (v.state !== 'ok') throw Object.assign(new Error(v.state === 'error' ? v.message : v.state), { status: v.state === 'error' ? v.status : undefined });
    const d = v.data as AuditPage;
    return { ...d, items: d.items.filter((r) => !scope || (scope === 'platform' ? r.tenant === null : r.tenant === scope)) };
  }
  const q = new URLSearchParams();
  if (scope) q.set('tenant', scope);
  if (before) q.set('before', before);
  const s = q.toString();
  // the platform's own route: no agency, so no X-Tenant
  return (await call('GET', `/v1/platform/audit${s ? `?${s}` : ''}`, token, '')) as AuditPage;
}

const json = (v: unknown) => (v === null || v === undefined ? '' : JSON.stringify(v));

/** What the platform's people and the agencies' admins changed, with their reasons: every operator reads it. */
export function Activity({ t, locale, token, agencies }: { t: T; locale: string; token?: string; agencies: Loaded<TenantList> }) {
  const [scope, setScope] = useState('');
  const [rows, setRows] = useState<Loaded<AuditRow[]>>({ state: 'loading' });
  const [next, setNext] = useState<string | null>(null);
  const [more, setMore] = useState<'idle' | 'busy' | 'end' | string>('idle');
  // the answer of the scope shown only: one asked for another scope is dropped
  const asked = useRef(0);
  useEffect(() => {
    const n = ++asked.current;
    setRows({ state: 'loading' });
    setMore('idle');
    page(token, scope, '').then(
      (p) => { if (n !== asked.current) return; setRows({ state: 'ok', data: p.items }); setNext(p.next); if (!p.items.length) setMore('end'); },
      (e) => { if (n === asked.current) setRows(why(e)); },
    );
  }, [token, scope]);
  const older = async () => {
    if (!next || more === 'busy') return;
    const n = asked.current;
    setMore('busy');
    try {
      const p = await page(token, scope, next);
      if (n !== asked.current) return;
      setRows((r) => (r.state === 'ok' ? { state: 'ok', data: [...r.data, ...p.items] } : r));
      setNext(p.next);
      setMore(p.items.length ? 'idle' : 'end');
    } catch (e) {
      if (n === asked.current) setMore(failed(why(e), t));
    }
  };
  const names = new Map(agencies.state === 'ok' ? agencies.data.items.map((a) => [a.id, a.name]) : []);
  const at = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  return (
    <section className="card" data-section="activity">
      <div className="card-head">
        <h2>{t('activity.title')}</h2>
        <label className="field inline">
          {t('activity.scope')}
          <select value={scope} onChange={(e) => setScope(e.target.value)}>
            <option value="">{t('activity.scope_all')}</option>
            <option value="platform">{t('activity.platform')}</option>
            {[...names].map(([id, name]) => <option key={id} value={id}>{name}</option>)}
          </select>
        </label>
      </div>
      {rows.state === 'loading' && <p className="muted">{t('state.loading')}</p>}
      {rows.state === 'error' && <p className="error" role="alert">{failed(rows, t)}</p>}
      {rows.state === 'ok' && !rows.data.length && <p className="muted">{t('activity.none')}</p>}
      {rows.state === 'ok' && rows.data.length > 0 && (
        <div className="table-box">
          <table>
            <thead>
              <tr>
                <th scope="col">{t('activity.col.at')}</th>
                <th scope="col">{t('activity.col.who')}</th>
                <th scope="col">{t('activity.col.where')}</th>
                <th scope="col">{t('activity.col.what')}</th>
                <th scope="col">{t('activity.col.why')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.data.map((r) => (
                <tr key={r.id} data-audit={r.id}>
                  <td>{t('activity.at', { at: at.format(new Date(r.at)) })}</td>
                  <td>{r.actor_email ?? t('activity.person', { id: r.actor })}</td>
                  <td>{r.tenant === null ? t('activity.platform') : names.get(r.tenant) ?? r.tenant}</td>
                  <td>
                    {ACTION[r.action] ? t(ACTION[r.action]) : r.action}
                    <SupportName name={r.from !== null || r.to !== null ? t('activity.detail_change', { action: r.action, object: r.object, from: json(r.from), to: json(r.to) }) : t('activity.detail', { action: r.action, object: r.object })} t={t} />
                  </td>
                  <td>
                    {r.reason}
                    {r.reason_generated && <span className="muted"> {t('activity.reason_generated')}</span>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {rows.state === 'ok' && rows.data.length > 0 && (more === 'end'
        ? <p className="muted">{t('activity.no_older')}</p>
        : <>
            <button type="button" onClick={older} disabled={more === 'busy' || !next}>{t('activity.older')}</button>
            {more !== 'idle' && more !== 'busy' && <p className="error" role="alert">{more}</p>}
          </>)}
    </section>
  );
}
