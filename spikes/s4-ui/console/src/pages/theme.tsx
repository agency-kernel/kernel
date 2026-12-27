import { useMemo, useState } from 'react';
import type { T } from '../i18n';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import { agencyHash } from '../routes';
import type { Loaded } from '../source';
import { compile, failingSchemes, readsValues, SCHEMES, swatch, SWATCHES, type Layer, type ThemeConfig } from '../theme-model';
import { Preview } from './preview';
import { Resourced, SupportName } from './state';

type Edit = { connected: boolean; draft: Draft; set: (key: string, value: unknown) => void };
/** Theme edits sit in the tenant's one draft beside settings, one entry per reference token. */
export const THEME_DRAFT = 'theme:';

/** The tenant overlay with the draft applied (`null` in the draft removes the tenant's value: the pack's shows). */
export function draftOverlay(live: Layer, draft: Draft): Layer {
  const set: Record<string, unknown> = { ...live.set };
  for (const [k, v] of Object.entries(draft)) {
    if (!k.startsWith(THEME_DRAFT)) continue;
    const token = k.slice(THEME_DRAFT.length);
    if (v === null) delete set[token];
    else set[token] = v;
  }
  return { ...live, set };
}

/** A colour scheme's name in the console's language (an unknown one by its id). */
export const schemeLabel = (t: T, s: string) => (s === 'light' ? t('theme.light') : s === 'dark' ? t('theme.dark') : s === 'high-contrast' ? t('theme.high_contrast') : s);

export function ThemePage({ v, t, tenant, locale, edit }: { v: Loaded<ThemeConfig>; t: T; tenant: string; locale: string; edit: Edit }) {
  return <Resourced v={v} t={t}>{(d) => <Theme d={d} t={t} tenant={tenant} locale={locale} edit={edit} />}</Resourced>;
}

function Theme({ d, t, tenant, locale, edit }: { d: ThemeConfig; t: T; tenant: string; locale: string; edit: Edit }) {
  const [scheme, setScheme] = useState(SCHEMES[0]);
  const overlay = useMemo(() => draftOverlay(d.overlay, edit.draft), [d.overlay, edit.draft]);
  // every scheme, every edit: the shown scheme's pairs, and publish's own contrast check for the gate
  const compiled = useMemo(() => compile(d.pack, overlay, scheme), [d.pack, overlay, scheme]);
  const failing = useMemo(() => failingSchemes(d.pack, overlay), [d.pack, overlay]);
  const label = (s: string) => schemeLabel(t, s);
  const themeEdits = Object.keys(edit.draft).filter((k) => k.startsWith(THEME_DRAFT)).length;
  // a look that reads only the agency's `brand` would not draw a colour set here
  const fixed = !readsValues(d.pack, overlay);
  const disabled = !edit.connected || fixed;
  const setRef = (ref: string, hex: string) => {
    const live = d.overlay.set?.[ref];
    const packValue = d.pack.set?.[ref];
    if (hex === live || (live === undefined && hex === packValue)) edit.set(THEME_DRAFT + ref, undefined);
    else edit.set(THEME_DRAFT + ref, hex);
  };
  const backToPack = () => {
    for (const k of Object.keys(edit.draft)) if (k.startsWith(THEME_DRAFT)) edit.set(k, undefined);
    for (const ref of Object.keys(d.overlay.set ?? {})) edit.set(THEME_DRAFT + ref, null);
  };
  const { css, checks } = compiled;
  const shown = checks.slice(0, 6);
  return (
    <div className="theme">
      <div className="toolbar">
        <div className="segmented" role="group" aria-label={t('theme.scheme')}>
          {SCHEMES.map((s) => (
            <button key={s} type="button" aria-pressed={s === scheme} onClick={() => setScheme(s)}>
              {label(s)}
            </button>
          ))}
        </div>
        <button type="button" className="btn quiet" onClick={backToPack} disabled={disabled}>
          {t('theme.back_to_pack')}
        </button>
        <a
          className={`btn ${failing.length ? 'blocked' : themeEdits ? 'primary' : 'quiet'}`}
          href={failing.length ? undefined : agencyHash(tenant, 'publish')}
          aria-disabled={failing.length ? true : undefined}
          data-testid="theme-publish"
        >
          {failing.length ? t('theme.fix_contrast') : themeEdits ? t('theme.review', { n: themeEdits }) : t('theme.no_changes')}
        </a>
      </div>
      {!edit.connected && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: DRAFT_ENDPOINT })}
        </p>
      )}
      {fixed && (
        <p className="card note" role="note" data-state="look">
          {t('theme.look_brand')}
        </p>
      )}
      <div className="theme-body">
        <section className="theme-side">
          <div className="card swatches">
            {SWATCHES.map((s) => {
              const sw = swatch(d.pack, overlay, scheme, s.token);
              const changed = `${THEME_DRAFT}${sw.ref}` in edit.draft;
              return (
                <div className="swatch" key={s.token} data-token={s.token}>
                  <input type="color" aria-label={t(s.label)} value={sw.hex ?? '#000000'} disabled={disabled || !sw.ref.startsWith('ref.')} onChange={(e) => setRef(sw.ref, e.target.value)} />
                  <div>
                    <b>
                      {t(s.label)} {changed && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
                    </b>
                    <SupportName name={`${sw.ref} · ${sw.hex ?? '—'}`} t={t} />
                    {sw.readers > 1 && <span className="range">{t('theme.readers', { n: sw.readers })}</span>}
                  </div>
                </div>
              );
            })}
          </div>
          <div className="card checks" aria-live="polite">
            <h2>{t('theme.contrast')}</h2>
            {failing.filter((s) => s !== scheme || checks.every((c) => c.ok)).map((s) => (
              <p key={s} className="error" role="alert">
                {t('theme.other_scheme_fails', { scheme: label(s) })}
              </p>
            ))}
            <p className="muted">{t('theme.checked', { n: checks.length, failed: checks.filter((c) => !c.ok).length })}</p>
            {/* the pairs are the theme's own names: under Details, open while one fails */}
            <details className="support" open={checks.some((c) => !c.ok)}>
              <summary>{t('details')}</summary>
              <ul>
                {shown.map((c) => (
                  <li key={`${c.fg}|${c.bg}`} data-ok={c.ok}>
                    <code className="key">
                      {c.fg} / {c.bg}
                    </code>
                    <span className={`chip ${c.ok ? 'status-live' : 'status-suspended'}`}>
                      {c.ratio.toFixed(1)}:1 · {t(c.ok ? 'theme.aa' : 'theme.too_low')}
                    </span>
                  </li>
                ))}
              </ul>
            </details>
          </div>
        </section>
        <section className="theme-preview" aria-label={t('theme.preview')}>
          <span className="eyebrow">{t('theme.preview_note')}</span>
          <Preview
            theme={css}
            locale={locale}
            label={t('theme.preview')}
            sample={{ title: t('theme.sample.title'), subtitle: t('theme.sample.subtitle'), action: t('theme.sample.action'), tiles: [{ label: t('theme.sample.tile1'), caption: t('theme.sample.caption') }, { label: t('theme.sample.tile2'), caption: t('theme.sample.caption') }] }}
          />
        </section>
      </div>
    </div>
  );
}
