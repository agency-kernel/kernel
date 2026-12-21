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

export function NotConnected({ t, endpoint }: { t: T; endpoint: string }) {
  return (
    <section className="card not-connected" data-state="not-connected">
      <h2>{t('state.not_connected')}</h2>
      <p>{t('state.not_connected_body', { endpoint })}</p>
    </section>
  );
}
