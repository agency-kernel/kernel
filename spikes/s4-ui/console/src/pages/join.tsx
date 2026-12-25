import { useRef, useState } from 'react';
import { call } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES } from '../source';

/** `#/platform/join/<invitation>`: the link an admin hands over once an invitation is approved (ADR 029 item 1). */
export const joining = (hash: string) => {
  const id = /^#\/platform\/join\/([^/]+)$/.exec(hash)?.[1];
  try {
    return id && decodeURIComponent(id);
  } catch {
    return undefined;
  }
};

const REFUSAL: Record<string, Key> = {
  'platform.no_invitation': 'join.refused.gone',
  'platform.operator_exists': 'join.refused.exists',
  'auth.invalid_token': 'join.refused.token',
};

/**
 * The invited person joins the platform team: `POST /v1/platform/operator-requests/{id}/join`, outside the console's
 * menu, since they are no operator yet. Their operator sign-in must carry the address the invitation names; the
 * server checks it, and an invitation is used once.
 */
export function JoinPage({ id, token, t }: { id: string; token: string; t: T }) {
  const [state, setState] = useState<{ joined?: { email: string; role: string }; refused?: string; busy?: boolean }>({});
  const sending = useRef(false);
  const join = async () => {
    if (sending.current) return;
    sending.current = true;
    setState({ busy: true });
    try {
      const o = (await call('POST', `/v1/platform/operator-requests/${encodeURIComponent(id)}/join`, token, '')) as { email: string; role: string };
      setState({ joined: o });
    } catch (e) {
      const code = (e as { code?: string }).code;
      setState({ refused: code && REFUSAL[code] ? t(REFUSAL[code]) : t('join.refused.other', { why: code ?? (e instanceof Error ? e.message : String(e)) }) });
    } finally {
      sending.current = false;
    }
  };
  const role = (r: string) => (['platform_admin', 'support', 'read_only'].includes(r) ? t(`support.role.${r}` as Key) : r);
  return (
    <main className="signed-out">
      <section className="card" data-section="join">
        <h1>{t('join.title')}</h1>
        {state.joined ? (
          <>
            <p role="status">{t('join.done', { who: state.joined.email, role: role(state.joined.role) })}</p>
            <a className="btn primary" href="#/platform/home">{t('join.open')}</a>
          </>
        ) : (
          <>
            <p>{t('join.body')}</p>
            {FIXTURES && <p className="muted" role="note">{t('join.fixtures')}</p>}
            <button type="button" className="btn primary" disabled={FIXTURES || state.busy} onClick={join}>{t('join.action')}</button>
            {state.refused && <p role="alert">{state.refused}</p>}
          </>
        )}
      </section>
    </main>
  );
}
