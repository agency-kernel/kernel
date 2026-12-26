import type { ReactNode } from 'react';
import type { T } from '../i18n';
import type { Loaded } from '../source';

/** A page's frame for a resource: not connected, loading or error states, else the page's own content. */
export function Resourced<D>({ v, t, children }: { v: Loaded<D>; t: T; children: (data: D) => ReactNode }) {
  if (v.state === 'not-connected') return <NotConnected t={t} endpoint={v.endpoint} />;
  if (v.state === 'loading') return <p className="muted" role="status">{t('state.loading')}</p>;
  if (v.state === 'error') return <p className="card error" role="alert">{failed(v, t)}</p>;
  return <>{children(v.data)}</>;
}

/**
 * Why a page has nothing to show, in plain words: a refusal says who can see it, never a bare status (the walk of
 * every page against the real server, test/console/live); so does a route this server does not open. Anything else
 * keeps the server's status or the error.
 */
export function failed(v: { message: string; status?: number; code?: string }, t: T): string {
  if (v.status === 403) return t('state.forbidden');
  // a route this server does not open: the platform's, on a server started without an operator sign-in
  if (v.code === 'route.not_found') return t('state.not_offered');
  if (v.status === 401) return t('state.signed_out');
  return t('state.error', { message: v.message });
}

/**
 * Why a save, a publish or a restore was refused, in words: the role, the sign-in, someone who published meanwhile,
 * a value the server does not take; else the server's code.
 */
export function refused(v: { message: string; status?: number; code?: string }, t: T): string {
  if (v.status === 403) return t('state.forbidden_change');
  if (v.status === 401) return t('state.signed_out');
  if (v.code === 'record.stale') return t('state.stale');
  return t('state.refused', { code: v.code ?? v.message });
}

/** `endpoint` is the one the page waits for; none when what it reads is not built yet. */
export function NotConnected({ t, endpoint }: { t: T; endpoint?: string }) {
  return (
    <section className="card not-connected" data-state="not-connected">
      <h2>{t('state.not_connected')}</h2>
      <p>{endpoint ? t('state.not_connected_body', { endpoint }) : t('state.not_built_body')}</p>
    </section>
  );
}

/** A name only support needs (a setting's key, a module's id), folded under Details: the page reads in plain words. */
export function SupportName({ name, t }: { name: string; t: T }) {
  return (
    <details className="support">
      <summary>{t('details')}</summary>
      {t('details.support_name')} <code className="key">{name}</code>
    </details>
  );
}
