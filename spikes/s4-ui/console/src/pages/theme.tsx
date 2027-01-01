import { useMemo, useState } from 'react';
import type { T } from '../i18n';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import { agencyHash } from '../routes';
import type { Loaded } from '../source';
import { brandOf, compile, drawnPack, failingSchemes, paletteOf, PALETTE_KEY, SCHEMES, type Palette, type ThemeConfig } from '../theme-model';
import { Preview } from './preview';
import { Resourced, SupportName } from './state';

type Edit = { connected: boolean; draft: Draft; set: (key: string, value: unknown) => void };

/** The agency's colours with the draft applied: the drafted `brand.palette`, `null` for the pack's own. */
export function draftOverlay(live: Palette, draft: Draft): Palette {
  if (!(PALETTE_KEY in draft)) return live;
  const v = draft[PALETTE_KEY];
  return v === null || v === undefined ? {} : (v as Palette);
}

/** A colour scheme's name in the console's language (an unknown one by its id). */
export const schemeLabel = (t: T, s: string) => (s === 'light' ? t('theme.light') : s === 'dark' ? t('theme.dark') : s === 'high-contrast' ? t('theme.high_contrast') : s);

export function ThemePage({ v, t, tenant, locale, edit }: { v: Loaded<ThemeConfig>; t: T; tenant: string; locale: string; edit: Edit }) {
  return <Resourced v={v} t={t}>{(d) => <Theme d={d} t={t} tenant={tenant} locale={locale} edit={edit} />}</Resourced>;
}

const own = (p: Palette) => Object.keys(p.set ?? {}).length + Object.keys(p.schemes ?? {}).length > 0;
// the same colours, however each is written: the server always answers `schemes`, an empty one included
const norm = (p: Palette) => JSON.stringify({ set: p.set ?? {}, schemes: p.schemes ?? {} });
const same = (a: Palette, b: Palette) => norm(a) === norm(b);
type Picked = { color: string; second: string | null; palette: Palette };

function Theme({ d, t, tenant, locale, edit }: { d: ThemeConfig; t: T; tenant: string; locale: string; edit: Edit }) {
  const [scheme, setScheme] = useState(SCHEMES[0]);
  // the pack drawn once in its own look; the agency's palette goes over that (bop)
  const pack = useMemo(() => drawnPack(d.pack), [d.pack]);
  const overlay = useMemo(() => draftOverlay(d.overlay, edit.draft), [d.overlay, edit.draft]);
  const compiled = useMemo(() => compile(pack, overlay, scheme), [pack, overlay, scheme]);
  const failing = useMemo(() => failingSchemes(pack, overlay), [pack, overlay]);
  const shown = brandOf(d.pack, overlay);
  // the colours as they are, read again on each render (a draft that arrives late, or comes back from a refused save):
  // a second colour of the agency's own is one that differs from its main colour; with no colour named (a pack value
  // that is no #rrggbb), the field is empty and a pick there starts from no palette, not from a colour of its own
  const read: Picked = { color: shown.color ?? '', second: own(overlay) && shown.second !== shown.color ? shown.second : null, palette: overlay };
  // what was picked, kept apart from the shades mixed from it (which are moved until they read), while those shades are
  // still the colours; and the draft as it was before a second colour was ticked
  const [picked, setPicked] = useState<Picked | null>(null);
  const [before, setBefore] = useState<{ picked: Picked | null; color: string; had: boolean; value: unknown } | null>(null);
  const mine = picked && same(picked.palette, overlay) ? picked : read;
  const label = (s: string) => schemeLabel(t, s);
  const changed = PALETTE_KEY in edit.draft;
  const choose = (color: string, second: string | null) => {
    // over the agency's colours as they are: only the shades mixed here change
    const p = paletteOf(color, second, d.colours, overlay);
    setPicked({ color, second, palette: p });
    edit.set(PALETTE_KEY, same(p, d.overlay) ? undefined : p);
  };
  const wantSecond = (on: boolean) => {
    if (on) {
      setBefore({ picked: mine === read ? null : mine, color: mine.color, had: changed, value: edit.draft[PALETTE_KEY] });
      return choose(mine.color, shown.second ?? mine.color);
    }
    // unticked with the same main colour: the draft from before the tick, not a new mix
    if (before && before.color === mine.color) {
      setPicked(before.picked);
      setBefore(null);
      return edit.set(PALETTE_KEY, before.had ? before.value : undefined);
    }
    choose(mine.color, null);
  };
  const backToPack = () => {
    setPicked(null);
    setBefore(null);
    edit.set(PALETTE_KEY, own(d.overlay) ? null : undefined);
  };
  const { css, checks } = compiled;
  const listed = checks.slice(0, 6);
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
        <button type="button" className="btn quiet" onClick={backToPack} disabled={!edit.connected || (!own(overlay) && !changed)}>
          {t('theme.back_to_pack')}
        </button>
        <a
          className={`btn ${failing.length ? 'blocked' : changed ? 'primary' : 'quiet'}`}
          href={failing.length ? undefined : agencyHash(tenant, 'publish')}
          aria-disabled={failing.length ? true : undefined}
          data-testid="theme-publish"
        >
          {failing.length ? t('theme.fix_contrast') : changed ? t('theme.review') : t('theme.no_changes')}
        </a>
      </div>
      {!edit.connected && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: DRAFT_ENDPOINT })}
        </p>
      )}
      <div className="theme-body">
        <section className="theme-side">
          <div className="card colours" data-section="colours">
            <h2>{t('theme.colours')}</h2>
            <p className="muted">{t('theme.colours_note')}</p>
            <label className="field">
              {t('theme.main')}
              <input type="color" value={mine.color} disabled={!edit.connected} onChange={(e) => choose(e.target.value, mine.second)} />
            </label>
            <label className="check">
              <input type="checkbox" checked={mine.second !== null} disabled={!edit.connected} onChange={(e) => wantSecond(e.target.checked)} />
              {t('theme.second_wanted')}
            </label>
            {mine.second !== null && (
              <label className="field">
                {t('theme.second')}
                <input type="color" value={mine.second} disabled={!edit.connected} onChange={(e) => choose(mine.color, e.target.value)} />
              </label>
            )}
            {changed && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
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
                {listed.map((c) => (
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
