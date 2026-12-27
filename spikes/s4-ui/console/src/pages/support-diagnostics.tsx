import { useEffect, useRef, useState } from 'react';
import { call, why } from '../draft';
import type { T } from '../i18n';
import { FIXTURES } from '../source';
import { refused } from './state';

/** One report of `GET /v1/platform/tenants/{id}/support/{grant}/diagnostics` (crates/server/src/platform/support.rs):
 *  scrubbed on the way in, its hour only, no person. */
export type Report = {
  id: string; kind: string; client: string; app_version: string; platform: string; route: string | null;
  call_code: string | null; call_step: string | null; message: string; stack: string | null; hour: string;
};
/** A page, newest first; `next` (when there are more) is the report to read on from, as `after`. */
export type ReportPage = { items: Report[]; more: boolean; next: string | null };

/** Reports asked for at a time; the server holds it to its list max. */
export const PAGE = 50;
const KINDS = ['crash', 'call'] as const;
const FIXTURE = '../../fixtures/support-diagnostics.json';
const fixtures: Record<string, () => Promise<unknown>> = FIXTURES ? import.meta.glob('../../fixtures/support-diagnostics.json', { import: 'default' }) : {};

async function readPage(tenant: string, grant: string, token: string | undefined, kind: string, after: string | null): Promise<ReportPage> {
  if (FIXTURES) {
    const all = (await fixtures[FIXTURE]()) as ReportPage;
    return { items: all.items.filter((r) => !kind || r.kind === kind), more: false, next: null };
  }
  const q = new URLSearchParams({ limit: String(PAGE) });
  if (kind) q.set('kind', kind);
  if (after) q.set('after', after);
  // a platform read: no X-Tenant, the agency is in the path and the grant opens it
  return (await call('GET', `/v1/platform/tenants/${encodeURIComponent(tenant)}/support/${encodeURIComponent(grant)}/diagnostics?${q}`, token, '')) as ReportPage;
}

/**
 * k-client-diagnostics part 3: an agency's crash and call reports, read by the operator under a live support grant of
 * their own (ADR 029 item 3, the owner's decision O: no standing read). Every read is in the agency's log.
 */
export function DiagnosticsPanel({ tenant, grant, agency, t, locale, token, close, ended }: {
  tenant: string; grant: string; agency: string; t: T; locale: string; token?: string; close: () => void; ended: () => void;
}) {
  const [kind, setKind] = useState('');
  const [rows, setRows] = useState<Report[] | null>(null);
  const [next, setNext] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const asked = useRef(0);
  const older = useRef(false); // an older page is being read: a second press asks nothing (each read is an audit row)
  const at = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  const read = async (after: string | null) => {
    if (after && older.current) return;
    older.current = !!after;
    const n = ++asked.current;
    setBusy(true);
    setError(null);
    try {
      const p = await readPage(tenant, grant, token, kind, after);
      if (n !== asked.current) return; // a newer read (another kind) answers instead
      setRows((cur) => (after ? [...(cur ?? []), ...p.items] : p.items));
      setNext(p.next);
    } catch (e) {
      if (n !== asked.current) return;
      const w = why(e);
      if (w.code === 'platform.no_grant') ended(); // the grant ran out or was ended: the list of grants is read again
      setError(w.code === 'platform.no_grant' ? t('access.refused.no_grant') : refused(w, t));
    } finally {
      if (n === asked.current) (setBusy(false), (older.current = false));
    }
  };
  useEffect(() => {
    setRows(null);
    setNext(null);
    void read(null);
  }, [tenant, grant, kind]);
  return (
    <section className="card" data-section="support-diagnostics" aria-label={t('diagnostics.title', { agency })}>
      <h3>{t('diagnostics.title', { agency })}</h3>
      <p className="muted">{t('diagnostics.note')}</p>
      <label className="field">{t('diagnostics.kind')}
        <select value={kind} onChange={(e) => setKind(e.target.value)}>
          <option value="">{t('diagnostics.kind.all')}</option>
          {KINDS.map((k) => <option key={k} value={k}>{t(`diagnostics.kind.${k}`)}</option>)}
        </select>
      </label>
      {error && <p className="error" role="alert">{error}</p>}
      {rows === null ? (!error && <p className="muted">{t('diagnostics.loading')}</p>) : rows.length === 0 ? <p className="muted">{t('diagnostics.none')}</p> : (
        <div className="table-box">
          <table>
            <thead>
              <tr>{(['hour', 'kind', 'where', 'what'] as const).map((c) => <th key={c} scope="col">{t(`diagnostics.col.${c}`)}</th>)}</tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.id} data-report={r.id}>
                  <td>{t('diagnostics.hour', { at: at.format(new Date(r.hour)) })}</td>
                  <td>{KINDS.includes(r.kind as (typeof KINDS)[number]) ? t(`diagnostics.kind.${r.kind as (typeof KINDS)[number]}`) : r.kind}</td>
                  <td>
                    {t('diagnostics.client', { client: r.client, platform: r.platform, version: r.app_version })}
                    {r.route && <p className="muted">{r.route}</p>}
                  </td>
                  <td className="what">
                    {r.message}
                    {r.call_code && <p className="muted">{t('diagnostics.call', { code: r.call_code, step: r.call_step ?? '—' })}</p>}
                    {r.stack && <details><summary>{t('diagnostics.stack')}</summary><pre>{r.stack}</pre></details>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <p>
        {next && <button type="button" disabled={busy} onClick={() => void read(next)}>{t('diagnostics.older')}</button>}{' '}
        <button type="button" onClick={close}>{t('diagnostics.close')}</button>
      </p>
    </section>
  );
}
