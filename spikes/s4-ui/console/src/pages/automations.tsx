import { useEffect, useRef, useState } from 'react';
import type { Key, T } from '../i18n';
import type { Draft } from '../draft';
import type { Loaded } from '../source';
import { failed, NotConnected, SupportName } from './state';

/** `GET /v1/settings/automations` (crates/kernel/src/automations/doc.rs): the agency's live flows, read only. */
export type AutomationsDoc = { version: number; flows: Flow[] };
type Unit = 'days' | 'minutes';
type Bounds = { min: number; max: number };
const WEEK = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] as const;
type Weekday = (typeof WEEK)[number];
/** One flow's timing (manifest `TenantTiming`): an offset in one unit, or `at` and/or `days`. A pack's offset may name a
 *  setting (`before`, `after`) instead of a number. */
type Timing = { offset?: { days?: number; minutes?: number; before?: string; after?: string }; at?: string; days?: Weekday[] };
type Levels = { version: boolean; platform: boolean; tenant: boolean };
export type Flow = {
  id: string; label: string; label_key: string; version: number; trigger: string;
  /** What the live version lets the agency change (its `tenant:` block); absent parts are not changeable. */
  changeable: { can_turn_off?: boolean; offset?: Partial<Record<Unit, Bounds>>; at?: { from: string; to: string }; days?: boolean };
  declared: Timing; effective: Timing; timing_ignored: boolean; off: boolean; off_ignored: boolean;
  paused: Levels; shadow: Levels;
  /** Read from the pack's live version (crates/server/src/settings_automations.rs): false for a flow that always runs,
   *  which the server refuses to pause (`config.flow_always_runs`); `sends` is false for one that sends no message. An
   *  older server leaves both out: the page then offers the pause as before and lists the flow with the messages. */
  can_pause?: boolean; sends?: boolean;
  /** With a server draft that changes the timing: the pending messages its publish would make due at once. */
  burst?: number;
};
type Edit = { connected: boolean; draft: Draft; set: (key: string, value: unknown) => void };

// The three settings this section drafts, each whole: a change to one flow keeps the others' entries.
export const OFF = 'automations.off';
export const TIMING = 'automations.timing';
export const PAUSED = 'automations.paused';
const ENDPOINT = 'GET /v1/settings/automations';
const PARTS = ['offset', 'at', 'days'] as const;

const canon = (v: unknown): unknown =>
  Array.isArray(v) ? [...v].map(canon).sort() : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, canon(x)])) : v;
const same = (a: unknown, b: unknown) => JSON.stringify(canon(a)) === JSON.stringify(canon(b));

/** The agency's live values of the three keys, from the doc: the flows it turned off (not one the version keeps on:
 *  the server refuses a value that lists it, `automations.not_optional`), the flows it paused (not one that now always runs: the server refuses that, `config.flow_always_runs`, so
 *  an old entry leaves with the next change), and its timing: the parts of the effective timing that are not
 *  the declared one. A value for a flow that is not live, or a timing the version ignores, is not in the doc. */
export function liveValues(d: AutomationsDoc) {
  const timing: Record<string, Timing> = {};
  for (const f of d.flows) {
    const own: Timing = {};
    for (const k of PARTS) if (f.effective[k] !== undefined && !same(f.effective[k], f.declared[k])) Object.assign(own, { [k]: f.effective[k] });
    if (Object.keys(own).length) timing[f.id] = own;
  }
  return { off: d.flows.filter((f) => f.off).map((f) => f.id), paused: d.flows.filter((f) => f.paused.tenant && f.can_pause !== false).map((f) => f.id), timing };
}

/** A count that goes up each time `v` changes after the first render: a resource read again on it. */
export function useChanges(v: string) {
  const [n, setN] = useState(0);
  const last = useRef(v);
  useEffect(() => {
    if (last.current === v) return;
    last.current = v;
    setN((x) => x + 1);
  }, [v]);
  return n;
}

export function AutomaticMessages({ v, t, edit }: { v: Loaded<AutomationsDoc>; t: T; edit: Edit }) {
  return (
    <section className="automatic" aria-labelledby="automatic-title">
      <h2 id="automatic-title">{t('auto.title')}</h2>
      {v.state === 'not-connected' || (v.state === 'error' && v.status === 404) ? (
        <NotConnected t={t} endpoint={ENDPOINT} />
      ) : v.state === 'error' ? (
        <p className="card error" role="alert">{failed(v, t)}</p>
      ) : v.state === 'loading' ? (
        <p className="muted" role="status">{t('state.loading')}</p>
      ) : (
        <Flows d={v.data} t={t} edit={edit} />
      )}
    </section>
  );
}

function Flows({ d, t, edit }: { d: AutomationsDoc; t: T; edit: Edit }) {
  const live = liveValues(d);
  const drafted = <V,>(key: string, empty: V, liveV: V): V => (key in edit.draft ? ((edit.draft[key] ?? empty) as V) : liveV);
  const off = drafted<string[]>(OFF, [], live.off);
  const paused = drafted<string[]>(PAUSED, [], live.paused);
  const timing = drafted<Record<string, Timing>>(TIMING, {}, live.timing);
  // a whole value goes to the draft unless it is the live one again (then the key leaves the draft)
  const put = (key: string, next: unknown, liveV: unknown) => edit.set(key, same(next, liveV) ? undefined : next);
  const toggle = (key: string, list: string[], liveV: string[], id: string, on: boolean) =>
    put(key, on ? [...new Set([...list, id])] : list.filter((x) => x !== id), liveV);
  const setTiming = (f: Flow, part: Timing) => {
    const entry: Timing = { ...timing[f.id], ...part };
    // a part back at the declared timing is no value of the agency's
    for (const k of PARTS) if (entry[k] !== undefined && same(entry[k], f.declared[k])) delete entry[k];
    const { [f.id]: _, ...rest } = timing;
    put(TIMING, Object.keys(entry).length ? { ...rest, [f.id]: entry } : rest, live.timing);
  };
  const disabled = !edit.connected;
  // a flow that sends no message is listed apart, after the others: its pause or timing changes what is kept, never
  // what is sent
  const sending = d.flows.filter((f) => f.sends !== false);
  const ordered = [...sending, ...d.flows.filter((f) => f.sends === false)];
  return (
    <div className="card automations">
      <ul>
        {ordered.map((f, i) => {
          const isOff = f.changeable.can_turn_off === true && off.includes(f.id);
          const isPaused = paused.includes(f.id);
          const shown: Timing = { ...f.declared, ...timing[f.id] };
          const changed = [OFF, PAUSED].some((k) => k in edit.draft && (k === OFF ? off : paused).includes(f.id) !== (k === OFF ? live.off : live.paused).includes(f.id))
            || (TIMING in edit.draft && !same(timing[f.id] ?? {}, live.timing[f.id] ?? {}));
          const state: Key = f.paused.platform ? 'auto.state.paused_platform' : isPaused ? 'auto.state.paused_agency' : isOff ? 'auto.state.off' : 'auto.state.on';
          const head = i === sending.length && (
            <li key="quiet" data-testid="quiet-head">
              <h3>{t('auto.quiet.title')}</h3>
              <span className="range">{t('auto.quiet.lead')}</span>
            </li>
          );
          return [
            head,
            <li key={f.id} data-flow={f.id}>
              <div>
                <b>
                  {f.label} {changed && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
                </b>
                <span className="range" data-testid="flow-state">
                  {t(state)}
                  {(f.shadow.version || f.shadow.platform || f.shadow.tenant) && ` · ${t('auto.state.trial')}`}
                </span>
                <span className="range" data-testid="flow-timing">{t('auto.when', { when: timingWords(f.trigger, shown, t) })}</span>
                {f.off_ignored && <span className="range">{t('auto.off_ignored')}</span>}
                {f.timing_ignored && <span className="range">{t('auto.timing_ignored')}</span>}
                {f.burst !== undefined && f.burst > 0 && (
                  <p className="warn" data-testid="burst">
                    <span className="eyebrow">{t('auto.what_happens')}</span> {t(f.burst === 1 ? 'auto.burst.one' : 'auto.burst.many', { n: f.burst })}
                  </p>
                )}
                <SupportName name={`${f.id} ${f.version}`} t={t} />
              </div>
              <div className="control">
                {f.changeable.can_turn_off && (
                  <button type="button" role="switch" className="switch" aria-checked={!isOff} aria-label={t('auto.on_of', { name: f.label })} disabled={disabled} onClick={() => toggle(OFF, off, live.off, f.id, !isOff)} />
                )}
                {f.paused.platform ? (
                  <span className="chip locked">{t('auto.platform_locked')}</span>
                ) : f.can_pause === false ? (
                  <span className="chip locked">{t('auto.always_runs')}</span>
                ) : (
                  <button type="button" className="btn quiet" aria-pressed={isPaused} disabled={disabled} onClick={() => toggle(PAUSED, paused, live.paused, f.id, !isPaused)}>
                    {t(isPaused ? 'auto.resume' : 'auto.pause')}
                  </button>
                )}
                {Object.entries(f.changeable.offset ?? {}).map(([u, b]) => (
                  <OffsetInput key={u} unit={u as Unit} b={b} value={shown.offset?.[u as Unit]} disabled={disabled} t={t} onPick={(n) => setTiming(f, { offset: { [u]: n } })} />
                ))}
                {f.changeable.at && <AtInput range={f.changeable.at} value={shown.at ?? ''} disabled={disabled} t={t} onPick={(at) => setTiming(f, { at })} />}
                {f.changeable.days && (
                  <fieldset className="list-control" aria-label={t('auto.days')}>
                    <ul>
                      {WEEK.map((w) => {
                        const on = shown.days?.includes(w) ?? false;
                        return (
                          <li key={w}>
                            <label className="yes-no">
                              {/* at least one weekday: the last one ticked stays */}
                              <input type="checkbox" checked={on} disabled={disabled || (on && shown.days?.length === 1)} onChange={(e) => setTiming(f, { days: WEEK.filter((x) => (x === w ? e.target.checked : shown.days?.includes(x))) })} />
                              {t(`auto.day.${w}` as Key)}
                            </label>
                          </li>
                        );
                      })}
                    </ul>
                  </fieldset>
                )}
                {f.sends !== false && <button type="button" className="btn quiet" disabled title={t('auto.test_not_connected')}>{t('auto.send_test')}</button>}
              </div>
            </li>,
          ];
        })}
        <li>
          <span className="range" data-testid="test-not-connected">{t('auto.test_not_connected')}</span>
        </li>
      </ul>
    </div>
  );
}

/** A number in the unit's range; one outside it, or not whole, is said and not drafted. */
function OffsetInput({ unit, b, value, disabled, t, onPick }: { unit: Unit; b: Bounds; value: number | undefined; disabled: boolean; t: T; onPick: (n: number) => void }) {
  const [text, setText] = useState(value === undefined ? '' : String(value));
  // the same input while typing (a new one would lose the focus): it takes a value only when it is another number;
  // a unit the timing no longer uses goes empty, so the field shows no number that is not drafted
  useEffect(() => {
    setText((x) => (value === undefined ? '' : x !== '' && Number(x) === value ? x : String(value)));
  }, [value]);
  const n = Number(text);
  const bad = text !== '' && !(Number.isInteger(n) && n >= b.min && n <= b.max);
  return (
    <label className="field">
      {t(unit === 'days' ? 'auto.offset.days' : 'auto.offset.minutes', { min: b.min, max: b.max })}
      <input type="number" step={1} min={b.min} max={b.max} value={text} disabled={disabled} aria-invalid={bad || undefined}
        onChange={(e) => {
          setText(e.target.value);
          const x = Number(e.target.value);
          if (e.target.value !== '' && Number.isInteger(x) && x >= b.min && x <= b.max) onPick(x);
        }} />
      {bad && <span className="error" role="alert">{t('auto.out_of_range', { min: b.min, max: b.max })}</span>}
    </label>
  );
}

/** A local time `HH:MM` within the range, both ends included. */
function AtInput({ range, value, disabled, t, onPick }: { range: { from: string; to: string }; value: string; disabled: boolean; t: T; onPick: (at: string) => void }) {
  const [text, setText] = useState(value);
  useEffect(() => {
    setText((x) => (x === value ? x : value));
  }, [value]);
  const ok = (x: string) => /^\d\d:\d\d$/.test(x) && x >= range.from && x <= range.to;
  const bad = text !== '' && !ok(text);
  return (
    <label className="field">
      {t('auto.at', { from: range.from, to: range.to })}
      <input type="time" min={range.from} max={range.to} value={text} disabled={disabled} aria-invalid={bad || undefined}
        onChange={(e) => {
          setText(e.target.value);
          if (ok(e.target.value)) onPick(e.target.value);
        }} />
      {bad && <span className="error" role="alert">{t('auto.at_out_of_range', { from: range.from, to: range.to })}</span>}
    </label>
  );
}

/** A timing in words: "the day before", "2 hours before", "at 19:30 on Mon, Tue". */
export function timingWords(trigger: string, x: Timing, t: T): string {
  if (trigger === 'schedule' && x.at) {
    const days = x.days ?? [];
    // no weekday listed runs every day, as all seven do
    if (days.length === 0 || days.length === WEEK.length) return t('auto.timing.daily', { at: x.at });
    return t('auto.timing.at_on', { at: x.at, days: days.map((d) => t(`auto.day.${d}` as Key)).join(', ') });
  }
  if (trigger !== 'relative_time' || !x.offset) return t('auto.timing.event');
  const o = x.offset;
  if (o.before !== undefined || o.after !== undefined) return t('auto.timing.setting');
  if (o.days !== undefined) {
    if (o.days === 0) return t('auto.timing.same_day');
    if (Math.abs(o.days) === 1) return t(o.days < 0 ? 'auto.timing.day_before' : 'auto.timing.day_after');
    return t(o.days < 0 ? 'auto.timing.before' : 'auto.timing.after', { amount: t('auto.unit.days', { n: Math.abs(o.days) }) });
  }
  const m = o.minutes ?? 0;
  if (m === 0) return t('auto.timing.at_time');
  const a = Math.abs(m);
  const amount = a % 60 === 0 ? t(a === 60 ? 'auto.unit.hour' : 'auto.unit.hours', { n: a / 60 }) : t(a === 1 ? 'auto.unit.minute' : 'auto.unit.minutes', { n: a });
  return t(m < 0 ? 'auto.timing.before' : 'auto.timing.after', { amount });
}
