import { useMemo, useState } from 'react';
import type { T } from '../i18n';
import type { Draft } from '../draft';
import { hashFor } from '../routes';
import type { Loaded } from '../source';
import { failingSchemes, type ThemeConfig } from '../theme-model';
import type { MessagesConfig } from './messages';
import { MESSAGE_DRAFT } from './messages';
import type { ModulesConfig } from './modules';
import { inheritedValue, type Explain } from './settings';
import { Resourced } from './state';
import { draftOverlay, THEME_DRAFT } from './theme';

/** `GET /v1/config/versions` (fixtures/README.md). */
export type Versions = { live: number; items: { version: number; by: string; at: string; reason: string; changes: number; scheduled?: string }[] };
type Edit = { connected: boolean; draft: Draft; set: (key: string, value: unknown) => void };
export type Sources = { settings: Loaded<Explain>; theme: Loaded<ThemeConfig>; modules: Loaded<ModulesConfig>; messages: Loaded<MessagesConfig> };

const ok = <D,>(v: Loaded<D>): D | null => (v.state === 'ok' ? v.data : null);
const show = (v: unknown) => (Array.isArray(v) ? v.join(', ') || '—' : v === null || v === undefined ? '—' : String(v));
const LIST_KEYS = ['modules.enabled', 'automations.paused', 'automations.shadow'] as const;

/** One draft entry as a diff row: what it changes, its live value and the value after publish. */
type Row = { key: string; label: string; detail: string; now: string; after: string; link?: string };

function rows(draft: Draft, s: Sources, t: T, tenant: string): Row[] {
  const explain = ok(s.settings);
  const theme = ok(s.theme);
  const modules = ok(s.modules);
  const messages = ok(s.messages);
  return Object.entries(draft).map(([key, value]): Row => {
    if (key.startsWith(THEME_DRAFT)) {
      const ref = key.slice(THEME_DRAFT.length);
      const pack = theme?.pack.set?.[ref];
      const now = theme?.overlay.set?.[ref] ?? pack;
      return { key, label: t('publish.row.theme'), detail: ref, now: show(now), after: value === null ? t('publish.pack_value', { value: show(pack) }) : show(value), link: hashFor({ group: 'tenant', tenant, page: 'theme' }) };
    }
    if (key.startsWith(MESSAGE_DRAFT)) {
      const [tpl, channel, locale] = key.slice(MESSAGE_DRAFT.length).split(':');
      const m = messages?.templates.find((x) => x.key === tpl);
      const live = m?.texts[channel]?.[locale];
      return {
        key,
        label: `${m?.label ?? tpl} · ${channel.toUpperCase()} · ${locale.toUpperCase()}`,
        detail: tpl,
        now: live?.tenant ? t('publish.tenant_wording') : t('publish.pack_wording'),
        after: value === null ? t('publish.pack_wording') : t('publish.new_wording'),
        link: hashFor({ group: 'tenant', tenant, page: 'messages' }),
      };
    }
    if ((LIST_KEYS as readonly string[]).includes(key) && modules) {
      const now = key === 'modules.enabled' ? modules.enabled.tenant ?? modules.enabled.pack : key === 'automations.paused' ? modules.paused.tenant : modules.shadow.tenant;
      return { key, label: t(`publish.row.${key === 'modules.enabled' ? 'modules' : key === 'automations.paused' ? 'paused' : 'shadow'}`), detail: key, now: show(now), after: show(value), link: hashFor({ group: 'tenant', tenant, page: 'modules' }) };
    }
    const e = explain?.items.find((x) => x.key === key);
    const inherited = e ? inheritedValue(e) : undefined;
    return {
      key,
      label: e?.label ?? key,
      detail: key,
      // the effective value: a stored tenant value above the ceiling counts as the ceiling
      now: show(e ? e.value : undefined),
      after: value === null ? t('publish.inherited_value', { value: show(inherited) }) : show(value),
      link: hashFor({ group: 'tenant', tenant, page: 'settings' }),
    };
  });
}

type Check = { id: string; ok: boolean; text: string };

/** The checks publish runs, computed here the same way (the server runs them again and has the last word). */
function checks(draft: Draft, s: Sources, t: T): Check[] {
  const explain = ok(s.settings);
  const theme = ok(s.theme);
  const messages = ok(s.messages);
  const out: Check[] = [];
  if (explain) {
    const bad = Object.entries(draft).filter(([k, v]) => {
      const e = explain.items.find((x) => x.key === k);
      return e && typeof v === 'number' && ((e.min !== null && v < e.min) || (e.max !== null && v > e.max));
    });
    out.push({ id: 'range', ok: bad.length === 0, text: bad.length ? t('publish.check.range_bad', { keys: bad.map(([k]) => k).join(', ') }) : t('publish.check.range') });
  }
  if (messages) {
    const bad = Object.entries(draft).filter(([k, v]) => {
      if (!k.startsWith(MESSAGE_DRAFT) || typeof v !== 'string') return false;
      const m = messages.templates.find((x) => x.key === k.slice(MESSAGE_DRAFT.length).split(':')[0]);
      return [...v.matchAll(/\{([a-z_][a-z0-9_]*)\}/gi)].some((p) => !m || !(p[1] in m.variables));
    });
    out.push({ id: 'variables', ok: bad.length === 0, text: t(bad.length ? 'publish.check.variables_bad' : 'publish.check.variables') });
  }
  if (theme) {
    const overlay = draftOverlay(theme.overlay, draft);
    const failing = failingSchemes(theme.pack, overlay);
    out.push({ id: 'contrast', ok: failing.length === 0, text: failing.length ? t('publish.check.contrast_bad', { schemes: failing.join(', ') }) : t('publish.check.contrast') });
  }
  return out;
}

export function PublishPage({ v, sources, t, tenant, locale, edit }: { v: Loaded<Versions>; sources: Sources; t: T; tenant: string; locale: string; edit: Edit }) {
  return <Resourced v={v} t={t}>{(d) => <Publish d={d} s={sources} t={t} tenant={tenant} locale={locale} edit={edit} />}</Resourced>;
}

function Publish({ d, s, t, tenant, locale, edit }: { d: Versions; s: Sources; t: T; tenant: string; locale: string; edit: Edit }) {
  // the fixtures build keeps publishes and restores in the page (the endpoint is not on main yet)
  const [history, setHistory] = useState(d);
  const [reason, setReason] = useState('');
  const [when, setWhen] = useState<'now' | 'later'>('now');
  const [at, setAt] = useState('');
  const [done, setDone] = useState<{ version: number; previous: number; scheduled?: string } | null>(null);
  const diff = useMemo(() => rows(edit.draft, s, t, tenant), [edit.draft, s, t, tenant]);
  const results = useMemo(() => checks(edit.draft, s, t), [edit.draft, s, t]);
  const date = new Intl.DateTimeFormat(locale, { dateStyle: 'medium', timeStyle: 'short', timeZone: 'UTC' });
  const blocked = !diff.length || results.some((c) => !c.ok) || !reason.trim() || (when === 'later' && !at) || !edit.connected;
  const next = Math.max(...history.items.map((h) => h.version)) + 1;
  const add = (reasonText: string, changes: number, scheduled?: string) => {
    setHistory((h) => ({ live: scheduled ? h.live : next, items: [{ version: next, by: t('publish.you'), at: new Date().toISOString(), reason: reasonText, changes, scheduled }, ...h.items] }));
    setDone({ version: next, previous: history.live, scheduled });
  };
  const publish = () => {
    add(reason.trim(), diff.length, when === 'later' ? at : undefined);
    for (const r of diff) edit.set(r.key, undefined);
    setReason('');
  };
  const restore = (version: number) => add(t('publish.restore_reason', { version }), 0);
  return (
    <div className="publish">
      {done && (
        <div className="banner" role="status">
          <span>{done.scheduled ? t('publish.scheduled_banner', { version: done.version, at: done.scheduled }) : t('publish.live_banner', { version: done.version })}</span>
          {!done.scheduled && (
            <button type="button" className="link" onClick={() => restore(done.previous)}>
              {t('publish.restore', { version: done.previous })}
            </button>
          )}
        </div>
      )}
      {!edit.connected && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: 'GET /v1/config/draft' })}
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
                    <th scope="col"><span className="sr-only">{t('publish.drop')}</span></th>
                  </tr>
                </thead>
                <tbody>
                  {diff.map((r) => (
                    <tr key={r.key} data-key={r.key}>
                      <th scope="row">
                        {r.link ? <a href={r.link}>{r.label}</a> : r.label}
                        <br />
                        <code className="key">{r.detail}</code>
                      </th>
                      <td className="val">{r.now}</td>
                      <td className="val"><b>{r.after}</b></td>
                      <td>{t('publish.you')}</td>
                      <td>
                        <button type="button" className="link" onClick={() => edit.set(r.key, undefined)} aria-label={t('publish.drop_one', { label: r.label })}>
                          {t('publish.drop')}
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <p className="empty">{t('publish.empty')}</p>
            )}
          </div>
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
              <input type="radio" name="when" checked={when === 'later'} onChange={() => setWhen('later')} />
              {t('publish.later')}
            </label>
            {when === 'later' && <input type="datetime-local" aria-label={t('publish.at')} value={at} onChange={(e) => setAt(e.target.value)} />}
          </fieldset>
          <button type="button" className="btn primary big" disabled={blocked} onClick={publish}>
            {t('publish.action', { version: next })}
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
                  {h.by} · {date.format(new Date(h.at))}
                </span>
              </span>
              <span className="what">{t('publish.summary', { n: h.changes, reason: h.reason })}</span>
              {h.scheduled ? (
                <span className="chip">{t('publish.scheduled', { at: h.scheduled })}</span>
              ) : h.version === history.live ? (
                <span className="chip status-live">{t('publish.live')}</span>
              ) : (
                <button type="button" className="link" disabled={!edit.connected} onClick={() => restore(h.version)}>
                  {t('publish.restore', { version: h.version })}
                </button>
              )}
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
