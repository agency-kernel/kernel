import { useId, useMemo, useState } from 'react';
import type { Key, T } from '../i18n';
import type { Loaded } from '../source';
import { DRAFT_ENDPOINT, type Draft, type Refusal, type useDraft } from '../draft';
import { ConfirmList, type Ticked } from './confirm-list';
import { refused, Resourced, SupportName } from './state';
import { show } from '../value';
import type { Versions } from '../versions';
import { EntryHistory } from './entry-history';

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
  /** A new value is confirmed by name when it is set (ADR 041): pages/confirm-list.tsx. */
  confirm?: boolean;
  /** each value is `option=name`: not shown yet */
  pairs?: boolean;
  can_edit: boolean;
  /** the registry's words (ADR 029 item 7, bok-ux-registry-words): `simple` in the agency's plain view, `advanced`
   *  under Advanced, `platform` the platform console's only; null for a key the registry does not place */
  level: 'simple' | 'advanced' | 'platform' | null;
  /** an everyday sentence with exactly one `{value}`, null when the key has none (then its label and help) */
  sentence: string | null;
  /** an example of what the value does, under the sentence */
  effect: string | null;
  /** other words people search it by */
  words: string[] | null;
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
/** The types whose control shows the value itself: only those can stand where a sentence's value goes. */
const IN_SENTENCE = ['time_zone', 'int', 'time_of_day', 'text_list', 'date_list', 'text'];
const holdsValue = (s: Explained) => !s.secret && (s.options.length > 0 || IN_SENTENCE.includes(s.type));
const byOrder = (a: Explained, b: Explained) => (a.order ?? Number.MAX_SAFE_INTEGER) - (b.order ?? Number.MAX_SAFE_INTEGER);

type Edit = { connected: boolean; refusal?: Refusal | null; server?: { state: string; message?: string; status?: number }; draft: Draft; busy: boolean; set: (key: string, value: unknown) => void; confirmNow: ReturnType<typeof useDraft>['confirmNow']; heard: (key: string) => void };

export function SettingsPage({ v, t, edit, versions }: { v: Loaded<Explain>; t: T; edit: Edit; versions?: Loaded<Versions> }) {
  return <Resourced v={v} t={t}>{(d) => <Settings d={d} t={t} edit={edit} versions={versions} />}</Resourced>;
}

function Settings({ d, t, edit, versions }: { d: Explain; t: T; edit: Edit; versions?: Loaded<Versions> }) {
  const [q, setQ] = useState('');
  const [onlyChanged, setOnlyChanged] = useState(false);
  // areas in the registry's order; a key the registry does not place goes last, under "Other"
  const groupOf = (s: Explained) => s.group?.id ?? OTHER.id;
  const groups = useMemo(() => {
    const m = new Map<string, { label: string; order: number }>();
    for (const s of d.items) if (s.level !== 'platform') m.set(groupOf(s), s.group ?? { label: t('settings.group.other'), order: OTHER.order });
    return [...m.entries()].sort((a, b) => a[1].order - b[1].order).map(([id, g]) => [id, g.label] as const);
  }, [d, t]);
  const [group, setGroup] = useState(groups[0]?.[0] ?? '');
  const tenantValue = (s: Explained) => (s.key in edit.draft ? edit.draft[s.key] : s.levels.tenant);
  const [advanced, setAdvanced] = useState(false);
  // what is ticked and not saved yet in the lists confirmed by name: kept while a search or another area hides them
  const [ticked, setTicked] = useState<Record<string, Ticked>>({});
  // a key at the platform level is the platform console's: the agency never sees it here
  const items = d.items.filter((s) => s.level !== 'platform');
  const said = (s: Explained) => [s.label, s.key, s.help, s.sentence, s.effect, ...(s.words ?? [])].join(' ').toLowerCase();
  const match = (s: Explained) => (!q || said(s).includes(q.toLowerCase())) && (!onlyChanged || isSet(tenantValue(s)));
  const inArea = items.filter((s) => match(s) && (q || groupOf(s) === group)).sort(byOrder);
  // the plain view first; the rest waits under Advanced, closed by default, but a search finds every key
  const simple = inArea.filter((s) => s.level === 'simple');
  const rest = inArea.filter((s) => s.level !== 'simple');
  const shown = q || !simple.length ? inArea : advanced ? [...simple, ...rest] : simple;
  // a value that must stay below another's (RULE-SES-036): said on its own card, naming the other by its label
  const order = orderOf(edit.refusal, items, t);
  // a list saved alone says its refusal on its own card, when that is on the page
  const own = (!!edit.refusal?.key && shown.some((s) => s.key === edit.refusal!.key)) || (!!order && shown.some((s) => s.key === order.key));
  return (
    <div className="settings">
      <div className="toolbar">
        <input
          type="search"
          className="search"
          aria-label={t('settings.search')}
          placeholder={t('settings.search_hint', { n: items.length })}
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
      {!own && (edit.refusal ?? (edit.server?.state === 'error' ? edit.server : null)) && (
        <p className="card note" role="note" data-state="read-only">
          {t('draft.cannot_save', { why: order?.said ?? refused((edit.refusal ?? edit.server) as { message: string; status?: number; code?: string }, t) })}
        </p>
      )}
      <div className="settings-body">
        <nav className="areas" aria-label={t('settings.areas')}>
          {groups.map(([id, label]) => (
            <button key={id} type="button" aria-current={!q && id === group ? 'true' : undefined} onClick={() => setGroup(id)}>
              <span>{label}</span>
              <span className="count">{items.filter((s) => groupOf(s) === id && match(s)).length}</span>
            </button>
          ))}
        </nav>
        <section className="cards" aria-live="polite">
          {shown.map((s) => (
            <SettingCard key={s.key} s={s} t={t} edit={edit} tenantValue={tenantValue(s)} version={d.version} ticked={ticked} setTicked={setTicked} versions={versions} refused={order?.key === s.key ? order.said : undefined} />
          ))}
          {shown.length === 0 && <p className="card empty">{t('settings.no_match')}</p>}
          {!q && simple.length > 0 && rest.length > 0 && (
            <button type="button" className="btn quiet" aria-expanded={advanced} onClick={() => setAdvanced(!advanced)}>
              {t(advanced ? 'settings.advanced_hide' : 'settings.advanced_show', { n: rest.length })}
            </button>
          )}
        </section>
      </div>
    </div>
  );
}

/** A `config.order` refusal in words: the key it names, and that its value must be less than the other key's. */
function orderOf(r: Refusal | null | undefined, items: Explained[], t: T): { key: string; said: string } | null {
  if (r?.code !== 'config.order' || typeof r.params?.key !== 'string') return null;
  const above = String(r.params.above ?? '');
  const label = items.find((s) => s.key === above)?.label ?? above;
  return { key: r.params.key, said: t('settings.refused_order', { limit: String(r.params.limit ?? ''), above: label }) };
}

/** A targeted value's condition as text: `mode remote, audience coordinator`. */
function when(w: Record<string, unknown>): string {
  return Object.entries(w)
    .map(([k, v]) => `${k} ${Array.isArray(v) ? v.join(' or ') : String(v)}`)
    .join(', ');
}

type Ticks = { ticked: Record<string, Ticked>; setTicked: (f: (all: Record<string, Ticked>) => Record<string, Ticked>) => void };

function SettingCard({ s, t, edit, tenantValue, version, ticked, setTicked, versions, refused: why }: { s: Explained; t: T; edit: Edit; tenantValue: unknown; version: number; versions?: Loaded<Versions>; refused?: string } & Ticks) {
  const alert = why && <p className="error" role="alert">{why}</p>;
  const isDraft = s.key in edit.draft;
  const own = isSet(tenantValue);
  const from = inheritedLevel(s);
  // live: the kernel's effective `value` (a stored tenant value is capped to the ceiling there, not in `levels`)
  const current = isDraft ? (own ? tenantValue : inheritedValue(s)) : s.value;
  const capped = !isDraft && own && !same(s.levels.tenant, s.value);
  const active: Level = own ? 'tenant' : from;
  const steps: Level[] = ['default', ...(['platform', 'pack'] as const).filter((l) => isSet(s.levels[l])), 'tenant'];
  const disabled = !edit.connected || !s.can_edit;
  // A new value: kept in the draft unless it is what is live already (then the key leaves the draft).
  const change = (value: unknown) => {
    if (same(value, s.levels.tenant) || (!isSet(s.levels.tenant) && same(value, inheritedValue(s)))) edit.set(s.key, undefined);
    else edit.set(s.key, value);
  };
  // Undo and a reset start the control afresh: a refused number typed in it goes with the change
  const [round, setRound] = useState(0);
  const reset = () => (setRound((n) => n + 1), isSet(s.levels.tenant) ? edit.set(s.key, null) : edit.set(s.key, undefined));
  const undo = () => (setRound((n) => n + 1), edit.set(s.key, undefined));
  const control = s.secret ? <span className="muted">{t('settings.secret')}</span> : s.confirm ? <ConfirmList s={s} t={t} disabled={disabled} version={version} edit={edit} ticked={ticked} setTicked={setTicked} /> : <Control key={round} s={s} t={t} value={current} disabled={disabled} onChange={change} />;
  const tags = (
    <>
      {isDraft && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
      {s.risk === 'high' && <span className="tag risk-tag">{t('settings.risk_high')}</span>}
      {/* the change leaves the draft: the value goes back to what is live */}
      {isDraft && !disabled && <button type="button" className="link" onClick={undo}>{t('settings.undo')}</button>}
    </>
  );
  const range = s.type === 'int' && isSet(s.min) && isSet(s.max) && (
    <span className="range">{t(isSet(s.ceiling) && s.ceiling === s.max ? 'settings.range_ceiling' : 'settings.range', { min: s.min!, max: s.max! })}</span>
  );
  const chain = !s.secret && (
          <ol className="chain" aria-label={t('settings.chain')}>
            {steps.map((l) => (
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
  );
  const more = (
    <>
      {chain}
      {s.org_unit_overrides > 0 && <p className="org">{t('settings.org_overrides', { n: s.org_unit_overrides })}</p>}
      {!s.secret && <EntryHistory versions={versions} entry={s.key} now={s.levels.tenant} t={t} />}
    </>
  );
  // a list confirmed by name is emptied in its own control, saved at once like every change to it
  const resetting = own && !disabled && !s.confirm && (
    <button type="button" className="link" onClick={reset}>
      {t(RESET_KEY[from])}
    </button>
  );
  const parts = s.sentence?.split('{value}');
  if (parts?.length === 2 && holdsValue(s))
    // the registry's sentence with the control where its value goes, the effect under it, the rest under Details
    return (
      <article className={`card setting sentence${isDraft ? ' draft' : ''}`} data-key={s.key}>
        <p className="said">
          <span>{parts[0]}</span>
          {control}
          <span>{parts[1]}</span>
          {tags}
        </p>
        {alert}
        {capped && <p className="when">{t('settings.capped', { value: show(t, s.value) })}</p>}
        {s.effect && <p className="effect">{s.effect}</p>}
        {!s.can_edit && <span className="range">{t('settings.cannot_edit')}</span>}
        <details className="more">
          <summary>{t('settings.details')}</summary>
          {!s.secret && <p>{t('settings.standard', { value: show(t, inheritedValue(s)) })}{range && ' · '}{range}</p>}
          {s.help && <p>{s.help}</p>}
          {more}
          <SupportName name={s.key} t={t} />
          {resetting}
        </details>
      </article>
    );
  return (
    <article className={`card setting${isDraft ? ' draft' : ''}`} data-key={s.key}>
      <div className="about">
        <h3>
          {s.label}
          {tags}
        </h3>
        {s.help && <p>{s.help}</p>}
        <SupportName name={s.key} t={t} />
        {more}
      </div>
      <div className="control">
        {control}
        {alert}
        {range}
        {!s.can_edit && <span className="range">{t('settings.cannot_edit')}</span>}
        {resetting}
      </div>
    </article>
  );
}

/** What a control reads of a setting: on Settings, and in the settings a new agency starts with (first-settings.tsx). */
type Field = Pick<Explained, 'type' | 'label' | 'min' | 'max' | 'options' | 'pairs'>;

export function Control({ s, t, value, disabled, onChange }: { s: Field; t: T; value: unknown; disabled: boolean; onChange: (v: unknown) => void }) {
  const [text, setText] = useState<string | null>(null);
  const label = s.label;
  // a list with its choices (occurrence.missing_alerts): one box each; a feature or automation set has its own page.
  // A list of pairs (`choice=name`, training.groups) has its choices alone in `options`: shown as it is stored until it
  // has a control of its own, since a box would drop its names
  if (s.options.length && s.type === 'text_list' && s.pairs) return <span className="muted" data-pairs>{show(t, value)}</span>;
  if (s.options.length && s.type === 'text_list') return <Choices s={s} value={Array.isArray(value) ? (value as string[]) : []} disabled={disabled} onChange={onChange} />;
  if ((s.options.length && !Array.isArray(value)) || s.type === 'time_zone') {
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
          // an empty field is no value: a form it is in is not sent (the value shown is the one sent)
          required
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
  // a yes-or-no setting is set here, like the others (it used to read "Changed on Modules & automations")
  if (s.type === 'bool')
    return (
      <label className="yes-no">
        <input type="checkbox" aria-label={label} checked={value === true} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
        {t(value === true ? 'settings.yes' : 'settings.no')}
      </label>
    );
  if (s.type === 'text')
    return <input type="text" aria-label={label} value={String(value ?? '')} disabled={disabled} onChange={(e) => onChange(e.target.value)} />;
  // message texts and module sets are edited on their own page
  return <span className="muted">{t(s.type === 'message_texts' ? 'settings.elsewhere_messages' : 'settings.elsewhere')}</span>;
}

/** The choices a list may hold, at most `max` of them. The stored order is kept (assignment.rules run in it): one
 *  unticked is taken out, one ticked goes at the end, and a stored value that is no longer a choice stays. */
function Choices({ s, value, disabled, onChange }: { s: Pick<Explained, 'label' | 'options' | 'max'>; value: string[]; disabled: boolean; onChange: (v: unknown) => void }) {
  const full = s.max !== null && value.length >= s.max;
  return (
    <fieldset className="choices" aria-label={s.label}>
      {s.options.map((o) => (
        <label key={o} className="yes-no">
          <input
            type="checkbox"
            checked={value.includes(o)}
            disabled={disabled || (full && !value.includes(o))}
            onChange={(e) => onChange(e.target.checked ? [...value, o] : value.filter((x) => x !== o))}
          />
          {o}
        </label>
      ))}
    </fieldset>
  );
}

function inRange(text: string, min: number | null, max: number | null): boolean {
  if (!/^-?\d+$/.test(text.trim())) return false;
  const n = Number(text);
  return (min === null || n >= min) && (max === null || n <= max);
}

function ListControl({ s, t, value, disabled, onChange }: { s: Field; t: T; value: string[]; disabled: boolean; onChange: (v: unknown) => void }) {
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
