import { useId } from 'react';
import type { useDraft } from '../draft';
import type { T } from '../i18n';
import type { Explained } from './settings';
import { refused } from './state';

type Edit = Partial<Pick<ReturnType<typeof useDraft>, 'refusal'>> & Pick<ReturnType<typeof useDraft>, 'busy' | 'confirmNow' | 'heard'>;
const listOf = (v: unknown) => (Array.isArray(v) ? (v as string[]) : []);

/** What is ticked in one list: the entries, the new ones said yes to, the live list they were ticked beside, and once
 *  saved the version that holds them. */
export type Ticked = { now: string[]; yes: string[]; beside: string; made?: number };
type All = Record<string, Ticked>;

/**
 * A list whose every new entry the admin confirms by name (ADR 041), such as the sensitive fields a CRM gets. Saved at
 * once and never through the draft, which confirms nothing. Each new entry asks its own yes; taking one off asks
 * nothing. The server refuses an entry not confirmed, whatever this page does.
 */
export function ConfirmList({ s, t, disabled, version, edit, ticked, setTicked }: {
  s: Explained; t: T; disabled: boolean; version: number; edit: Edit; ticked: All; setTicked: (f: (all: All) => All) => void;
}) {
  const id = useId();
  const live = listOf(s.levels.tenant);
  const beside = JSON.stringify(live);
  const mine = ticked[s.key];
  // saved and read back: what is live says it all
  const saved = mine?.made !== undefined && version >= mine.made;
  // ticked beside another list than the one now live (someone else changed it): gone, with its yes
  const held = mine && !saved && mine.beside === beside ? mine : null;
  const now = held?.now ?? live;
  const yes = held?.yes ?? [];
  const added = now.filter((x) => !live.includes(x));
  const gone = live.filter((x) => !now.includes(x));
  // a save is running, or its list is not read back yet: the version shown here is the old one
  const locked = edit.busy || Object.values(ticked).some((x) => x.made !== undefined && x.made > version);
  // a value the pack no longer offers can still be taken off
  const options = [...s.options, ...live.filter((x) => !s.options.includes(x))];
  const put = (next: Ticked) => setTicked((all) => ({ ...all, [s.key]: next }));
  const drop = () => (edit.heard(s.key), setTicked(({ [s.key]: _, ...all }) => all));
  // ticked again, an entry is confirmed again
  const pick = (x: string, on: boolean) => (edit.heard(s.key), put({ now: options.filter((o) => (o === x ? on : now.includes(o))), yes: yes.filter((y) => y !== x), beside }));
  const save = async () => {
    const made = await edit.confirmNow(s.key, now, added, version);
    if (made !== null) put({ now, yes, beside, made });
  };
  return (
    <div className="confirm-list">
      <ul aria-label={s.label}>
        {options.map((x) => (
          <li key={x}>
            <label className="yes-no">
              <input type="checkbox" checked={now.includes(x)} disabled={disabled || locked} onChange={(e) => pick(x, e.target.checked)} />
              {x}
            </label>
          </li>
        ))}
      </ul>
      {options.length === 0 && <p className="muted">{t('settings.confirm.no_choice')}</p>}
      {(added.length > 0 || gone.length > 0) && !disabled && (
        <div role="group" aria-labelledby={`${id}-ask`} className="ask" data-confirm={s.key}>
          <p id={`${id}-ask`}>{t(added.length ? 'settings.confirm.ask' : 'settings.confirm.removes', { items: gone.join(', ') })}</p>
          {added.map((x) => (
            <label key={x} className="yes-no">
              <input type="checkbox" checked={yes.includes(x)} disabled={locked} onChange={(e) => put({ now, yes: e.target.checked ? [...yes, x] : yes.filter((y) => y !== x), beside })} />
              {t('settings.confirm.yes', { item: x, label: s.label })}
            </label>
          ))}
          <p className="muted">{t('settings.confirm.at_once')}</p>
          <button type="button" className="btn primary" disabled={locked || added.some((x) => !yes.includes(x))} onClick={() => void save()}>
            {t('settings.confirm.save')}
          </button>
          <button type="button" className="btn quiet" disabled={locked} onClick={drop}>
            {t('settings.confirm.cancel')}
          </button>
        </div>
      )}
      {edit.refusal?.key === s.key && <p className="error" role="alert">{t('draft.cannot_save', { why: refused(edit.refusal, t) })}</p>}
      {saved && <p className="ok" role="status">{t('settings.confirm.saved')}</p>}
    </div>
  );
}
