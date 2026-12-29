import { type ReactNode, useMemo, useState } from 'react';
import type { T } from '../i18n';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import { agencyHash } from '../routes';
import { show } from '../value';
import { FIXTURES, type Loaded } from '../source';
import { brandOf, drawnPack, failingSchemes, PALETTE_KEY, type Palette, type ThemeConfig } from '../theme-model';
import type { MessagesConfig } from './messages';
import { changedTexts, draftedTexts, ownTexts, TEXTS_KEY, type OwnTexts } from './messages';
import type { ModulesConfig } from './modules';
import { inheritedValue, type Explain } from './settings';
import { failed, refused, Resourced, SupportName } from './state';
import { draftOverlay, schemeLabel } from './theme';
import { ScreenCard, screenWhy, type ScreenDraft } from './publish-screens';

export type { Versions } from '../versions';
import type { Versions } from '../versions';
type Refusal = { state: 'error'; message: string; status?: number; code?: string };
type Done = { version: number; lost?: Refusal } | Refusal;
type Edit = {
  connected: boolean;
  server: { state: string; message?: string; status?: number };
  refusal?: { message: string; status?: number; code?: string } | null;
  draft: Draft;
  set: (key: string, value: unknown) => void;
  out: readonly string[];
  setOut: (keys: readonly string[]) => void;
  publish: (reason: string, keep: readonly string[]) => Promise<Done | null>;
  restore: (version: number, reason: string) => Promise<Done | null>;
  busy?: boolean;
};
export type Sources = { settings: Loaded<Explain>; theme: Loaded<ThemeConfig>; modules: Loaded<ModulesConfig>; messages: Loaded<MessagesConfig> };

const ok = <D,>(v: Loaded<D>): D | null => (v.state === 'ok' ? v.data : null);
// an empty list reads '—' here, as before; anything else as on Settings (a map counted, never "[object Object]")
const inWords = (t: T, v: unknown) => (Array.isArray(v) && !v.length ? '—' : show(t, v));
const LIST_KEYS = ['modules.enabled', 'automations.paused', 'automations.shadow'] as const;

/** One draft entry as a diff row: what it changes, its live value and the value after publish. */
type Row = { key: string; label: string; detail: string; now: string; after: string; link?: string; big?: boolean };

function rows(draft: Draft, s: Sources, t: T, tenant: string): Row[] {
  const explain = ok(s.settings);
  const theme = ok(s.theme);
  const modules = ok(s.modules);
  const messages = ok(s.messages);
  return Object.entries(draft).map(([key, value]): Row => {
    if (key === PALETTE_KEY) {
      // the agency's colours read as its main and second colour, the shades they make under Details on the Theme page
      const said = (p: Palette) => {
        if (!theme) return inWords(t, p);
        const b = brandOf(theme.pack, p);
        return t('publish.theme_colours', { color: b.color ?? '—', second: b.second ?? '—' });
      };
      const pack = said({});
      return { key, label: t('publish.row.theme'), detail: key, now: theme ? said(theme.overlay) : inWords(t, undefined), after: value === null ? t('publish.pack_value', { value: pack }) : said(value as Palette), link: agencyHash(tenant, 'theme') };
    }
    const setting = explain?.items.find((x) => x.key === TEXTS_KEY);
    if (key === TEXTS_KEY && (setting || messages)) {
      // one setting holds every text: one row, naming each text it changes. Now is the setting's value when the
      // settings are read, else the agency's texts the messages answer marks; after is the draft, a reset is none
      const live = (setting ? setting.value ?? {} : ownTexts(messages!)) as OwnTexts;
      const after = draftedTexts(draft, live);
      const name = (tpl: string) => messages?.templates.find((x) => x.key === tpl)?.label ?? tpl;
      const named = changedTexts(live, after).map(([tpl, , channel, locale]) => `${name(tpl)} · ${channel.toUpperCase()} · ${locale.toUpperCase()}`);
      return { key, label: t('publish.row.messages'), detail: [...new Set(named)].join(', '), now: inWords(t, live), after: inWords(t, after), link: agencyHash(tenant, 'messages') };
    }
    if ((LIST_KEYS as readonly string[]).includes(key) && modules) {
      const now = key === 'modules.enabled' ? modules.enabled.tenant ?? modules.enabled.pack : key === 'automations.paused' ? modules.paused.tenant : modules.shadow.tenant;
      // a module turned off takes its pages away from all staff: a big change
      const off = key === 'modules.enabled' && Array.isArray(now) && Array.isArray(value) && now.some((m) => !value.includes(m));
      // module and automation ids read as their names (an id the list does not know stays as it is)
      const names = key === 'modules.enabled' ? modules.modules : modules.automations;
      const named = (v: unknown) => (Array.isArray(v) ? v.map((id) => names.find((x) => x.id === id)?.label ?? id) : v);
      return { key, label: t(`publish.row.${key === 'modules.enabled' ? 'modules' : key === 'automations.paused' ? 'paused' : 'shadow'}`), detail: key, now: inWords(t, named(now)), after: inWords(t, named(value)), link: agencyHash(tenant, 'modules'), big: off };
    }
    const e = explain?.items.find((x) => x.key === key);
    const inherited = e ? inheritedValue(e) : undefined;
    return {
      key,
      label: e?.label ?? key,
      detail: key,
      // the effective value: a stored tenant value above the ceiling counts as the ceiling
      now: inWords(t, e ? e.value : undefined),
      after: value === null ? t('publish.inherited_value', { value: inWords(t, inherited) }) : inWords(t, value),
      link: agencyHash(tenant, 'settings'),
      big: e?.risk === 'high',
    };
  });
}

type Check = { id: string; ok: boolean; text: string };

/** Which check a draft key needs: a theme token, a message wording, a module list, or a setting. */
const isSetting = (k: string) => k !== PALETTE_KEY && k !== TEXTS_KEY && !(LIST_KEYS as readonly string[]).includes(k);

/**
 * The checks publish runs, computed here the same way (the server runs them again and has the last word). A check
 * whose source has not loaded (loading, refused, not connected) does not pass while the draft holds a key it covers:
 * the page never says "ready" for a change it could not check.
 */
function checks(draft: Draft, s: Sources, t: T): Check[] {
  const explain = ok(s.settings);
  const theme = ok(s.theme);
  const messages = ok(s.messages);
  const keys = Object.keys(draft);
  const out: Check[] = [];
  const unchecked = (id: string, label: string, needs: (k: string) => boolean) => {
    if (keys.some(needs)) out.push({ id, ok: false, text: t('publish.check.unchecked', { check: label }) });
  };
  if (!explain) unchecked('range', t('publish.check.range'), isSetting);
  if (!messages) unchecked('variables', t('publish.check.variables'), (k) => k === TEXTS_KEY);
  if (!theme) unchecked('contrast', t('publish.check.contrast'), (k) => k === PALETTE_KEY);
  if (explain) {
    const bad = Object.entries(draft).filter(([k, v]) => {
      const e = explain.items.find((x) => x.key === k);
      return e && typeof v === 'number' && ((e.min !== null && v < e.min) || (e.max !== null && v > e.max));
    });
    out.push({ id: 'range', ok: bad.length === 0, text: bad.length ? t('publish.check.range_bad', { keys: bad.map(([k]) => explain.items.find((x) => x.key === k)?.label ?? k).join(', ') }) : t('publish.check.range') });
  }
  if (messages) {
    // each text of the drafted map uses only its template's variables
    const own = (draft[TEXTS_KEY] ?? {}) as OwnTexts;
    const bad = Object.entries(own).flatMap(([tpl, byVariant]) => {
      const m = messages.templates.find((x) => x.key === tpl);
      return Object.values(byVariant).flatMap((byChannel) => Object.values(byChannel).flatMap((byLocale) => Object.values(byLocale)))
        .filter((v) => [...String(v).matchAll(/\{([a-z_][a-z0-9_]*)\}/gi)].some((p) => !m || !(p[1] in m.variables)));
    });
    out.push({ id: 'variables', ok: bad.length === 0, text: t(bad.length ? 'publish.check.variables_bad' : 'publish.check.variables') });
  }
  if (theme) {
    const overlay = draftOverlay(theme.overlay, draft);
    const failing = failingSchemes(drawnPack(theme.pack), overlay);
    out.push({ id: 'contrast', ok: failing.length === 0, text: failing.length ? t('publish.check.contrast_bad', { schemes: failing.map((x) => schemeLabel(t, x)).join(', ') }) : t('publish.check.contrast') });
  }
  return out;
}

/** An instant as a date and time in `zone`, the zone named after it: the way the console writes every time. */
export function zonedTime(locale: string, zone: string) {
  const date = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: zone });
  return (iso: string) => `${date.format(new Date(iso))} ${zone}`;
}

/** `children`: shown below the history, in the page (the agency's activity). `screens`: the screen document's draft,
 *  published with the same reason after the settings. */
export function PublishPage({ v, sources, t, tenant, locale, edit, screens, children }: { v: Loaded<Versions>; sources: Sources; t: T; tenant: string; locale: string; edit: Edit; screens?: ScreenDraft; children?: ReactNode }) {
  return <Resourced v={v} t={t}>{(d) => <Publish d={d} s={sources} t={t} tenant={tenant} locale={locale} edit={edit} screens={screens}>{children}</Publish>}</Resourced>;
}

function Publish({ d, s, t, tenant, locale, edit, screens, children }: { d: Versions; s: Sources; t: T; tenant: string; locale: string; edit: Edit; screens?: ScreenDraft; children?: ReactNode }) {
  // the product build publishes and restores on the server and reads the versions again; the fixtures build keeps
  // them in the page
  const [local, setHistory] = useState(d);
  const history = FIXTURES ? local : d;
  const [problem, setProblem] = useState('');
  const [reason, setReason] = useState('');
  const [when, setWhen] = useState<'now' | 'later'>('now');
  const [at, setAt] = useState('');
  const [done, setDone] = useState<{ version: number; previous: number; scheduled?: string; zone?: string } | null>(null);
  // the screen draft goes with this publish unless left out; it has no schedule: a scheduled publish leaves it out
  const [screensOut, setScreensOut] = useState(false);
  const [screensDone, setScreensDone] = useState<{ slow: string[] } | null>(null);
  // a screen publish on its way: the button waits for it (edit.busy covers the settings only)
  const [sending, setSending] = useState(false);
  const taking = !!screens && screens.got.state === 'ok' && screens.changes > 0 && !screensOut && when === 'now';
  // changes left out of this publish stay in the draft, kept for later; only the rest is checked and published
  const { out, setOut } = edit;
  const left = out.filter((k) => k in edit.draft);
  const included = useMemo<Draft>(() => Object.fromEntries(Object.entries(edit.draft).filter(([k]) => !out.includes(k))), [edit.draft, out]);
  const diff = useMemo(() => rows(included, s, t, tenant), [included, s, t, tenant]);
  const results = useMemo(() => checks(included, s, t), [included, s, t]);
  // a schedule is the tenant's wall time: the zone it will have once this publishes (the drafted one, the inherited
  // one after a drafted reset, else the live one); unknown while settings have not loaded, and then no schedule
  const zone = tenantZone(included, ok(s.settings));
  const shownZone = zone ?? 'UTC';
  const when_ = zonedTime(locale, shownZone);
  // a scheduled time reads in the zone it was scheduled in (the draft that held a new zone is gone once published),
  // with its offset: a wall time a clock change repeats reads the same twice without it
  const at_ = (iso: string, z = shownZone) => {
    const wall = zonedTime(locale, z)(iso);
    const offset = /[+-]\d\d:\d\d$/.exec(iso)?.[0];
    return offset ? `${wall} (UTC${offset})` : wall;
  };
  const scheduled = when === 'later' && at && zone ? withOffset(at, zone) : null;
  const atProblem = when !== 'later' ? null : !zone ? t('publish.zone_unknown') : at && !scheduled ? t('publish.no_such_time', { zone }) : null;
  const blocked = (!diff.length && !taking) || results.some((c) => !c.ok) || !reason.trim() || (when === 'later' && !scheduled) || (diff.length > 0 && !edit.connected);
  const next = Math.max(history.current, ...history.items.map((h) => h.version)) + 1;
  const add = (reasonText: string, changes: number, scheduled?: string) => {
    const z = scheduled ? (zone ?? undefined) : undefined;
    setHistory((h) => ({ live: scheduled ? h.live : next, current: next, items: [{ version: next, by: t('publish.you'), at: new Date().toISOString(), reason: reasonText, changes, scheduled, zone: z }, ...h.items] }));
    setDone({ version: next, previous: history.live, scheduled, zone: z });
  };
  // null: one is already running for this agency, and it will say how it went
  const after = (r: Done | null) => {
    if (!r) return false;
    if ('version' in r) {
      setDone({ version: r.version, previous: history.live });
      // live, but the changes left out could not be put back as the next draft: said, not hidden
      setProblem(r.lost ? t('publish.lost', { why: refused(r.lost, t) }) : '');
      return true;
    }
    setProblem(t('publish.failed', { why: refused(r, t) }));
    return false;
  };
  const publish = async () => {
    if (sending) return;
    setScreensDone(null);
    setProblem('');
    if (!diff.length) setDone(null);
    else if (FIXTURES) {
      add(reason.trim(), diff.length, when === 'later' ? scheduled ?? undefined : undefined);
      for (const r of diff) edit.set(r.key, undefined);
    } else if (!after(await edit.publish(reason.trim(), left))) return;
    if (taking) {
      // after the settings: a refused screen draft leaves the settings live, said, and the reason kept to try again
      setSending(true);
      const r = await screens.publish(reason.trim()).finally(() => setSending(false));
      if (!('slow' in r)) return setProblem(t(diff.length ? 'publish.screens_failed_after' : 'publish.screens_failed', { why: screenWhy(r, t) }));
      setScreensDone(r);
    }
    setReason('');
    // what was left out is now the next draft
    setOut([]);
  };
  const restore = async (version: number) => {
    if (FIXTURES) add(t('publish.restore_reason', { version }), 0);
    else after(await edit.restore(version, t('publish.restore_reason', { version })));
  };
  return (
    <div className="publish">
      {(done || screensDone) && (
        <div className="banner" role="status">
          <span>
            {done && (done.scheduled ? t('publish.scheduled_banner', { version: done.version, at: at_(done.scheduled, done.zone) }) : t('publish.live_banner', { version: done.version }))}
            {screensDone && ` ${t(done ? 'publish.screens_live_too' : 'publish.screens_live')}`}
            {screensDone?.slow.length ? ` ${t('publish.screens_slow', { places: screensDone.slow.join(', ') })}` : ''}
          </span>
          {done && !done.scheduled && (
            <button type="button" className="link" disabled={edit.busy} onClick={() => restore(done.previous)}>
              {t('publish.restore', { version: done.previous })}
            </button>
          )}
        </div>
      )}
      {edit.server.state === 'absent' && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: DRAFT_ENDPOINT })}
        </p>
      )}
      {(edit.refusal ?? (edit.server.state === 'error' ? edit.server : null)) && (
        <p className="card note" role="note" data-state="read-only">
          {t('draft.cannot_save', { why: refused((edit.refusal ?? edit.server) as { message: string; status?: number; code?: string }, t) })}
        </p>
      )}
      {problem && (
        <p className="card error" role="alert" data-state="publish-failed">
          {problem}
        </p>
      )}
      <div className="publish-body">
        <section className="publish-main">
          <div className="card table-box">
            <div className="box-head">
              <h2>{t('publish.draft', { n: diff.length })}</h2>
              {diff.length > 0 && (
                <button type="button" className="link danger" onClick={() => diff.forEach((r) => edit.set(r.key, undefined))}>
                  {t('publish.discard')}
                </button>
              )}
            </div>
            {diff.length ? (
              <table>
                <thead>
                  <tr>
                    <th scope="col">{t('publish.col.change')}</th>
                    <th scope="col">{t('publish.col.now')}</th>
                    <th scope="col">{t('publish.col.after')}</th>
                    <th scope="col">{t('publish.col.by')}</th>
                    <th scope="col"><span className="sr-only">{t('publish.leave_out')}</span></th>
                  </tr>
                </thead>
                <tbody>
                  {diff.map((r) => (
                    <tr key={r.key} data-key={r.key} className={r.big ? 'big' : undefined}>
                      <th scope="row">
                        {r.big && <span className="tag big">{t('publish.big')}</span>}
                        {r.link ? <a href={r.link}>{r.label}</a> : r.label}
                        <SupportName name={r.detail} t={t} />
                      </th>
                      <td className="val">{r.now}</td>
                      <td className="val"><b>{r.after}</b></td>
                      <td>{t('publish.you')}</td>
                      <td>
                        <button type="button" className="link" onClick={() => setOut([...out, r.key])} aria-label={t('publish.leave_out_one', { label: r.label })}>
                          {t('publish.leave_out')}
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="empty">{t('publish.empty')}</p>
            )}
            {left.length > 0 && (
              <p className="left-out" role="status">
                {left.length === 1 ? t('publish.left_out.one') : t('publish.left_out.many', { n: left.length })}{' '}
                <button type="button" className="link" onClick={() => setOut([])}>
                  {t('publish.put_back')}
                </button>
              </p>
            )}
          </div>
          {screens && <ScreenCard s={screens} t={t} tenant={tenant} out={screensOut} setOut={setScreensOut} later={when === 'later'} />}
          <div className="card checklist">
            <h2>{t('publish.checks')}</h2>
            <ul>
              {results.map((c) => (
                <li key={c.id} data-check={c.id} data-ok={c.ok}>
                  <span aria-hidden="true">{c.ok ? '✓' : '✗'}</span>
                  {c.text}
                </li>
              ))}
            </ul>
          </div>
        </section>
        <section className="card publish-side">
          <h2>{t('publish.title')}</h2>
          <label className="field">
            {t('publish.reason')}
            <textarea value={reason} onChange={(e) => setReason(e.target.value)} required />
          </label>
          <fieldset className="when">
            <legend>{t('publish.when')}</legend>
            <label>
              <input type="radio" name="when" checked={when === 'now'} onChange={() => setWhen('now')} />
              {t('publish.now')}
            </label>
            <label>
              <input type="radio" name="when" checked={when === 'later'} disabled={!FIXTURES} onChange={() => setWhen('later')} />
              {t('publish.later')}
            </label>
            {!FIXTURES && <span className="muted">{t('publish.later_not_connected')}</span>}
            {when === 'later' && <input type="datetime-local" aria-label={t('publish.at', { zone: zone ?? '…' })} value={at} disabled={!zone} onChange={(e) => setAt(e.target.value)} />}
            {atProblem && (
              <span className="error" role="alert">
                {atProblem}
              </span>
            )}
          </fieldset>
          <button type="button" className="btn primary big" disabled={blocked || edit.busy || sending} onClick={publish}>
            {diff.length || !taking ? t('publish.action', { version: next }) : t('publish.action_screens')}
          </button>
        </section>
      </div>
      <section className="card history">
        <h2>{t('publish.history')}</h2>
        <ul>
          {history.items.map((h) => (
            <li key={h.version} data-version={h.version}>
              <span className="who">
                <b>{t('publish.version', { version: h.version })}</b>
                <span className="range">
                  {h.by ? `${h.by} · ` : ''}
                  {when_(h.at)}
                </span>
              </span>
              <span className="what" data-typed>{t(h.changes === 0 ? 'publish.summary_none' : new Intl.PluralRules(locale).select(h.changes) === 'one' ? 'publish.summary_one' : 'publish.summary', { n: h.changes, reason: h.reason })}</span>
              {h.byId && <SupportName name={h.byId} t={t} />}
              {h.scheduled ? (
                <span className="chip" data-at={h.scheduled}>{t('publish.scheduled', { at: at_(h.scheduled, h.zone) })}</span>
              ) : h.version === history.live ? (
                <span className="chip status-live">{t('publish.live')}</span>
              ) : (
                <button type="button" className="link" disabled={!edit.connected || edit.busy} onClick={() => restore(h.version)}>
                  {t('publish.restore', { version: h.version })}
                </button>
              )}
            </li>
          ))}
        </ul>
      </section>
      {children}
    </div>
  );
}

/** The tenant's time zone once the draft publishes, or null while it cannot be known (settings not loaded). */
function tenantZone(draft: Draft, explain: Explain | null): string | null {
  const item = explain?.items.find((x) => x.key === 'tenant.time_zone');
  const drafted = draft['tenant.time_zone'];
  if (typeof drafted === 'string') return drafted;
  if (!item) return null;
  return String(drafted === null ? inheritedValue(item) : item.value);
}

/** A wall-clock time in `zone` (`2026-12-21T22:00`) as an instant with that zone's offset then
 *  (`2026-12-21T22:00:00+01:00`), so a schedule means the same moment to the server. Null for a wall time the zone
 *  skips (the hour a clock change jumps over): it names no moment. A wall time the zone has twice (the hour a clock
 *  change repeats) is its first occurrence, in every zone. */
export function withOffset(local: string, zone: string): string | null {
  const wall = Date.parse(`${local}:00Z`);
  const offsetAt = (instant: number) => {
    const p = Object.fromEntries(
      new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit' })
        .formatToParts(instant)
        .map((x) => [x.type, x.value]),
    );
    return Date.UTC(+p.year, +p.month - 1, +p.day, +p.hour, +p.minute, +p.second) - instant;
  };
  // the zone's offsets a day either side; an offset fits when the instant it gives reads back as this wall time
  const DAY = 86_400_000;
  const fits = [offsetAt(wall - DAY), offsetAt(wall + DAY)].filter((o) => offsetAt(wall - o) === o);
  // none fits: a skipped wall time; two: a repeated one, whose first occurrence has the larger offset
  if (!fits.length) return null;
  const offset = Math.max(...fits);
  const m = Math.round(offset / 60000);
  const hh = String(Math.floor(Math.abs(m) / 60)).padStart(2, '0');
  const mm = String(Math.abs(m) % 60).padStart(2, '0');
  return `${local}:00${m < 0 ? '-' : '+'}${hh}:${mm}`;
}
