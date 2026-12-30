import type { T } from '../i18n';
import type { Loaded } from '../source';
import { keyChanges, sinceNewest, type Versions } from '../versions';
import { show } from '../value';

/**
 * One entry's published changes, newest first, for every factory-table page (settings, messages, rights, figures and
 * lists, steps, rules): read from the agency's one list of versions. While the versions cannot be read it says so;
 * it never shows a guess. `now`, the entry's tenant value live now, shows a change saved since the newest version,
 * which no version holds; a direct change made between two versions shows under the next one (versions.ts).
 */
export function EntryHistory({ versions, entry, now, t }: { versions: Loaded<Versions> | undefined; entry: string; now: unknown; t: T }) {
  if (!versions || versions.state === 'loading') return null;
  if (versions.state !== 'ok') return <p className="muted" data-history="off">{t('history.not_connected')}</p>;
  const changes = keyChanges(versions.data, entry);
  const since = sinceNewest(versions.data, entry, now);
  const value = (v: unknown) => (v === undefined || v === null ? t('history.standard') : show(t, v));
  // a change inside a map or a list can read alike on both sides ("1 of its own"): then only that it changed
  const change = (version: number, at: string, from: unknown, to: unknown) =>
    value(from) === value(to) ? t('history.entry_changed', { version, at }) : t('history.entry_change', { version, at, from: value(from), to: value(to) });
  return (
    <section className="entry-history" aria-label={t('history.entry')}>
      <p><b>{t('history.entry')}</b></p>
      {since && (
        <p data-history="unversioned">
          {value(since.from) === value(since.to) ? t('history.unversioned_changed') : t('history.unversioned', { from: value(since.from), to: value(since.to) })}
        </p>
      )}
      {changes.length === 0 ? (
        !since && <p className="muted">{t('history.entry_none')}</p>
      ) : (
        <ul>
          {changes.map((c) => (
            <li key={c.version} data-version={c.version}>
              {change(c.version, c.at.slice(0, 10), c.from, c.to)}
              {c.reason && <span className="muted"> · {c.reason}</span>}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
