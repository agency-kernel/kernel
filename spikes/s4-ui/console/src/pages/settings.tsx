import { useId, useMemo, useState } from 'react';
import type { Key, T } from '../i18n';
import { hashFor } from '../routes';
import type { Loaded } from '../source';
import type { Draft } from '../draft';
import { Resourced } from './state';

type Level = 'platform' | 'pack' | 'targeted' | 'tenant';
const LEVELS: readonly Level[] = ['platform', 'pack', 'targeted', 'tenant'];
const LEVEL_KEY: Record<Level, Key> = { platform: 'settings.level.platform', pack: 'settings.level.pack', targeted: 'settings.level.targeted', tenant: 'settings.level.tenant' };
const RESET_KEY: Record<Level, Key> = { platform: 'settings.reset.platform', pack: 'settings.reset.pack', targeted: 'settings.reset.targeted', tenant: 'settings.reset.pack' };

/** One key of `GET /v1/settings/explain` (fixtures/README.md). */
export type Explained = {
  key: string;
  type: string;
  label: string;
  help: string;
  group: string;
  group_label: string;
  risk: 'low' | 'medium' | 'high';
  order: number;
  value: unknown;
  source: Level;
  levels: Record<Level, unknown>;
  min: number | null;
  max: number | null;
  ceiling: number | null;
  allowed: string[] | null;
  org_unit_overrides: number;
  secret: boolean;
  can_edit: boolean;
};
export type Explain = { version: number; items: Explained[] };

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const isSet = (v: unknown) => v !== null && v !== undefined;
/** The inherited level: the nearest one above the tenant that has a value. */
const inherited = (s: Explained): Level => (['targeted', 'pack', 'platform'] as const).find((l) => isSet(s.levels[l])) ?? 'platform';

type Edit = { connected: boolean; draft: Draft; set: (key: string, value: unknown) => void };

export function SettingsPage({ v, t, tenant, locale, edit }: { v: Loaded<Explain>; t: T; tenant: string; locale: string; edit: Edit }) {
  return <Resourced v={v} t={t}>{(d) => <Settings d={d} t={t} tenant={tenant} locale={locale} edit={edit} />}</Resourced>;
}

function Settings({ d, t, tenant, locale, edit }: { d: Explain; t: T; tenant: string; locale: string; edit: Edit }) {
  const [q, setQ] = useState('');
  const [onlyChanged, setOnlyChanged] = useState(false);
  const groups = useMemo(() => [...new Map(d.items.map((s) => [s.group, s.group_label])).entries()], [d]);
  const [group, setGroup] = useState(groups[0]?.[0] ?? '');
  const tenantValue = (s: Explained) => (s.key in edit.draft ? edit.draft[s.key] : s.levels.tenant);
  const match = (s: Explained) =>
    (!q || `${s.label} ${s.key} ${s.help}`.toLowerCase().includes(q.toLowerCase())) && (!onlyChanged || isSet(tenantValue(s)));
  const shown = d.items.filter((s) => match(s) && (q || s.group === group)).sort((a, b) => a.order - b.order);
  const n = Object.keys(edit.draft).length;
  const plural = new Intl.PluralRules(locale).select(n) === 'one' ? 'settings.draft.one' : 'settings.draft.many';
  return (
    <div className="settings">
      <div className="toolbar">
        <a className={`btn ${n ? 'primary' : 'quiet'}`} href={hashFor({ group: 'tenant', tenant, page: 'publish' })} data-testid="draft-counter">
          {n ? t(plural, { n }) : t('settings.draft.none')}
        </a>
        <input
          type="search"
          className="search"
          aria-label={t('settings.search')}
          placeholder={t('settings.search_hint', { n: d.items.length })}
          value={q}
          onChange={(e) => setQ(e.target.value)}
        />
        <button type="button" className="toggle" aria-pressed={onlyChanged} onClick={() => setOnlyChanged(!onlyChanged)}>
          {t('settings.only_changed')}
        </button>
      </div>
      {!edit.connected && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: 'GET /v1/config/draft' })}
        </p>
      )}
      <div className="settings-body">
        <nav className="areas" aria-label={t('settings.areas')}>
          {groups.map(([id, label]) => (
            <button key={id} type="button" aria-current={!q && id === group ? 'true' : undefined} onClick={() => setGroup(id)}>
              <span>{label}</span>
              <span className="count">{d.items.filter((s) => s.group === id && match(s)).length}</span>
            </button>
          ))}
        </nav>
        <section className="cards" aria-live="polite">
          {shown.map((s) => (
            <SettingCard key={s.key} s={s} t={t} edit={edit} tenantValue={tenantValue(s)} />
          ))}
          {shown.length === 0 && <p className="card empty">{t('settings.no_match')}</p>}
        </section>
      </div>
    </div>
  );
}

function show(t: T, v: unknown): string {
  if (!isSet(v)) return '—';
  if (Array.isArray(v)) return v.length ? v.join(', ') : t('settings.empty_list');
  return String(v);
}

function SettingCard({ s, t, edit, tenantValue }: { s: Explained; t: T; edit: Edit; tenantValue: unknown }) {
  const isDraft = s.key in edit.draft;
  const own = isSet(tenantValue);
  const from = inherited(s);
  const current = own ? tenantValue : s.levels[from];
  const active: Level = own ? 'tenant' : from;
  const disabled = !edit.connected || !s.can_edit;
  // A new value: kept in the draft unless it is what is live already (then the key leaves the draft).
  const change = (value: unknown) => {
    if (same(value, s.levels.tenant) || (!isSet(s.levels.tenant) && same(value, s.levels[from]))) edit.set(s.key, undefined);
    else edit.set(s.key, value);
  };
  const reset = () => (isSet(s.levels.tenant) ? edit.set(s.key, null) : edit.set(s.key, undefined));
  return (
    <article className={`card setting${isDraft ? ' draft' : ''}`} data-key={s.key}>
      <div className="about">
        <h3>
          {s.label}
          {isDraft && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
          {s.risk === 'high' && <span className="tag risk-tag">{t('settings.risk_high')}</span>}
        </h3>
        <p>{s.help}</p>
        <code className="key">{s.key}</code>
        {!s.secret && (
          <ol className="chain" aria-label={t('settings.chain')}>
            {LEVELS.filter((l) => l !== 'targeted' || isSet(s.levels.targeted)).map((l) => (
              <li key={l} className={l === active ? 'on' : undefined} aria-current={l === active ? 'true' : undefined}>
                <b>{t(LEVEL_KEY[l])}</b> {l === 'tenant' && !own ? t('settings.inherits') : show(t, l === 'tenant' ? tenantValue : s.levels[l])}
              </li>
            ))}
          </ol>
        )}
        {s.org_unit_overrides > 0 && <p className="org">{t('settings.org_overrides', { n: s.org_unit_overrides })}</p>}
      </div>
      <div className="control">
        {s.secret ? (
          <span className="muted">{t('settings.secret')}</span>
        ) : (
          <Control s={s} t={t} value={current} disabled={disabled} onChange={change} />
        )}
        {s.type === 'int' && isSet(s.min) && isSet(s.max) && (
          <span className="range">
            {t(s.ceiling !== null && s.ceiling === s.max ? 'settings.range_ceiling' : 'settings.range', { min: s.min!, max: s.max! })}
          </span>
        )}
        {!s.can_edit && <span className="range">{t('settings.cannot_edit')}</span>}
        {own && !disabled && (
          <button type="button" className="link" onClick={reset}>
            {t(RESET_KEY[from])}
          </button>
        )}
      </div>
    </article>
  );
}

function Control({ s, t, value, disabled, onChange }: { s: Explained; t: T; value: unknown; disabled: boolean; onChange: (v: unknown) => void }) {
  const [text, setText] = useState<string | null>(null);
  const label = s.label;
  if (s.allowed || s.type === 'time_zone') {
    const options = s.allowed ?? Intl.supportedValuesOf('timeZone');
    const opts = options.includes(String(value)) ? options : [String(value), ...options];
    return (
      <select aria-label={label} value={String(value)} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
        {opts.map((o) => (
          <option key={o} value={o}>
            {o}
          </option>
        ))}
      </select>
    );
  }
  if (s.type === 'int') {
    const bad = text !== null && !inRange(text, s.min, s.max);
    return (
      <>
        <input
          type="number"
          aria-label={label}
          min={s.min ?? undefined}
          max={s.max ?? undefined}
          step={1}
          value={text ?? String(value)}
          disabled={disabled}
          aria-invalid={bad || undefined}
          onChange={(e) => {
            setText(e.target.value);
            if (inRange(e.target.value, s.min, s.max)) onChange(Number(e.target.value));
          }}
          onBlur={() => !bad && setText(null)}
        />
        {bad && <span className="error" role="alert">{t('settings.out_of_range', { min: s.min ?? '…', max: s.max ?? '…' })}</span>}
      </>
    );
  }
  if (s.type === 'time_of_day')
    return <input type="time" aria-label={label} value={String(value)} disabled={disabled} onChange={(e) => e.target.value && onChange(e.target.value)} />;
  if (s.type === 'text_list' || s.type === 'date_list')
    return <ListControl s={s} t={t} value={Array.isArray(value) ? (value as string[]) : []} disabled={disabled} onChange={onChange} />;
  if (s.type === 'text')
    return <input type="text" aria-label={label} value={String(value ?? '')} disabled={disabled} onChange={(e) => onChange(e.target.value)} />;
  // module and flow sets are edited on their own page
  return <span className="muted">{t('settings.elsewhere')}</span>;
}

function inRange(text: string, min: number | null, max: number | null): boolean {
  if (!/^-?\d+$/.test(text.trim())) return false;
  const n = Number(text);
  return (min === null || n >= min) && (max === null || n <= max);
}

function ListControl({ s, t, value, disabled, onChange }: { s: Explained; t: T; value: string[]; disabled: boolean; onChange: (v: unknown) => void }) {
  const [next, setNext] = useState('');
  const id = useId();
  const full = s.max !== null && value.length >= s.max;
  const add = () => {
    const v = next.trim();
    if (!v || value.includes(v) || full) return;
    onChange([...value, v].sort());
    setNext('');
  };
  return (
    <div className="list-control">
      <ul aria-label={s.label}>
        {value.map((v) => (
          <li key={v}>
            {v}
            {!disabled && (
              <button type="button" aria-label={t('settings.list_remove', { item: v })} onClick={() => onChange(value.filter((x) => x !== v))}>
                ×
              </button>
            )}
          </li>
        ))}
      </ul>
      {!disabled && (
        <div className="add">
          <label htmlFor={id} className="sr-only">
            {t('settings.list_new', { label: s.label })}
          </label>
          <input id={id} type={s.type === 'date_list' ? 'date' : 'text'} value={next} onChange={(e) => setNext(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && add()} />
          <button type="button" className="btn quiet" onClick={add} disabled={full}>
            {t('settings.list_add')}
          </button>
        </div>
      )}
    </div>
  );
}
