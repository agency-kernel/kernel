import { useEffect, useRef, useState } from 'react';
import type { Key, T } from '../i18n';
import { FIXTURES } from '../source';
import { refused } from './state';
import { PopupPreview } from './popup-preview';

/** Names by their plain labels; null where the server gives none. */
type Named = Record<string, string | null>;

/**
 * The agency's own popups (ADR 036 decision 8): one `popups/1` document, as a draft and live, with its texts in it.
 * GET /v1/popups, PUT /v1/popups/draft, POST /v1/popups/publish (crates/server/src/popups.rs). The server checks every
 * rule again at publish; the page only keeps a person from writing what it would refuse.
 */
export type Action = { route?: string; acknowledge?: boolean; close?: boolean; label?: string };
export type Popup = {
  id: string;
  as: Shape;
  blocking?: boolean;
  /** 0 to 100, higher first; the server reads 50 when it is not set (crates/manifest/src/popups.rs `priority`). */
  priority?: number;
  on: unknown[];
  for: { audience?: string | string[] }[];
  show: Show;
  from?: string;
  until?: string;
  title: string;
  text?: string;
  actions?: Action[];
  [more: string]: unknown;
};
export type Doc = { format: 'popups/1'; popups?: Popup[]; texts?: Record<string, Record<string, string>>; off?: string[]; [more: string]: unknown };
export type Docs = { version: number; draft: Doc; live: Doc; pack: { id: string; title: string | null; locked: boolean }[] };
type Shape = 'dialog' | 'sheet' | 'banner' | 'screen';
type Show = 'once' | 'every_time' | 'daily' | 'until_done';
type Answer = { state: 'ok'; data: Docs } | { state: 'error'; message: string; status?: number; code?: string };

const SHAPES: Shape[] = ['dialog', 'sheet', 'banner', 'screen'];
const SHOWS: Show[] = ['once', 'daily', 'until_done', 'every_time'];
// which comes first when several are due, in three plain steps; 50, the server's own, is written as nothing
const PRIORITIES = [{ n: 80, key: 'popups.priority.first' }, { n: 50, key: 'popups.priority.usual' }, { n: 20, key: 'popups.priority.last' }] as const;
// the pack's languages; an agency may write in one only (the reader's, then English, then any)
const LANGS = ['en', 'fr'];
const SIGN_IN = 'sign_in';
const draftKey = (tenant: string) => `console.popups.draft.${tenant}`;

/** Saves the draft at `version`, or publishes it; the fixtures build keeps the draft in the tab. */
async function send(token: string | undefined, tenant: string, d: Docs, body: { draft: Doc } | { reason: string }): Promise<Answer> {
  const draft = 'draft' in body;
  if (FIXTURES) {
    if (draft) sessionStorage.setItem(draftKey(tenant), JSON.stringify(body.draft));
    return { state: 'ok', data: draft ? { ...d, draft: body.draft, version: d.version + 1 } : { ...d, live: d.draft, version: d.version + 1 } };
  }
  try {
    const r = await fetch(draft ? '/v1/popups/draft' : '/v1/popups/publish', {
      method: draft ? 'PUT' : 'POST',
      headers: { 'content-type': 'application/json', ...(token ? { authorization: `Bearer ${token}` } : {}), ...(tenant ? { 'x-tenant': tenant } : {}) },
      body: JSON.stringify({ version: d.version, ...body }),
    });
    const j = await r.json().catch(() => null);
    if (!r.ok) return { state: 'error', message: `${r.status}`, status: r.status, code: (j as { code?: string } | null)?.code };
    return { state: 'ok', data: j as Docs };
  } catch (e) {
    return { state: 'error', message: e instanceof Error ? e.message : String(e) };
  }
}

/** The documents as the server holds them now (after someone else saved meanwhile). */
async function reread(token: string | undefined, tenant: string): Promise<Docs | null> {
  try {
    const r = await fetch('/v1/popups', { headers: { ...(token ? { authorization: `Bearer ${token}` } : {}), ...(tenant ? { 'x-tenant': tenant } : {}) } });
    return r.ok ? ((await r.json()) as Docs) : null;
  } catch {
    return null;
  }
}

/** The fixtures build's draft, saved in this tab. */
const withSaved = (d: Docs, tenant: string): Docs => {
  const saved = FIXTURES ? sessionStorage.getItem(draftKey(tenant)) : null;
  return saved ? { ...d, draft: JSON.parse(saved) as Doc } : d;
};

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
/** Who sees it is a list of roles and nothing more: a platform, units, people or a condition (`when`) the page does not
 *  edit yet. */
const byRolesOnly = (p: Popup) => !p.when && !p.units && !p.people && p.for.every((f) => Object.keys(f).every((k) => k === 'audience'));
const rolesOf = (p: Popup) => [...new Set(p.for.flatMap((f) => (Array.isArray(f.audience) ? f.audience : f.audience ? [f.audience] : [])))];
/** A popup's id is never used again: who closed or answered a popup is kept by its id (ADR 036), so a new popup under
 *  a removed one's id would stay hidden from them. */
const freeId = () => `popup_${[...crypto.getRandomValues(new Uint8Array(5))].map((b) => b.toString(16).padStart(2, '0')).join('')}`;
/** The text keys a popup names: its title, its text and its buttons' words. */
const keysOf = (x: Popup) => [x.title, x.text, ...(x.actions ?? []).map((a) => a.label)].filter((k): k is string => !!k);

export function PopupsPage({ docs: answered, roles, t, locale, token, tenant }: { docs: Docs; roles: { names: string[]; labels: Named }; t: T; locale: string; token?: string; tenant: string }) {
  const [d, setD] = useState(() => withSaved(answered, tenant));
  const [w, setW] = useState<Doc>(d.draft);
  const [open, setOpen] = useState<string | null>(d.draft.popups?.[0]?.id ?? null);
  const [reason, setReason] = useState('');
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  // another agency: start again from what it holds. The same agency read again (the console's language changed):
  // what was typed stays, and so does the version it was typed on
  const shown = useRef({ answered, tenant });
  // `off` keeps only the ready-made popups that can still be switched off: the server refuses the whole document for
  // one the pack now locks (`popup.locked`) or no longer has (`popup.unknown_id`). Those are left out of what is saved,
  // so an old draft that holds one reads as changed and can be saved.
  const tidy = (x: Doc): Doc => {
    const keep = (x.off ?? []).filter((id) => d.pack.some((p) => p.id === id && !p.locked));
    if (keep.length === (x.off ?? []).length) return x;
    const { off: _, ...doc } = x;
    return keep.length ? { ...doc, off: keep } : (doc as Doc);
  };
  const stuck = (w.off ?? []).filter((id) => !d.pack.some((p) => p.id === id && !p.locked));
  const changed = !same(tidy(w), d.draft);
  useEffect(() => {
    if (shown.current.answered === answered) return;
    const other = shown.current.tenant !== tenant;
    shown.current = { answered, tenant };
    if (!other && changed) return;
    const docs = withSaved(answered, tenant);
    setD(docs), setW(docs.draft), setSaid(null);
    if (other) setOpen(docs.draft.popups?.[0]?.id ?? null), setReason('');
  }, [answered, tenant, changed]);

  const waiting = !same(d.draft, d.live);
  const popups = w.popups ?? [];
  const p = popups.find((x) => x.id === open);
  const text = (key: string | undefined, lang: string) => (key ? (w.texts?.[lang]?.[key] ?? '') : '');
  // a popup's name in the console's language first, else in English, else in French (the pack's languages)
  const name = (x: Popup) => [locale, ...LANGS].map((l) => text(x.title, l)).find((s) => s.trim()) ?? '';
  const edit = (change: Partial<Popup>) => setW({ ...w, popups: popups.map((x) => (x.id === open ? { ...x, ...change } : x)) });
  // a text under `key`, in place; `popup` names the key on a popup that had none. An emptied text is taken away: the
  // server refuses an empty one at publish, and reads another language instead
  const write = (key: string, lang: string, v: string, popup?: Partial<Popup>) => {
    const { [key]: _, ...rest } = w.texts?.[lang] ?? {};
    // a text of spaces is no text: the server trims it and refuses the whole document at publish
    const texts = { ...w.texts, [lang]: v.trim() ? { ...w.texts?.[lang], [key]: v } : rest };
    setW({ ...w, texts, popups: popup ? popups.map((x) => (x.id === open ? { ...x, ...popup } : x)) : w.popups });
  };

  // the text is optional: a popup names its key while some language has it, and not once it is emptied in all (the
  // server refuses a key with no text at publish)
  const writeBody = (lang: string, v: string) => {
    if (!p) return;
    const key = p.text ?? `${p.id}.text`;
    const kept = !!v.trim() || LANGS.some((l) => l !== lang && text(key, l).trim());
    write(key, lang, v, kept === !!p.text ? undefined : { text: kept ? key : undefined });
  };

  const run = async (body: { draft: Doc } | { reason: string }, done: Key) => {
    setBusy(true), setSaid(null);
    const sent = w;
    const clean = same(w, d.draft);
    const r = await send(token, tenant, d, body);
    setBusy(false);
    // what was typed while the answer came stays on the page, still to save
    if (r.state === 'ok') return setD(r.data), setW((now) => (same(now, sent) ? r.data.draft : now)), setReason(''), setSaid({ ok: true, text: t(done) });
    if (r.code === 'record.stale') {
      // someone saved meanwhile: the page takes their version, and keeps this person's changes to look at
      const fresh = await reread(token, tenant);
      // nothing was changed here (a publish, or a save of nothing new): theirs is shown, to look at before it goes live
      if (fresh && clean) return setD(fresh), setW((now) => (same(now, sent) ? fresh.draft : now)), setSaid({ ok: false, text: t('popups.stale_theirs') });
      if (fresh) return setD(fresh), setSaid({ ok: false, text: t('popups.stale') });
    }
    setSaid({ ok: false, text: refused(r, t) });
  };

  const add = () => {
    const id = freeId();
    // no text yet: the text is optional, and a key without one is refused at publish
    const fresh: Popup = { id, as: 'dialog', on: [SIGN_IN], for: [{ audience: roles.names.slice(0, 1) }], show: 'once', title: `${id}.title`, actions: [{ close: true }] };
    setW({ ...w, popups: [...popups, fresh] }), setOpen(id);
  };
  // a removed popup takes its words with it, unless another popup uses the same
  const remove = (x: Popup) => {
    const rest = popups.filter((y) => y.id !== x.id);
    const used = new Set(rest.flatMap(keysOf));
    const gone = keysOf(x).filter((k) => !used.has(k));
    const texts = Object.fromEntries(Object.entries(w.texts ?? {}).map(([l, m]) => [l, Object.fromEntries(Object.entries(m).filter(([k]) => !gone.includes(k)))]));
    setW({ ...w, popups: rest, texts }), setOpen(null);
  };

  const problemsOf = (x: Popup): Key[] => {
    const a = x.actions?.find((y) => y.acknowledge);
    return [
      ...(LANGS.some((l) => text(x.title, l).trim()) ? [] : ['popups.need_title' as Key]),
      ...(!byRolesOnly(x) || rolesOf(x).length ? [] : ['popups.need_role' as Key]),
      ...(x.on.length ? [] : ['popups.need_moment' as Key]),
      ...(x.from && x.until && x.from > x.until ? ['popups.need_dates' as Key] : []),
      // the server's rules: "until they say they have read it" needs the button to say so
      // (or with a condition that stops holding, `when`, as the server takes it)
      ...(x.show === 'until_done' && !a && !x.when ? ['popups.need_ack_until' as Key] : []),
      ...(a && !LANGS.some((l) => text(a.label, l).trim()) ? ['popups.need_ack_text' as Key] : []),
    ];
  };
  const ack = p?.actions?.find((a) => a.acknowledge);
  const others = p ? p.on.filter((m) => m !== SIGN_IN).length : 0;
  const problems = p ? problemsOf(p) : [];
  // Save sends every popup: one elsewhere that is not ready holds it too, and is named
  const elsewhere = popups.filter((x) => x.id !== open && problemsOf(x).length);
  // a ready-made popup switched off is listed in `off`, by id; an empty list is taken away, so ticking it back is no change
  const setOff = (id: string, off: boolean) => {
    const rest = (w.off ?? []).filter((x) => x !== id);
    const next = off ? [...rest, id].sort() : rest;
    const { off: _, ...doc } = w;
    setW(next.length ? { ...doc, off: next } : (doc as Doc));
  };
  const setBlocking = (on: boolean) => {
    if (!p) return;
    // a blocking popup ends only when it is acknowledged: no close or snooze, never shown at every moment (ADR 036)
    const actions = on ? [...(p.actions ?? []).filter((a) => !a.close && !a.acknowledge), { acknowledge: true, label: ack?.label ?? `${p.id}.ok` }] : p.actions;
    // a snooze is the popup's own (`snooze: { hours, max }`): a blocking one cannot be put off
    edit({ blocking: on, actions, show: on && p.show === 'every_time' ? 'until_done' : p.show, ...(on ? { snooze: undefined } : {}) });
  };
  const setButton = (kind: 'acknowledge' | 'close', on: boolean) => {
    if (!p) return;
    const rest = (p.actions ?? []).filter((a) => !a[kind]);
    edit({ actions: on ? [...rest, kind === 'close' ? { close: true } : { acknowledge: true, label: `${p.id}.ok` }] : rest });
  };

  return (
    <div className="popups-page">
      <section className="card" data-section="popups">
        <h2>{t('popups.title')}</h2>
        <p>{t('popups.intro')}</p>
        {waiting && <p data-waiting>{t('popups.waiting')}</p>}
        <div role="group" aria-label={t('popups.list')} className="pills">
          {popups.map((x) => (
            <button key={x.id} type="button" aria-pressed={x.id === open} onClick={() => setOpen(x.id)}>
              {name(x) || t('popups.untitled')}
            </button>
          ))}
          <button type="button" className="btn quiet" onClick={add} disabled={!roles.names.length}>
            {t('popups.add')}
          </button>
        </div>
        {!popups.length && <p className="muted">{t('popups.none')}</p>}
      </section>

      {(d.pack.length > 0 || stuck.length > 0) && (
        <section className="card" data-section="ready-made">
          <h2>{t('popups.ready')}</h2>
          <p>{t('popups.ready_intro')}</p>
          {d.pack.map((x) => (
            <label key={x.id} className="field inline" data-ready={x.id}>
              {/* a locked one stays on: it cannot be switched off (`tidy`) */}
              <input type="checkbox" checked={x.locked || !(w.off ?? []).includes(x.id)} disabled={x.locked} onChange={(e) => setOff(x.id, !e.target.checked)} />
              {x.title ?? t('popups.untitled')}
              {x.locked && <span className="muted"> {t('popups.ready_locked')}</span>}
            </label>
          ))}
          {stuck.length > 0 && <p className="muted" data-ready-stuck>{t('popups.ready_stuck', { n: stuck.length })}</p>}
        </section>
      )}

      {p && (
        <section className="card" data-section="popup" data-popup={p.id}>
          {LANGS.map((l) => (
            <fieldset key={l} data-lang={l}>
              <legend>{t(`popups.lang.${l}` as Key)}</legend>
              <label className="field">
                {t('popups.heading')}
                <input value={text(p.title, l)} onChange={(e) => write(p.title, l, e.target.value)} />
              </label>
              <label className="field">
                {t('popups.body')}
                <textarea value={text(p.text, l)} onChange={(e) => writeBody(l, e.target.value)} />
              </label>
              {ack && (
                <label className="field">
                  {t('popups.ack_text')}
                  <input value={text(ack.label, l)} onChange={(e) => write(ack.label ?? `${p.id}.ok`, l, e.target.value)} />
                </label>
              )}
            </fieldset>
          ))}
          <label className="field">
            {t('popups.shape')}
            <select value={p.as} onChange={(e) => edit({ as: e.target.value as Shape })}>
              {SHAPES.map((s) => <option key={s} value={s} disabled={!!p.blocking && s === 'banner'}>{t(`popups.shape.${s}` as Key)}</option>)}
            </select>
          </label>
          <fieldset>
            <legend>{t('popups.who')}</legend>
            {!byRolesOnly(p) && <p className="muted" data-narrower>{t('popups.narrower')}</p>}
            {roles.names.map((r) => (
              <label key={r} className="field inline">
                <input type="checkbox" checked={rolesOf(p).includes(r)} disabled={!byRolesOnly(p)} onChange={(e) => edit({ for: [{ audience: e.target.checked ? [...rolesOf(p), r] : rolesOf(p).filter((x) => x !== r) }] })} />
                {roles.labels[r] ?? r}
              </label>
            ))}
          </fieldset>
          <fieldset>
            <legend>{t('popups.when')}</legend>
            <label className="field inline">
              <input type="checkbox" checked={p.on.includes(SIGN_IN)} onChange={(e) => edit({ on: e.target.checked ? [SIGN_IN, ...p.on] : p.on.filter((m) => m !== SIGN_IN) })} />
              {t('popups.at_sign_in')}
            </label>
            {others > 0 && <p className="muted" data-other-moments>{t('popups.other_moments', { n: others })}</p>}
            <label className="field inline">
              {t('popups.from')}
              <input type="date" value={p.from ?? ''} onChange={(e) => edit({ from: e.target.value || undefined })} />
            </label>
            <label className="field inline">
              {t('popups.until')}
              <input type="date" value={p.until ?? ''} onChange={(e) => edit({ until: e.target.value || undefined })} />
            </label>
            <label className="field">
              {t('popups.how_often')}
              <select value={p.show} onChange={(e) => edit({ show: e.target.value as Show })}>
                {SHOWS.map((s) => <option key={s} value={s} disabled={!!p.blocking && s === 'every_time'}>{t(`popups.show.${s}` as Key)}</option>)}
              </select>
            </label>
            <label className="field">
              {t('popups.priority')}
              <select value={p.priority ?? 50} onChange={(e) => edit({ priority: Number(e.target.value) === 50 ? undefined : Number(e.target.value) })}>
                {PRIORITIES.map((x) => <option key={x.n} value={x.n}>{t(x.key)}</option>)}
                {/* a value set another way (the popup file) stays as it is until changed here */}
                {p.priority !== undefined && !PRIORITIES.some((x) => x.n === p.priority) && <option value={p.priority}>{t('popups.priority.kept', { n: p.priority })}</option>}
              </select>
            </label>
          </fieldset>
          <fieldset>
            <legend>{t('popups.buttons')}</legend>
            <label className="field inline">
              {/* a strip at the top cannot hold people back (ADR 036) */}
              <input type="checkbox" checked={!!p.blocking} disabled={!p.blocking && p.as === 'banner'} onChange={(e) => setBlocking(e.target.checked)} />
              {t('popups.blocking')}
            </label>
            <label className="field inline">
              <input type="checkbox" checked={!!ack} disabled={!!p.blocking} onChange={(e) => setButton('acknowledge', e.target.checked)} />
              {t('popups.ack')}
            </label>
            <label className="field inline">
              <input type="checkbox" checked={!!p.actions?.some((a) => a.close)} disabled={!!p.blocking} onChange={(e) => setButton('close', e.target.checked)} />
              {t('popups.close')}
            </label>
          </fieldset>
          <PopupPreview key={p.id} p={p} texts={w.texts} langs={LANGS} first={locale} t={t} />
          <button type="button" className="btn quiet" onClick={() => remove(p)}>
            {t('popups.remove')}
          </button>
          {problems.map((k) => <p key={k} className="error" data-problem={k}>{t(k)}</p>)}
        </section>
      )}

      <section className="card" data-section="save">
        {elsewhere.map((x) => <p key={x.id} className="error" data-problem-elsewhere={x.id}>{t('popups.not_ready', { name: name(x) || t('popups.untitled') })}</p>)}
        <button type="button" className="btn primary" disabled={busy || !changed || problems.length > 0 || elsewhere.length > 0} onClick={() => run({ draft: tidy(w) }, 'popups.saved')}>
          {t('popups.save')}
        </button>
        <label className="field">
          {t('popups.reason')}
          <input value={reason} onChange={(e) => setReason(e.target.value)} />
        </label>
        <button type="button" className="btn primary" disabled={busy || changed || !waiting || !reason.trim()} onClick={() => run({ reason }, 'popups.published')}>
          {t('popups.publish')}
        </button>
        {changed && (
          <p className="muted" data-unsaved>
            {t('popups.unsaved')}{' '}
            <button type="button" className="btn quiet" disabled={busy} onClick={() => (setW(d.draft), setSaid(null))}>{t('popups.undo')}</button>
          </p>
        )}
        {said && <p className={said.ok ? 'ok' : 'error'} role={said.ok ? 'status' : 'alert'}>{said.text}</p>}
        <p className="muted" data-later>{t('popups.later')}</p>
      </section>
    </div>
  );
}
