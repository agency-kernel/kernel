import { DRAFT_ENDPOINT, type Draft } from './draft';
import { failed } from './pages/state';
import { useLang } from './i18n';
import { agencyHash } from './routes';

/**
 * The one bar on every agency page that edits the agency's draft (settings, look, modules, messages): how many of
 * those changes are not live yet, and the way to review and publish them. The count is that draft, so it is the
 * same on every such page. It says nothing of what it does not count: Screens and Terminology keep their own draft
 * and count, and a publish planned for later is on the review page. Without the draft endpoint it names it and
 * shows no count.
 */
export function ChangeBar({ draft, connected, server, agency }: { draft: Draft; connected: boolean; server?: { state: string; message?: string; status?: number }; agency: string }) {
  const { t, locale } = useLang();
  const n = Object.keys(draft).length;
  if (!connected) {
    // still asking the server: no count yet, rather than a wrong one
    if (server?.state === 'absent')
      return (
        <p className="change-bar" data-testid="draft-counter" data-bar="not-connected">
          {t('bar.not_connected', { endpoint: DRAFT_ENDPOINT })}
        </p>
      );
    if (server?.state !== 'error') return <p className="change-bar" data-testid="draft-counter" data-bar="loading" />;
    return (
      <p className="change-bar" data-testid="draft-counter" data-bar="not-connected">
        {t('draft.unavailable', { why: failed(server as { message: string; status?: number }, t) })}
      </p>
    );
  }
  return (
    <div className="change-bar" data-testid="draft-counter" data-count={n}>
      <span>{n === 0 ? t('bar.none') : t(new Intl.PluralRules(locale).select(n) === 'one' ? 'bar.one' : 'bar.many', { n })}</span>
      {n > 0 && (
        <a className="btn primary" href={agencyHash(agency, 'publish')}>
          {t('bar.review')}
        </a>
      )}
    </div>
  );
}
