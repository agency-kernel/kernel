import type { ReactNode } from 'react';
import type { T } from '../i18n';
import type { Loaded } from '../source';

/** A page's frame for a resource: not connected, loading or error states, else the page's own content. */
export function Resourced<D>({ v, t, children }: { v: Loaded<D>; t: T; children: (data: D) => ReactNode }) {
  if (v.state === 'not-connected') return <NotConnected t={t} endpoint={v.endpoint} />;
  if (v.state === 'loading') return <p className="muted" role="status">{t('state.loading')}</p>;
  if (v.state === 'error') return <p className="card error" role="alert">{t('state.error', { message: v.message })}</p>;
  return <>{children(v.data)}</>;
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
