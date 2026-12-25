import { useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import { FIXTURES, type Loaded } from '../source';
import { refused, Resourced, SupportName } from './state';

/** One key of `GET /v1/platform/values` (crates/server/src/platform/values.rs, ADR 029 item 5). */
export type PlatformValue = {
  key: string; type: string; label: string; secret: boolean; value: unknown; default: unknown; set: boolean;
  min: number | null; max: number | null; options: string[]; ceiling: boolean; editable: boolean;
};
export type PlatformValues = { version: number; items: PlatformValue[] };

/** The kinds of value this page can change; any other is shown only. */
const EDITS = ['int', 'bool', 'text', 'time_of_day', 'time_zone', 'https_url'];
const REFUSAL: Record<string, Key> = { 'record.stale': 'limits.refused.stale', 'config.out_of_range': 'limits.refused.out_of_range', 'record.nothing_to_change': 'limits.refused.nothing', 'platform.value_read_at_start': 'limits.refused.read_at_start', 'platform.value_secret': 'limits.refused.secret' };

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
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ text: string; stale: boolean } | null>(null);
  const sending = useRef(false);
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
            setReason('');
          } catch (e) {
            const w = why(e);
            setError({ text: w.code && REFUSAL[w.code] ? t(REFUSAL[w.code], { key: String((e as { params?: { key?: string } }).params?.key ?? '') }) : refused(w, t), stale: w.code === 'record.stale' });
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
                        <td>{x.options.length ? x.options.join(', ') : x.min !== null || x.max !== null ? t('limits.range', { min: x.min ?? '—', max: x.max ?? '—' }) : '—'}</td>
                        <td>
                          {!admin ? null : x.secret ? (
                            <span className="muted">{t('limits.secret_where')}</span>
                          ) : !x.editable ? (
                            <span className="muted">{t('limits.at_start')}</span>
                          ) : !EDITS.includes(x.type) ? (
                            <span className="muted">{t('limits.kind_not_here')}</span>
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
                                  <input type={x.type === 'int' ? 'number' : 'text'} min={x.min ?? undefined} max={x.max ?? undefined} value={s === '\0default' ? '' : s} aria-invalid={bad} onChange={(e) => set(e.target.value)} />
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
