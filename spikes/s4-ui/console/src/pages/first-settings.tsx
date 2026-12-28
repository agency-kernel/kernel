import { useState } from 'react';
import type { T } from '../i18n';
import type { Loaded } from '../source';
import { show } from '../value';
import { Control } from './settings';

/**
 * What a new agency starts with: `GET /v1/platform/tenant-settings` (crates/server/src/platform/first_settings.rs),
 * the settings an operator may set for it, each with the value it would read. Only those changed here are sent, in
 * the new agency's `settings`; for the others it reads the platform's, as every agency does.
 */
export type FirstSetting = { key: string; type: string; label: string; value: unknown; min: number | null; max: number | null; options: string[]; pairs?: boolean };
export type FirstSettings = { items: FirstSetting[] };
/** What was changed here, by key. */
export type Chosen = Record<string, unknown>;

// what this form edits, with the Settings page's control: a list of choices is one box each. A list of pairs with
// choices (`choice=name`), the messages, the colours: on the agency's own pages once it is added
const SCALAR = ['int', 'text', 'bool', 'time_of_day', 'time_zone'];
const LISTS = ['text_list', 'date_list'];
const editable = (s: FirstSetting) => SCALAR.includes(s.type) || (LISTS.includes(s.type) && !(s.options.length && s.pairs));
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

export function FirstSettingsPicker({ v, t, chosen, disabled, onChange }: {
  /** read by the form, which names a refused setting by its label */
  v: Loaded<FirstSettings>;
  t: T;
  chosen: Chosen;
  disabled: boolean;
  onChange: (c: Chosen) => void;
}) {
  const [find, setFind] = useState('');
  // a way back draws the control again: it keeps what was typed, even a number out of range that was never chosen
  const [drawn, setDrawn] = useState<Record<string, number>>({});
  const n = Object.keys(chosen).length;
  const set = (s: FirstSetting, value: unknown) => {
    const next = { ...chosen };
    // back to what it would read: not sent
    if (same(value, s.value)) delete next[s.key];
    else next[s.key] = value;
    onChange(next);
  };
  const back = (s: FirstSetting) => {
    set(s, s.value);
    setDrawn({ ...drawn, [s.key]: (drawn[s.key] ?? 0) + 1 });
  };
  const words = find.trim().toLowerCase();
  const shown = v.state === 'ok' ? v.data.items.filter((s) => !words || s.label.toLowerCase().includes(words) || s.key.includes(words)) : [];
  return (
    // Enter in a field here (a search, a day added) must not add the agency, which no route takes back
    // a field the browser refuses (emptied, out of range) while closed: opened, so it takes the focus and says why
    <details
      className="more first-settings"
      data-first-settings
      onKeyDown={(e) => e.key === 'Enter' && e.target instanceof HTMLInputElement && e.preventDefault()}
      onInvalidCapture={(e) => {
        e.currentTarget.open = true;
      }}
    >
      <summary>{n ? t('tenants.first_changed', { n }) : t('tenants.first')}</summary>
      <p className="muted">{t('tenants.first_hint')}</p>
      {v.state === 'loading' && <p className="muted">{t('state.loading')}</p>}
      {/* none shown, none invented: the agency then starts with what the platform holds */}
      {(v.state === 'not-connected' || (v.state === 'error' && v.status === 404)) && <p className="muted" data-not-connected>{t('tenants.first_not_connected')}</p>}
      {v.state === 'error' && v.status !== 404 && <p className="muted" data-unread>{t('tenants.first_unread')}</p>}
      {v.state === 'ok' && (
        <>
          <label className="field">
            {t('tenants.first_find')}
            <input type="search" value={find} onChange={(e) => setFind(e.target.value)} />
          </label>
          {shown.map((s) => {
            const changed = s.key in chosen;
            return (
              <div key={s.key} className="field" data-setting={s.key} data-changed={changed || undefined}>
                <span>{s.label}</span>
                {editable(s) ? (
                  <Control key={drawn[s.key] ?? 0} s={s} t={t} value={changed ? chosen[s.key] : s.value} disabled={disabled} onChange={(x) => set(s, x)} />
                ) : (
                  <span className="muted">{show(t, s.value)} · {t('tenants.first_later')}</span>
                )}
                {changed && (
                  <button type="button" className="btn quiet" disabled={disabled} onClick={() => back(s)} aria-label={t('tenants.first_undo_of', { label: s.label })}>
                    {t('tenants.first_undo')}
                  </button>
                )}
              </div>
            );
          })}
          {!shown.length && <p className="muted">{t('tenants.first_none')}</p>}
        </>
      )}
    </details>
  );
}
