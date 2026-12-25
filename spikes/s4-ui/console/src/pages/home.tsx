import { useState } from 'react';
import type { Key, T } from '../i18n';
import { agencyHash } from '../routes';
import type { Loaded } from '../source';
import { ACTION, type AuditPage } from './activity';
import type { Explain } from './settings';
import { failed } from './state';

/** One message that was not sent, as `GET /v1/messages/failed` gives it (crates/kernel/src/messaging/failed.rs): no
 *  address and no provider's words. `more`: the list was cut, so there are more than it holds. */
export type FailedMessages = { items: { id: string; channel: string; template: string; state: string; failed_at: string | null }[]; more: boolean };

/** The common tasks, each a page of this console, with the everyday words people look for it by. */
const TASKS: { page: string; title: Key; sub: Key; words: Key }[] = [
  { page: 'messages', title: 'home.task.reminders', sub: 'home.task.reminders_sub', words: 'home.task.reminders_words' },
  { page: 'settings', title: 'home.task.late', sub: 'home.task.late_sub', words: 'home.task.late_words' },
  { page: 'theme', title: 'home.task.look', sub: 'home.task.look_sub', words: 'home.task.look_words' },
  { page: 'terminology', title: 'home.task.words', sub: 'home.task.words_sub', words: 'home.task.words_words' },
  { page: 'access', title: 'home.task.invite', sub: 'home.task.invite_sub', words: 'home.task.invite_words' },
  { page: 'access', title: 'home.task.see', sub: 'home.task.see_sub', words: 'home.task.see_words' },
];
const MOST = 6;

/** "What would you like to change?": the common tasks, and with a search, the settings whose words match too. */
export function Find({ t, tenant, settings }: { t: T; tenant: string; settings: Loaded<Explain> }) {
  const [q, setQ] = useState('');
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  const hits = (text: string) => words.every((w) => text.toLowerCase().includes(w));
  const tasks = TASKS.filter((k) => hits(`${t(k.title)} ${t(k.sub)} ${t(k.words)}`));
  // a setting is found by what the agency reads of it; the platform's own keys are not the agency's
  const found = !words.length || settings.state !== 'ok' ? [] : settings.data.items
    .filter((s) => s.level !== 'platform' && hits([s.label, s.sentence, s.effect, ...(s.words ?? [])].join(' ')))
    .slice(0, MOST);
  return (
    <section className="home-find" aria-label={t('home.find')}>
      <label>
        {t('home.find')}
        <input type="search" value={q} placeholder={t('home.find_hint')} onChange={(e) => setQ(e.target.value)} />
      </label>
      <div className="tasks">
        {tasks.map((k) => (
          <a key={k.title} className="card task" href={agencyHash(tenant, k.page)}>
            <strong>{t(k.title)}</strong>
            <span className="muted">{t(k.sub)}</span>
          </a>
        ))}
        {found.map((s) => (
          <a key={s.key} className="card task" data-key={s.key} href={agencyHash(tenant, 'settings')}>
            <strong>{s.sentence ? s.sentence.replace('{value}', '…') : s.label}</strong>
            <span className="muted">{t('home.in_settings')}</span>
          </a>
        ))}
      </div>
      {words.length > 0 && !tasks.length && !found.length && <p>{t('home.no_match')}</p>}
    </section>
  );
}

/** "To look at": the messages that were not sent. A cut list says "more than", and only a whole empty list says none. */
export function ToLookAt({ t, v }: { t: T; v: Loaded<FailedMessages> }) {
  return (
    <section className="card" data-card="look-at">
      <h2>{t('home.look_at')}</h2>
      {line(v, t, (d) => (
        <p data-failed={d.items.length} data-more={d.more}>
          {d.more ? t('home.failed_more', { n: d.items.length }) : d.items.length === 1 ? t('home.failed_one') : d.items.length ? t('home.failed', { n: d.items.length }) : t('home.failed_none')}
        </p>
      ))}
    </section>
  );
}

/** "Last change": the newest row of the agency's own log, by whom and when, in UTC as the log says. */
export function LastChange({ t, v, tenant, locale }: { t: T; v: Loaded<AuditPage>; tenant: string; locale: string }) {
  const at = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  return (
    <section className="card" data-card="last-change">
      <h2>{t('home.last_change')}</h2>
      {line(v, t, (d) => {
        // the agency's log holds its own rows only; the fixture holds every agency's, so keep this one's
        const r = d.items.find((x) => x.tenant === tenant);
        if (!r) return <p className="muted">{t('home.no_change')}</p>;
        return (
          <>
            <p>{t('home.change', { what: ACTION[r.action] ? t(ACTION[r.action]) : r.action, who: r.actor_email ?? t('activity.person', { id: r.actor }), at: at.format(new Date(r.at)) })}</p>
            <a href={agencyHash(tenant, 'publish')}>{t('home.see_changes')}</a>
          </>
        );
      })}
    </section>
  );
}

function line<D>(v: Loaded<D>, t: T, body: (d: D) => React.ReactNode): React.ReactNode {
  if (v.state === 'not-connected') return <p className="muted" data-state="not-connected">{t('overview.not_connected', { endpoint: v.endpoint })}</p>;
  if (v.state === 'loading') return <p className="muted">{t('state.loading')}</p>;
  if (v.state === 'error') return <p className="error" role="alert">{failed(v, t)}</p>;
  return body(v.data);
}
