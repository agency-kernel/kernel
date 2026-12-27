import { useId, useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES, type Loaded } from '../source';
import { refused, Resourced, SupportName } from './state';

/** One key of `GET /v1/platform/values` (crates/server/src/platform/values.rs, ADR 029 item 5). */
export type PlatformValue = {
  key: string; type: string; label: string; secret: boolean; value: unknown; default: unknown; set: boolean;
  min: number | null; max: number | null; options: string[]; ceiling: boolean; editable: boolean;
  /** A format the entries follow (a role and an id...): its options are then not whole values. Not served yet. */
  format?: string | null;
};
export type PlatformValues = { version: number; items: PlatformValue[] };

/** The list kinds: a set of texts, of automations (by id, ADR 029) and of modules (by id). */
const LISTS = ['text_list', 'flow_set', 'module_set'];
/** The kinds of value this page can change; any other is shown only. */
const EDITS = ['int', 'bool', 'text', 'time_of_day', 'time_zone', 'https_url', ...LISTS];
const REFUSAL: Record<string, Key> = {
  'record.stale': 'limits.refused.stale', 'config.out_of_range': 'limits.refused.out_of_range', 'record.nothing_to_change': 'limits.refused.nothing',
  'platform.value_read_at_start': 'limits.refused.read_at_start', 'platform.value_secret': 'limits.refused.secret', 'config.bad_value': 'limits.refused.bad_value',
  'config.unknown_flow': 'limits.refused.unknown_flow', 'module.unknown': 'limits.refused.unknown_module', 'module.missing_dependency': 'limits.refused.module_needs',
};

const asList = (v: unknown): string[] => (Array.isArray(v) ? v.map(String) : []);
/** Whether two values of a list kind are the same: a text list in its order (a rank, columns), a set in any. */
function same(type: string, a: string[], b: string[]): boolean {
  const [x, y] = type === 'text_list' ? [a, b] : [[...a].sort(), [...b].sort()];
  return x.length === y.length && x.every((v, i) => v === y[i]);
}

/** Boxes to tick only where the served choices are whole values: none of its own format, each value one of them. */
const boxes = (x: PlatformValue) => x.options.length > 0 && !x.format && asList(x.value).every((v) => x.options.includes(v));

/** Turns what is typed into the value sent; undefined: not a value of this kind. */
function parsed(v: PlatformValue, typed: string): unknown {
  if (v.type === 'int') return /^-?\d+$/.test(typed.trim()) ? Number(typed) : undefined;
  if (v.type === 'bool') return typed === 'true' ? true : typed === 'false' ? false : undefined;
  return typed === '' ? undefined : typed;
}

/**
 * The platform's values: what holds for every agency, and the ceilings no pack or agency can exceed. A platform admin
 * changes some at once, with a reason kept in the platform's activity; the others see them only.
 */
export function LimitsPage({ v, t, token, admin, changed }: { v: Loaded<PlatformValues>; t: T; token?: string; admin: boolean; changed: () => void }) {
  const [answer, setAnswer] = useState<PlatformValues | null>(null);
  const [typed, setTyped] = useState<Record<string, string>>({});
  // a list's new value by key, with the value it was made from: when that one changed (another operator, read
  // again), the edit is dropped and said so, never sent over the newer list
  const [lists, setLists] = useState<Record<string, { from: string[]; to: string[] }>>({});
  // what is typed in a list's box and not yet added: it holds the save back
  const [pending, setPending] = useState<Record<string, string>>({});
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ text: string; stale: boolean } | null>(null);
  const sending = useRef(false);
  const bounds = (x: PlatformValue) => {
    if (LISTS.includes(x.type)) return x.max !== null ? t('limits.most', { max: x.max }) : '—';
    if (x.options.length) return x.options.join(', ');
    return x.min !== null || x.max !== null ? t('limits.range', { min: x.min ?? '—', max: x.max ?? '—' }) : '—';
  };
  const shown = (x: PlatformValue, value: unknown) => {
    if (x.secret) return <span className="muted">{t('limits.secret')}</span>;
    if (value === null || value === undefined) return '—';
    if (typeof value === 'boolean') return t(value ? 'limits.yes' : 'limits.no');
    if (Array.isArray(value)) return value.length ? value.join(', ') : t('limits.empty');
    return typeof value === 'object' ? JSON.stringify(value) : String(value);
  };
  return (
    <Resourced v={v} t={t}>
      {(listed) => {
        const d = answer && answer.version >= listed.version ? answer : listed;
        // what will be sent: each changed key's new value, or null to take the platform's value away
        const values: Record<string, unknown> = {};
        let wrong = false;
        for (const [k, s] of Object.entries(typed)) {
          const x = d.items.find((i) => i.key === k);
          if (!x) continue;
          const p = s === '\0default' ? null : parsed(x, s);
          if (p === undefined) wrong = wrong || s !== '';
          else values[k] = p;
        }
        const moved = new Set<string>();
        for (const [k, l] of Object.entries(lists)) {
          const x = d.items.find((i) => i.key === k);
          if (!x || k in values) continue;
          if (same(x.type, l.from, asList(x.value))) values[k] = l.to;
          else moved.add(k);
        }
        const held = Object.entries(pending).some(([k, v]) => v.trim() !== '' && typed[k] !== '\0default');
        wrong = wrong || held;
        const count = Object.keys(values).length;
        const save = async () => {
          if (sending.current || !count || wrong || !reason.trim()) return;
          sending.current = true;
          setBusy(true);
          setError(null);
          try {
            const next = FIXTURES
              ? { version: d.version + 1, items: d.items.map((x) => (x.key in values ? { ...x, value: values[x.key] ?? x.default, set: values[x.key] !== null } : x)) }
              : ((await call('PATCH', '/v1/platform/values', token, '', { version: d.version, values, reason: reason.trim() })) as PlatformValues);
            setAnswer(next);
            setTyped({});
            setLists({});
            setPending({});
            setReason('');
          } catch (e) {
            const w = why(e);
            const params = Object.fromEntries(Object.entries((e as { params?: Record<string, unknown> }).params ?? {}).map(([k, x]) => [k, String(x)]));
            setError({ text: w.code && REFUSAL[w.code] ? t(REFUSAL[w.code], { key: '', value: '', module: '', needs: '', ...params }) : refused(w, t), stale: w.code === 'record.stale' });
          } finally {
            sending.current = false;
            setBusy(false);
          }
        };
        return (
          <section className="card" data-section="limits">
            <h2>{t('limits.title')}</h2>
            <p className="muted">{t(admin ? 'limits.note_admin' : 'limits.note_view')}</p>
            <div className="table-box">
              <table>
                <thead>
                  <tr>{(['setting', 'now', 'default', 'bounds', 'change'] as const).map((c) => <th key={c} scope="col">{t(`limits.col.${c}`)}</th>)}</tr>
                </thead>
                <tbody>
                  {d.items.map((x) => {
                    const s = typed[x.key] ?? '';
                    const set = (to: string) => setTyped({ ...typed, [x.key]: to });
                    const bad = s !== '' && s !== '\0default' && parsed(x, s) === undefined;
                    return (
                      <tr key={x.key} data-key={x.key}>
                        <th scope="row">{x.label} <SupportName name={x.key} t={t} /></th>
                        <td>{shown(x, x.value)}{x.set && <span className="chip">{t('limits.set')}</span>}{x.ceiling && <span className="chip">{t('limits.ceiling')}</span>}</td>
                        <td>{shown(x, x.default)}</td>
                        <td>{bounds(x)}</td>
                        <td>
                          {!admin ? null : x.secret ? (
                            <span className="muted">{t('limits.secret_where')}</span>
                          ) : !x.editable ? (
                            <span className="muted">{t('limits.at_start')}</span>
                          ) : !EDITS.includes(x.type) ? (
                            <span className="muted">{t('limits.kind_not_here')}</span>
                          ) : LISTS.includes(x.type) ? (
                            <>
                              <ListEdit x={x} t={t} now={!moved.has(x.key) && lists[x.key] ? lists[x.key].to : asList(x.value)} disabled={s === '\0default'}
                                next={pending[x.key] ?? ''} setNext={(n) => setPending({ ...pending, [x.key]: n })} onChange={(l) => {
                                  const { [x.key]: _, ...rest } = lists;
                                  const from = asList(x.value);
                                  setLists(same(x.type, l, from) ? rest : { ...rest, [x.key]: { from, to: l } });
                                }} />
                              {moved.has(x.key) && <p className="error">{t('limits.list_moved')}</p>}
                              {(pending[x.key] ?? '').trim() !== '' && s !== '\0default' && <p className="error">{t('limits.list_pending')}</p>}
                              {x.set && <label className="check"><input type="checkbox" checked={s === '\0default'} onChange={(e) => set(e.target.checked ? '\0default' : '')} /> {t('limits.use_default')}</label>}
                            </>
                          ) : (
                            <>
                              <label className="field inline">
                                {t('limits.new_value')}
                                {x.type === 'bool' || x.options.length ? (
                                  <select value={s === '\0default' ? '' : s} onChange={(e) => set(e.target.value)}>
                                    <option value="">—</option>
                                    {(x.type === 'bool' ? ['true', 'false'] : x.options).map((o) => <option key={o} value={o}>{x.type === 'bool' ? t(o === 'true' ? 'limits.yes' : 'limits.no') : o}</option>)}
                                  </select>
                                ) : (
                                  <input type="text" inputMode={x.type === 'int' ? 'numeric' : undefined} value={s === '\0default' ? '' : s} aria-invalid={bad} onChange={(e) => set(e.target.value)} />
                                )}
                              </label>
                              {bad && <p className="error">{t('limits.not_a_value')}</p>}
                              {x.set && <label className="check"><input type="checkbox" checked={s === '\0default'} onChange={(e) => set(e.target.checked ? '\0default' : '')} /> {t('limits.use_default')}</label>}
                            </>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            {admin && (
              <div className="limits-save">
                <label className="field">
                  {t('limits.reason')}
                  <textarea value={reason} onChange={(e) => setReason(e.target.value)} required />
                </label>
                <button type="button" disabled={busy || !count || wrong || !reason.trim()} onClick={save}>{t('limits.save', { count })}</button>
                {error && (
                  <p className="error" role="alert">
                    {error.text}{' '}
                    {error.stale && <button type="button" onClick={() => (setError(null), setAnswer(null), changed())}>{t('limits.read_again')}</button>}
                  </p>
                )}
              </div>
            )}
          </section>
        );
      }}
    </Resourced>
  );
}

/**
 * A list's new value. With the choices served, a box for each; else each entry with a way to take it out, and one to
 * add (an automation or a module by its id: the server refuses one it does not know, in words).
 */
function ListEdit({ x, t, now, disabled, next, setNext, onChange }: {
  x: PlatformValue; t: T; now: string[]; disabled: boolean; next: string; setNext: (n: string) => void; onChange: (l: string[]) => void;
}) {
  const id = useId();
  const hints = useId();
  const full = x.max !== null && now.length >= x.max;
  const kind = x.type as 'text_list' | 'flow_set' | 'module_set';
  // a box ticked again goes back where it stood, so a list in order (columns, a rank) never moves unseen; a new one goes last
  const was = asList(x.value);
  const ticked = (o: string) => [...was.filter((v) => v === o || now.includes(v)), ...now.filter((v) => !was.includes(v)), ...(was.includes(o) ? [] : [o])];
  if (boxes(x))
    return (
      <fieldset className="list-control limits-list" disabled={disabled}>
        <legend className="sr-only">{t('limits.new_value')}</legend>
        {x.options.map((o) => (
          <label key={o} className="check">
            <input type="checkbox" checked={now.includes(o)} disabled={!now.includes(o) && full} onChange={(e) => onChange(e.target.checked ? ticked(o) : now.filter((v) => v !== o))} /> {o}
          </label>
        ))}
        {kind === 'text_list' && !same(kind, now, was) && <p className="muted">{t('limits.in_order', { list: now.join(', ') || t('limits.empty') })}</p>}
        {kind === 'module_set' && <p className="muted">{t('limits.pack_wins')}</p>}
      </fieldset>
    );
  const add = () => {
    const v = next.trim();
    if (!v || now.includes(v) || full) return;
    onChange([...now, v]);
    setNext('');
  };
  return (
    <div className="list-control limits-list">
      <ul aria-label={t('limits.new_value')}>
        {now.map((v, i) => (
          <li key={v}>
            {v}
            {!disabled && kind === 'text_list' && i > 0 && (
              <button type="button" aria-label={t('limits.list_earlier', { item: v })} onClick={() => onChange([...now.slice(0, i - 1), v, now[i - 1], ...now.slice(i + 1)])}>↑</button>
            )}
            {!disabled && <button type="button" aria-label={t('limits.list_remove', { item: v })} onClick={() => onChange(now.filter((w) => w !== v))}>×</button>}
          </li>
        ))}
      </ul>
      {!disabled && (
        <div className="add">
          <label htmlFor={id} className="sr-only">{t(`limits.list_new.${kind}`)}</label>
          <input id={id} type="text" value={next} list={x.options.length ? hints : undefined} onChange={(e) => setNext(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && add()} />
          {x.options.length > 0 && <datalist id={hints}>{x.options.map((o) => <option key={o} value={o} />)}</datalist>}
          <button type="button" className="btn quiet" onClick={add} disabled={full || !next.trim()}>{t('limits.list_add')}</button>
        </div>
      )}
      {kind !== 'text_list' && <p className="muted">{t('limits.by_id')}</p>}
      {kind === 'module_set' && <p className="muted">{t('limits.pack_wins')}</p>}
    </div>
  );
}
