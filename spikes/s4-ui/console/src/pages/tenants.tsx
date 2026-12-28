import { useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { hashFor } from '../routes';
import { FIXTURES, useResource, type Loaded } from '../source';
import { refused, Resourced } from './state';
import { FirstSettingsPicker, type Chosen, type FirstSettings } from './first-settings';

/** One agency in `GET /v1/platform/tenants` (crates/server/src/platform/tenants.rs): metadata only, none of its records. */
export type TenantRow = {
  id: string;
  name: string;
  /** `production`, `staging` or `test` */
  environment: string;
  /** where its rows live (ADR 003): `shared`, `own_schema`, `own_database` or `moving` */
  placement: string;
  suspended: boolean;
  /** since when nobody gets in; null while open */
  suspended_at: string | null;
};
export type TenantList = { items: TenantRow[] };

const ENVIRONMENT: Record<string, Key> = {
  production: 'tenants.environment.production',
  staging: 'tenants.environment.staging',
  test: 'tenants.environment.test',
};
const PLACEMENT: Record<string, Key> = {
  shared: 'tenants.placement.shared',
  own_schema: 'tenants.placement.own_schema',
  own_database: 'tenants.placement.own_database',
  moving: 'tenants.placement.moving',
};
/** A value the console has no words for yet shows as the server sent it, never as another value. */
export const environmentOf = (r: Pick<TenantRow, 'environment'>, t: T) => (ENVIRONMENT[r.environment] ? t(ENVIRONMENT[r.environment]) : r.environment);
export const placementOf = (r: TenantRow, t: T) => (PLACEMENT[r.placement] ? t(PLACEMENT[r.placement]) : r.placement);

/** Open or suspended, as a chip; a suspended agency says since when. */
export function TenantState({ r, t, locale }: { r: TenantRow; t: T; locale: string }) {
  if (!r.suspended) return <span className="chip status-live">{t('tenants.status.live')}</span>;
  const at = r.suspended_at ? new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeZone: 'UTC' }).format(new Date(r.suspended_at)) : '';
  return <span className="chip status-suspended">{at ? t('tenants.status.suspended_since', { at }) : t('tenants.status.suspended')}</span>;
}

/** `PUT /v1/platform/tenants/{id}/status`: the agency as it now is. The fixtures build changes the shown row only. */
async function setStatus(r: TenantRow, suspended: boolean, reason: string, token: string | undefined): Promise<TenantRow> {
  if (FIXTURES) return { ...r, suspended, suspended_at: suspended ? new Date().toISOString() : null };
  // the platform's own route: no agency, so no X-Tenant
  return (await call('PUT', `/v1/platform/tenants/${encodeURIComponent(r.id)}/status`, token, '', { suspended, reason })) as TenantRow;
}

/** `POST /v1/platform/tenants` answers the agency and the invitation its first administrator signs in with. */
type Created = { tenant: TenantRow; invitation: { id: string; expires_at: string | null } | null };
/** The last agency added, with its invitation: kept above the page, since no route gives an invitation again. */
export type Added = Created & { admin_email: string };
type NewAgency = { name: string; environment: string; admin_email: string; reason: string; settings?: Chosen };

/** The fixtures build adds the shown row only, and makes no invitation. */
async function create(n: NewAgency, token: string | undefined): Promise<Created> {
  if (FIXTURES) {
    const tenant = { id: `fixture-${n.name}`, name: n.name.trim(), environment: n.environment, placement: 'shared', suspended: false, suspended_at: null };
    return { tenant, invitation: null };
  }
  return (await call('POST', '/v1/platform/tenants', token, '', n)) as Created;
}

const BLANK: NewAgency = { name: '', environment: '', admin_email: '', reason: '' };

/** A platform admin adds an agency, with its first administrator's address and a reason; then hands on the invitation. */
function AddAgency({ t, locale, token, done, onAdded }: { t: T; locale: string; token?: string; done: Added | null; onAdded: (a: Added) => void }) {
  const [open, setOpen] = useState(false);
  const [n, setN] = useState<NewAgency>(BLANK);
  const [chosen, setChosen] = useState<Chosen>({});
  const first = useResource<FirstSettings>('firstSettings', token, '', locale, open);
  const [busy, setBusy] = useState(false);
  const sending = useRef(false);
  const [error, setError] = useState('');
  const filled = n.name.trim() && n.environment && n.admin_email.trim() && n.reason.trim();
  const set = (k: keyof NewAgency) => (e: { target: { value: string } }) => setN({ ...n, [k]: e.target.value });
  const submit = async () => {
    if (sending.current || !filled) return;
    sending.current = true;
    setBusy(true);
    setError('');
    try {
      // only what was changed: for the rest, the new agency reads the platform's
      const sent = { name: n.name.trim(), environment: n.environment, admin_email: n.admin_email.trim(), reason: n.reason.trim(), ...(Object.keys(chosen).length ? { settings: chosen } : {}) };
      const c = await create(sent, token);
      // the console keeps it, whatever happens to this form meanwhile; only the next agency added takes its place
      onAdded({ ...c, admin_email: sent.admin_email });
      setN(BLANK);
      setChosen({});
      setOpen(false);
    } catch (e) {
      const w = why(e);
      // a setting refused: named by its label, among the many in the form
      const s = first.state === 'ok' ? first.data.items.find((x) => x.key === w.params?.key) : undefined;
      setError(s ? t('tenants.first_refused', { label: s.label, why: refused(w, t) }) : refused(w, t));
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  const until = done?.invitation?.expires_at ? new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' }).format(new Date(done.invitation.expires_at)) : '';
  return (
    <section className="card add-agency" data-add-agency>
      {done && (
        <div className="added" role="status">
          <p>{t('tenants.added', { name: done.tenant.name })}</p>
          {done.invitation ? (
            <>
              <p>{t('tenants.added_hand_on', { email: done.admin_email })}</p>
              <p>{t('tenants.added_only_here')}</p>
              <dl>
                <dt>{t('tenants.added_agency')}</dt>
                <dd><code>{done.tenant.id}</code></dd>
                <dt>{t('tenants.added_invitation')}</dt>
                <dd><code>{done.invitation.id}</code></dd>
                {until && <dt>{t('tenants.added_until')}</dt>}
                {until && <dd>{until} UTC</dd>}
              </dl>
            </>
          ) : (
            <p>{t('tenants.added_no_invitation')}</p>
          )}
        </div>
      )}
      {!open ? (
        <button type="button" onClick={() => { setOpen(true); setError(''); }}>{t('tenants.add')}</button>
      ) : (
        <form onSubmit={(e) => { e.preventDefault(); void submit(); }}>
          <label className="field">
            {t('tenants.add_name')}
            <input value={n.name} onChange={set('name')} required />
          </label>
          <label className="field">
            {t('tenants.col.environment')}
            <select value={n.environment} onChange={set('environment')} required>
              <option value="">{t('tenants.add_choose')}</option>
              {Object.entries(ENVIRONMENT).map(([v, k]) => <option key={v} value={v}>{t(k)}</option>)}
            </select>
          </label>
          <label className="field">
            {t('tenants.add_email')}
            <input type="email" value={n.admin_email} onChange={set('admin_email')} required />
          </label>
          <FirstSettingsPicker v={first} t={t} chosen={chosen} disabled={busy} onChange={setChosen} />
          <label className="field">
            {t('tenants.reason')}
            <textarea value={n.reason} onChange={set('reason')} required />
          </label>
          <button type="submit" className="primary" disabled={busy || !filled}>{t('tenants.add_confirm')}</button>{' '}
          <button type="button" onClick={() => { setOpen(false); setError(''); }} disabled={busy}>{t('tenants.cancel')}</button>
          {error && <p className="error" role="alert">{error}</p>}
        </form>
      )}
    </section>
  );
}

/**
 * The platform's agencies. A platform admin (the only role the operator policies let change it,
 * crates/kernel/src/platform/operators.cedar) can suspend one, which closes it to all its people, or let it back in;
 * either with a reason, which the platform's audit log keeps.
 */
export function TenantsPage({ v, t, locale, token, admin, onChanged, added, onAdded }: {
  v: Loaded<TenantList>;
  t: T;
  locale: string;
  token?: string;
  admin: boolean;
  /** the agency as the server answered: kept above the page, so its card and this list agree after a visit */
  onChanged: (r: TenantRow) => void;
  added: Added | null;
  onAdded: (a: Added) => void;
}) {
  const [open, setOpen] = useState('');
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  // set at once, not on the next draw: two clicks in one tick send one change
  const sending = useRef(false);
  const [error, setError] = useState<{ id: string; text: string } | null>(null);
  const start = (id: string) => {
    setOpen(open === id ? '' : id);
    setReason('');
    setError(null);
  };
  const submit = async (r: TenantRow) => {
    if (sending.current || !reason.trim()) return;
    sending.current = true;
    setBusy(true);
    setError(null);
    try {
      const now = await setStatus(r, !r.suspended, reason.trim(), token);
      onChanged(now);
      setOpen('');
    } catch (e) {
      setError({ id: r.id, text: refused(why(e), t) });
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  return (
    <Resourced v={v} t={t}>
      {(d) => (
        <>
        {admin && <AddAgency t={t} locale={locale} token={token} done={added} onAdded={onAdded} />}
        <div className="card table-box">
          <table>
            <thead>
              <tr>
                <th scope="col">{t('tenants.col.name')}</th>
                <th scope="col">{t('tenants.col.status')}</th>
                <th scope="col">{t('tenants.col.environment')}</th>
                <th scope="col">{t('tenants.col.placement')}</th>
                {admin && <th scope="col"><span className="sr-only">{t('tenants.col.change')}</span></th>}
              </tr>
            </thead>
            <tbody>
              {d.items.map((r) => {
                return [
                  <tr key={r.id} data-tenant={r.id}>
                    <th scope="row">
                      <a href={hashFor({ console: 'agency', agency: r.id, page: 'home', operator: true })}>{r.name}</a>
                    </th>
                    <td>
                      <TenantState r={r} t={t} locale={locale} />
                    </td>
                    <td>{environmentOf(r, t)}</td>
                    <td>{placementOf(r, t)}</td>
                    {admin && (
                      <td>
                        {/* one change at a time: another row opened meanwhile would hide the first one's answer */}
                        <button type="button" aria-expanded={open === r.id} disabled={busy} onClick={() => start(r.id)}>
                          {t(r.suspended ? 'tenants.let_in' : 'tenants.suspend')}
                        </button>
                      </td>
                    )}
                  </tr>,
                  admin && open === r.id && (
                    <tr key={`${r.id}-change`} className="change-row" data-change={r.id}>
                      <td colSpan={5}>
                        <p>{t(r.suspended ? 'tenants.let_in_effect' : 'tenants.suspend_effect', { name: r.name })}</p>
                        <label className="field">
                          {t('tenants.reason')}
                          <textarea value={reason} onChange={(e) => setReason(e.target.value)} required />
                        </label>
                        <button type="button" className="primary" disabled={busy || !reason.trim()} onClick={() => submit(r)}>
                          {t(r.suspended ? 'tenants.let_in_confirm' : 'tenants.suspend_confirm', { name: r.name })}
                        </button>{' '}
                        <button type="button" onClick={() => start('')} disabled={busy}>
                          {t('tenants.cancel')}
                        </button>
                        {error?.id === r.id && <p className="error" role="alert">{error.text}</p>}
                      </td>
                    </tr>
                  ),
                ];
              })}
            </tbody>
          </table>
        </div>
        </>
      )}
    </Resourced>
  );
}
