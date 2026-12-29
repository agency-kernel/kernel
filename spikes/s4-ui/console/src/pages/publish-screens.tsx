import { useCallback, useEffect, useState } from 'react';
import type { T } from '../i18n';
import { agencyHash } from '../routes';
import { FIXTURES } from '../source';
import { loadOverlays, OVERLAYS, type Got } from '../screens/api';
import { changeCount, type Overlays } from '../screens/model';

/** A refusal of the screen publish: its code, and each place it names (`filters.0.items.2`) with that place's code. */
export type ScreenRefusal = { code: string; status?: number; places: { code: string; path: string }[] };
/** How a screen publish went: live, with the filters the server finds slow on the agency's data; or refused. */
export type ScreenDone = { slow: string[] } | ScreenRefusal;
export type ScreenDraft = { got: Got<Overlays>; changes: number; publish: (reason: string) => Promise<ScreenDone> };

/**
 * The screen document's draft (Look & words), as Changes & publish shows and publishes it (ADR 030): its changes
 * counted against live, and POST /v1/screen-overlays/publish at the version read, with the reason of the publish.
 * The fixtures build publishes in the page.
 */
export function useScreenDraft(token: string | undefined, tenant: string): ScreenDraft {
  const [got, setGot] = useState<Got<Overlays>>({ state: 'loading' });
  const read = useCallback(() => loadOverlays(token ?? '', tenant).then(setGot), [token, tenant]);
  useEffect(() => {
    setGot({ state: 'loading' });
    void read();
  }, [read]);
  const changes = got.state === 'ok' ? changeCount(got.data.draft, got.data.live) : 0;
  const publish = async (reason: string): Promise<ScreenDone> => {
    if (got.state !== 'ok') return { code: 'not_read', places: [] };
    const o = got.data;
    if (FIXTURES) {
      setGot({ state: 'ok', data: { ...o, live: o.draft, version: o.version + 1 } });
      return { slow: [] };
    }
    try {
      const r = await fetch(`${OVERLAYS}/publish`, {
        method: 'POST',
        headers: { authorization: `Bearer ${token}`, 'x-tenant': tenant, 'content-type': 'application/json' },
        body: JSON.stringify({ version: o.version, reason }),
      });
      const j = (await r.json().catch(() => null)) as (Overlays & { slow_filters?: string[] }) | { code?: string; errors?: { code: string; params?: { path?: string } }[] } | null;
      if (r.ok && j && 'draft' in j) {
        setGot({ state: 'ok', data: j });
        return { slow: j.slow_filters ?? [] };
      }
      const e = (j ?? {}) as { code?: string; errors?: { code: string; params?: { path?: string } }[] };
      // a stale version, or any refusal: the document is read again, so the page shows what the server holds
      void read();
      return { code: e.code ?? String(r.status), status: r.status, places: (e.errors ?? []).flatMap((x) => (x.params?.path ? [{ code: x.code, path: x.params.path }] : [])) };
    } catch (e) {
      return { code: e instanceof Error ? e.message : String(e), places: [] };
    }
  };
  return { got, changes, publish };
}

/** A screen refusal in words: its code, else each place it names with its own code. */
export function screenWhy(r: ScreenRefusal, t: T): string {
  if (r.status === 403) return t('state.forbidden_change');
  if (r.code === 'record.stale') return t('state.stale');
  return r.places.length ? r.places.map((p) => `${p.path}: ${p.code}`).join(', ') : t('state.refused', { code: r.code });
}

/** The screen draft's card: how many changes are not live, and whether this publish takes them. */
export function ScreenCard({ s, t, tenant, out, setOut, later }: { s: ScreenDraft; t: T; tenant: string; out: boolean; setOut: (out: boolean) => void; later: boolean }) {
  const link = <a href={agencyHash(tenant, 'screens')}>{t('publish.screens')}</a>;
  return (
    <div className="card screens-draft" data-screens={s.got.state}>
      {s.got.state === 'ok' ? (
        <>
          <p>
            {link} · {t(s.changes === 1 ? 'publish.screens_changes.one' : 'publish.screens_changes.many', { n: s.changes })}
          </p>
          {s.changes > 0 &&
            (later ? (
              <p className="left-out" role="note">
                {t('publish.screens_now_only')}
              </p>
            ) : out ? (
              <p className="left-out" role="status">
                {t('publish.screens_left_out')}{' '}
                <button type="button" className="link" onClick={() => setOut(false)}>
                  {t('publish.put_back')}
                </button>
              </p>
            ) : (
              <button type="button" className="link" onClick={() => setOut(true)} aria-label={t('publish.leave_out_one', { label: t('publish.screens') })}>
                {t('publish.leave_out')}
              </button>
            ))}
        </>
      ) : (
        <p className="muted">
          {link} · {s.got.state === 'loading' ? '…' : t('publish.screens_unread', { why: s.got.state === 'error' ? s.got.message : t('state.not_connected') })}
        </p>
      )}
    </div>
  );
}
