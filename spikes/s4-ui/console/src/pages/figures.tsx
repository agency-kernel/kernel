import { useState } from 'react';
import type { T } from '../i18n';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import type { Loaded } from '../source';
import { Resourced } from './state';

/** What a figure should reach: above (`more`) or below (`less`) `value`; short of it up to `warn` is still acceptable. */
export type Goal = { value: number; warn?: number | null; better: 'more' | 'less' };
/**
 * `GET /v1/metrics` (row k-metrics-list, shape agreed in inbox/krpt 29 Dec): every measure the reader may see, of every
 * entity, with its goal and whether that goal is the agency's (`metrics.goals`) or the pack's. One of the agency's own
 * figures (`own`) has its goal in `metrics.own` and `goal_own` false (inbox/krpt 17:33Z).
 */
export type Metrics = {
  items: { id: string; entity: string; label: string; own: boolean; measure: string; unit?: string | null; goal: Goal | null; goal_own: boolean }[];
};
type Edit = { connected: boolean; draft: Draft; set: (key: string, value: unknown) => void };

/** The config key this page edits (packs/core/config-registry.yaml): each measure's id to the agency's goal. */
export const GOALS = 'metrics.goals';
export type Goals = Record<string, Goal>;
/**
 * The agency's own `metrics.goals` value out of `GET /v1/settings/explain` (`levels.tenant`, null when it set none);
 * an answer without the key cannot be edited from, so it is refused.
 */
export function goalsFrom(j: unknown): Goals | null {
  const item = (j as { items: { key: string; levels: { tenant: unknown } }[] }).items.find((i) => i.key === GOALS);
  if (!item) throw new Error(`no ${GOALS}`);
  return (item.levels.tenant as Goals | null) ?? null;
}
/** The largest goal the kernel takes (`Goal::MOST`). */
const MOST = 1e12;

/** The same goal: value, mark (none when absent) and side, whatever the order of the keys. */
const sameGoal = (a: Goal | undefined, b: Goal | undefined) =>
  a === b || (!!a && !!b && a.value === b.value && (a.warn ?? null) === (b.warn ?? null) && a.better === b.better);
const same = (a: Goals, b: Goals) => {
  const ids = new Set([...Object.keys(a), ...Object.keys(b)]);
  return [...ids].every((id) => sameGoal(a[id], b[id]));
};
/** A number typed in a box, a comma taken as the decimal point, or undefined when it is not one. */
const num = (s: string) => (/^-?\d+([.,]\d+)?$/.test(s.trim()) ? Number(s.trim().replace(',', '.')) : undefined);
/** Why the kernel would refuse this goal (`Goal::fits`), or null when it takes it. */
function refusal(g: Goal): 'range' | 'side' | null {
  const ok = (n: number) => n >= 0 && n <= MOST;
  if (!ok(g.value) || (g.warn != null && !ok(g.warn))) return 'range';
  if (g.warn != null && (g.better === 'more' ? g.warn > g.value : g.warn < g.value)) return 'side';
  return null;
}

/**
 * `stored`: the agency's own `metrics.goals` value as the settings give it (`levels.tenant`), read beside the figures
 * because the setting is replaced whole and keeps goals of figures the list leaves out (a module that is off).
 */
export function FiguresPage({ v, stored, t, edit }: { v: Loaded<Metrics>; stored: Loaded<Goals | null>; t: T; edit: Edit }) {
  return <Resourced v={v} t={t}>{(d) => <Figures d={d} stored={stored} t={t} edit={edit} />}</Resourced>;
}

type Typed = { value: string; warn: string; better: Goal['better'] };

function Figures({ d, stored, t, edit }: { d: Metrics; stored: Loaded<Goals | null>; t: T; edit: Edit }) {
  // the agency's goals as they are live, every one of them, also those of figures not listed here
  const live: Goals = stored.state === 'ok' ? stored.data ?? {} : {};
  const goals = (edit.draft[GOALS] as Goals | undefined) ?? live;
  // what is typed, and the choice of higher or lower, by figure: kept even while it is not yet a goal
  const [typed, setTyped] = useState<Record<string, Typed>>({});
  // the goals cannot be edited without the setting's own value: the whole map would replace goals not seen here
  const disabled = !edit.connected || stored.state !== 'ok';
  const put = (next: Goals) => edit.set(GOALS, same(next, live) ? undefined : next);
  /** This figure's goal in the map: `g`, or back to its live goal (out of the map when it has none). */
  const putOne = (id: string, g: Goal | undefined) => {
    const { [id]: _was, ...rest } = goals;
    const back = g ?? live[id];
    put(back ? { ...rest, [id]: back } : rest);
  };
  const change = (id: string, next: Typed) => {
    setTyped((x) => ({ ...x, [id]: next }));
    const v = num(next.value);
    const w = next.warn.trim() === '' ? null : num(next.warn);
    // not a number: this figure keeps its live goal, never the last number typed
    if (v === undefined || w === undefined) return putOne(id, undefined);
    const g: Goal = { value: v, warn: w, better: next.better };
    putOne(id, refusal(g) ? undefined : g);
  };
  const back = (id: string) => {
    setTyped(({ [id]: _, ...x }) => x);
    const { [id]: _gone, ...rest } = goals;
    put(rest);
  };
  return (
    <div className="figures">
      {disabled && (
        <p className="card note" role="note" data-state="read-only">
          {!edit.connected ? t('settings.read_only', { endpoint: DRAFT_ENDPOINT }) : stored.state === 'loading' ? t('figures.goals_loading') : t('figures.goals_unread')}
        </p>
      )}
      <p className="muted">{t('figures.intro')}</p>
      {d.items.length === 0 && <p className="muted" data-figures="none">{t('figures.none')}</p>}
      {d.items.map((m) => {
        // one of the agency's own figures keeps its goal in the figure itself (`metrics.own`), never in `metrics.goals`
        if (m.own)
          return (
            <section key={m.id} className="card figure" aria-label={m.label} data-figure={m.id}>
              <p>
                <b>{m.label}</b>
                {m.unit && <span className="muted"> · {m.unit}</span>}
                <span className="tag">{t('figures.own_measure')}</span>
              </p>
              <p className="muted" data-source={m.goal ? 'own' : 'none'}>
                {m.goal ? t(m.goal.better === 'more' ? 'figures.own_goal.more' : 'figures.own_goal.less', { value: m.goal.value }) : t('figures.source.none')}
              </p>
              <p className="muted">{t('figures.own_goal_where')}</p>
            </section>
          );
        // while the saved goals are not read, the figures answer still says which goal is the agency's
        const mine = goals[m.id] ?? (stored.state !== 'ok' && m.goal_own ? m.goal ?? undefined : undefined);
        const pack = m.goal_own ? undefined : m.goal ?? undefined;
        const g = mine ?? pack;
        const box: Typed = typed[m.id] ?? { value: g ? String(g.value) : '', warn: g?.warn != null ? String(g.warn) : '', better: g?.better ?? 'more' };
        const v = num(box.value);
        const w = box.warn.trim() === '' ? null : num(box.warn);
        const bad = typed[m.id] && (v === undefined || w === undefined);
        const refused = typed[m.id] && !bad ? refusal({ value: v!, warn: w, better: box.better }) : null;
        const drafted = GOALS in edit.draft && !sameGoal(mine, live[m.id]);
        return (
          <section key={m.id} className="card figure" aria-label={m.label} data-figure={m.id}>
            <p>
              <b>{m.label}</b>
              {m.unit && <span className="muted"> · {m.unit}</span>}
              {drafted && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
            </p>
            <p className="muted" data-source={mine ? 'agency' : pack ? 'pack' : 'none'}>
              {t(mine ? 'figures.source.agency' : pack ? 'figures.source.pack' : 'figures.source.none')}
            </p>
            <div className="fields">
              <label>
                {t('figures.goal')}
                <input inputMode="decimal" value={box.value} disabled={disabled} aria-invalid={bad || !!refused || undefined} onChange={(e) => change(m.id, { ...box, value: e.target.value })} />
              </label>
              <label>
                {t('figures.warn')}
                <input inputMode="decimal" value={box.warn} disabled={disabled} aria-invalid={refused === 'side' || undefined} onChange={(e) => change(m.id, { ...box, warn: e.target.value })} />
              </label>
              <label>
                {t('figures.better')}
                <select value={box.better} disabled={disabled} onChange={(e) => change(m.id, { ...box, better: e.target.value as Goal['better'] })}>
                  <option value="more">{t('figures.better.more')}</option>
                  <option value="less">{t('figures.better.less')}</option>
                </select>
              </label>
              {mine && (
                <button type="button" disabled={disabled} onClick={() => back(m.id)}>
                  {t(pack ? 'figures.back_to_pack' : 'figures.remove')}
                </button>
              )}
            </div>
            {bad && <p className="error" role="alert">{t('figures.not_a_number')}</p>}
            {refused && <p className="error" role="alert">{t(refused === 'range' ? 'figures.refused.range' : box.better === 'more' ? 'figures.refused.side_more' : 'figures.refused.side_less')}</p>}
          </section>
        );
      })}
    </div>
  );
}
