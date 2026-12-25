import { useId, useMemo, useState } from 'react';
import type { Key, T } from '../i18n';
import type { Loaded } from '../source';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import { refused, Resourced, SupportName } from './state';

/** The chain, top to bottom: the declared default, then each level that sets its own value. */
type Level = 'default' | 'platform' | 'pack' | 'tenant';
const LEVEL_KEY: Record<Level, Key> = { default: 'settings.level.default', platform: 'settings.level.platform', pack: 'settings.level.pack', tenant: 'settings.level.tenant' };
const RESET_KEY: Record<Level, Key> = { default: 'settings.reset.default', platform: 'settings.reset.platform', pack: 'settings.reset.pack', tenant: 'settings.reset.pack' };

/** A pack value under a condition, e.g. `{ when: { mode: 'remote', audience: ['coordinator'] }, value: 3 }`. */
type Targeted = { when: Record<string, unknown>; value: unknown };
/** One key of `GET /v1/settings/explain` (crates/server/src/settings_explain.rs; fixtures/README.md). */
export type Explained = {
  key: string;
  type: string;
  label: string;
  /** null for a key the console registry does not place */
  help: string | null;
  group: { id: string; label: string; order: number } | null;
  risk: 'low' | 'medium' | 'high' | null;
  order: number | null;
  value: unknown;
  source: 'platform' | 'pack' | 'tenant';
  default: unknown;
  /** each level's OWN value, null when that level sets none */
  levels: { platform: unknown; pack: unknown; targeted: Targeted[]; tenant: unknown };
  min: number | null;
  max: number | null;
  ceiling: unknown;
  /** the allowed values of a closed text key, [] when open */
  options: string[];
  org_unit_overrides: number;
  secret: boolean;
  can_edit: boolean;
};
export type Explain = { version: number; items: Explained[] };

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const isSet = (v: unknown) => v !== null && v !== undefined;
/** The level a tenant without its own value inherits from: the nearest above it that sets one, else the default. */
export const inheritedLevel = (s: Explained): Exclude<Level, 'tenant'> => (isSet(s.levels.pack) ? 'pack' : isSet(s.levels.platform) ? 'platform' : 'default');
const levelValue = (s: Explained, l: Level): unknown => (l === 'default' ? s.default : s.levels[l]);
/** What the tenant gets without its own value. */
export const inheritedValue = (s: Explained): unknown => levelValue(s, inheritedLevel(s));
const OTHER = { id: 'other', order: Number.MAX_SAFE_INTEGER };
const byOrder = (a: Explained, b: Explained) => (a.order ?? Number.MAX_SAFE_INTEGER) - (b.order ?? Number.MAX_SAFE_INTEGER);

type Edit = { connected: boolean; refusal?: { message: string; status?: number; code?: string } | null; server?: { state: string; message?: string; status?: number }; draft: Draft; set: (key: string, value: unknown) => void };

export function SettingsPage({ v, t, edit }: { v: Loaded<Explain>; t: T; edit: Edit }) {
  return <Resourced v={v} t={t}>{(d) => <Settings d={d} t={t} edit={edit} />}</Resourced>;
}

function Settings({ d, t, edit }: { d: Explain; t: T; edit: Edit }) {
  const [q, setQ] = useState('');
  const [onlyChanged, setOnlyChanged] = useState(false);
  // areas in the registry's order; a key the registry does not place goes last, under "Other"
  const groupOf = (s: Explained) => s.group?.id ?? OTHER.id;
  const groups = useMemo(() => {
    const m = new Map<string, { label: string; order: number }>();
    for (const s of d.items) m.set(groupOf(s), s.group ?? { label: t('settings.group.other'), order: OTHER.order });
    return [...m.entries()].sort((a, b) => a[1].order - b[1].order).map(([id, g]) => [id, g.label] as const);
  }, [d, t]);
  const [group, setGroup] = useState(groups[0]?.[0] ?? '');
  const tenantValue = (s: Explained) => (s.key in edit.draft ? edit.draft[s.key] : s.levels.tenant);
  const match = (s: Explained) =>
    (!q || `${s.label} ${s.key} ${s.help ?? ''}`.toLowerCase().includes(q.toLowerCase())) && (!onlyChanged || isSet(tenantValue(s)));
  const shown = d.items.filter((s) => match(s) && (q || groupOf(s) === group)).sort(byOrder);
  return (
    <div className="settings">
      <div className="toolbar">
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
      {edit.server?.state === 'absent' && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: DRAFT_ENDPOINT })}
        </p>
      )}
      {(edit.refusal ?? (edit.server?.state === 'error' ? edit.server : null)) && (
        <p className="card note" role="note" data-state="read-only">
          {t('draft.cannot_save', { why: refused((edit.refusal ?? edit.server) as { message: string; status?: number; code?: string }, t) })}
        </p>
      )}
      <div className="settings-body">
        <nav className="areas" aria-label={t('settings.areas')}>
          {groups.map(([id, label]) => (
            <button key={id} type="button" aria-current={!q && id === group ? 'true' : undefined} onClick={() => setGroup(id)}>
              <span>{label}</span>
              <span className="count">{d.items.filter((s) => groupOf(s) === id && match(s)).length}</span>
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

/** A targeted value's condition as text: `mode remote, audience coordinator`. */
function when(w: Record<string, unknown>): string {
  return Object.entries(w)
    .map(([k, v]) => `${k} ${Array.isArray(v) ? v.join(' or ') : String(v)}`)
    .join(', ');
}

function show(t: T, v: unknown): string {
  if (!isSet(v)) return '—';
  if (Array.isArray(v)) return v.length ? v.join(', ') : t('settings.empty_list');
  if (typeof v === 'object') {
    // a map, such as messaging.texts (template, variant, channel, language: text): how many it holds, never "[object Object]"
    const n = leaves(v as object);
    return n ? t('settings.map_count', { n }) : t('settings.map_none');
  }
  return String(v);
}

function leaves(v: object): number {
  return Object.values(v).reduce<number>((n, x) => n + (x && typeof x === 'object' && !Array.isArray(x) ? leaves(x) : 1), 0);
}

function SettingCard({ s, t, edit, tenantValue }: { s: Explained; t: T; edit: Edit; tenantValue: unknown }) {
  const isDraft = s.key in edit.draft;
  const own = isSet(tenantValue);
  const from = inheritedLevel(s);
  // live: the kernel's effective `value` (a stored tenant value is capped to the ceiling there, not in `levels`)
  const current = isDraft ? (own ? tenantValue : inheritedValue(s)) : s.value;
  const capped = !isDraft && own && !same(s.levels.tenant, s.value);
  const active: Level = own ? 'tenant' : from;
  const chain: Level[] = ['default', ...(['platform', 'pack'] as const).filter((l) => isSet(s.levels[l])), 'tenant'];
  const disabled = !edit.connected || !s.can_edit;
  // A new value: kept in the draft unless it is what is live already (then the key leaves the draft).
  const change = (value: unknown) => {
    if (same(value, s.levels.tenant) || (!isSet(s.levels.tenant) && same(value, inheritedValue(s)))) edit.set(s.key, undefined);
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
        {s.help && <p>{s.help}</p>}
        <SupportName name={s.key} t={t} />
        {!s.secret && (
          <ol className="chain" aria-label={t('settings.chain')}>
            {chain.map((l) => (
              <li key={l} className={l === active ? 'on' : undefined} aria-current={l === active ? 'true' : undefined}>
                <b>{t(LEVEL_KEY[l])}</b> {l === 'tenant' && !own ? t('settings.inherits') : show(t, l === 'tenant' ? tenantValue : levelValue(s, l))}
                {l === 'tenant' && capped && <span className="when">{t('settings.capped', { value: show(t, s.value) })}</span>}
              </li>
            ))}
            {s.levels.targeted.map((x, i) => (
              <li key={`targeted-${i}`} className="targeted">
                <b>{t('settings.level.targeted')}</b> {show(t, x.value)} <span className="when">{t('settings.when', { when: when(x.when) })}</span>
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
            {t(isSet(s.ceiling) && s.ceiling === s.max ? 'settings.range_ceiling' : 'settings.range', { min: s.min!, max: s.max! })}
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
  if (s.options.length || s.type === 'time_zone') {
    const options = s.options.length ? s.options : Intl.supportedValuesOf('timeZone');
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
  // message texts, module and flow sets are edited on their own page
  return <span className="muted">{t(s.type === 'message_texts' ? 'settings.elsewhere_messages' : 'settings.elsewhere')}</span>;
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
