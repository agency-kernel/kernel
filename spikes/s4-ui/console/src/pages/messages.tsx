import { useRef, useState } from 'react';
import type { Key, T } from '../i18n';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import type { Loaded } from '../source';
import { refused, Resourced, SupportName } from './state';

/** `GET /v1/config/messages` (fixtures/README.md). */
export type MessagesConfig = {
  version: number;
  channels: string[];
  locales: string[];
  test_recipients: number;
  quiet_hours: { start: string; end: string; channels: string[] };
  templates: {
    key: string; label: string; variables: Record<string, string>;
    /** The variant without a condition, the one edited here; `texts` are its texts (null: every variant has one). */
    default_variant: string | null; texts: Texts | null;
    /** The variants chosen by a condition, by id: counted, not edited here yet. */
    variants: Record<string, Texts>;
  }[];
};
/** Per channel and language, the pack's text and the agency's own (null: none). */
type Texts = Record<string, Record<string, { pack: string; tenant: string | null }>>;
/** The setting `messaging.texts` (docs/messaging.md): template, variant, channel, language: the agency's text. */
export type OwnTexts = Record<string, Record<string, Record<string, Record<string, string>>>>;
type Refusal = { message: string; status?: number; code?: string; params?: Record<string, unknown> };
type Edit = { connected: boolean; refusal?: Refusal | null; draft: Draft; set: (key: string, value: unknown) => void };
type Template = MessagesConfig['templates'][number];

/** The one setting every agency text is drafted in: the whole map, so drafts and publish are those of any setting. */
export const TEXTS_KEY = 'messaging.texts';

/** The agency's texts as live: what the answer marks as theirs, every variant. */
export function ownTexts(d: MessagesConfig): OwnTexts {
  const out: OwnTexts = {};
  for (const tpl of d.templates) {
    const all: [string, Texts][] = [...(tpl.default_variant && tpl.texts ? [[tpl.default_variant, tpl.texts] as [string, Texts]] : []), ...Object.entries(tpl.variants ?? {})];
    for (const [variant, texts] of all)
      for (const [channel, byLocale] of Object.entries(texts))
        for (const [locale, x] of Object.entries(byLocale))
          if (x.tenant !== null) (((out[tpl.key] ??= {})[variant] ??= {})[channel] ??= {})[locale] = x.tenant;
  }
  return out;
}

/** `texts` with one text set, or taken out (`undefined`); emptied levels go, so a map with nothing left is `{}`. */
export function withText(texts: OwnTexts, [tpl, variant, channel, locale]: string[], text: string | undefined): OwnTexts {
  const out: OwnTexts = structuredClone(texts);
  if (text !== undefined) (((out[tpl] ??= {})[variant] ??= {})[channel] ??= {})[locale] = text;
  else if (out[tpl]?.[variant]?.[channel]) {
    delete out[tpl][variant][channel][locale];
    if (!Object.keys(out[tpl][variant][channel]).length) delete out[tpl][variant][channel];
    if (!Object.keys(out[tpl][variant]).length) delete out[tpl][variant];
    if (!Object.keys(out[tpl]).length) delete out[tpl];
  }
  return out;
}

/** The texts as the draft would make them: the live ones when it holds none, none at all when it resets the setting
 *  (`null`, Settings' back to inherited). */
export const draftedTexts = (draft: Draft, live: OwnTexts): OwnTexts =>
  TEXTS_KEY in draft ? ((draft[TEXTS_KEY] ?? {}) as OwnTexts) : live;

/** The same map, in any key order. */
export const sameTexts = (a: unknown, b: unknown) => JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));
const sorted = (v: unknown): unknown =>
  v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, sorted(x)])) : v;

/** Each text the draft changes, `[template, variant, channel, language]`. */
export function changedTexts(live: OwnTexts, drafted: OwnTexts): string[][] {
  const paths = (m: OwnTexts) => Object.entries(m).flatMap(([a, x]) => Object.entries(x).flatMap(([b, y]) => Object.entries(y).flatMap(([c, z]) => Object.keys(z).map((l) => [a, b, c, l]))));
  const at = (m: OwnTexts, [a, b, c, l]: string[]) => m[a]?.[b]?.[c]?.[l];
  const seen = new Set<string>();
  return [...paths(live), ...paths(drafted)].filter((p) => {
    const k = p.join('\u0000');
    if (seen.has(k)) return false;
    seen.add(k);
    return at(live, p) !== at(drafted, p);
  });
}
const CHANNEL_KEY: Record<string, Key> = { sms: 'messages.channel.sms', email: 'messages.channel.email', in_app: 'messages.channel.in_app', push: 'messages.channel.push' };
// the line under a text, for each channel but SMS (its count): what the person sees it in
const CHANNEL_NOTE: Record<string, Key> = { email: 'messages.email_note', in_app: 'messages.in_app_note', push: 'messages.push_note' };
const SAMPLE_KEY: Record<string, Key> = { text: 'messages.sample.text', time: 'messages.sample.time' };
/** The server's checks of a text (kernel messaging/texts.rs), in words. */
const TEXT_REFUSAL: Record<string, Key> = {
  'messaging.text_lacks_variable': 'messages.refused.lacks_variable', 'messaging.text_unknown_variable': 'messages.refused.unknown_variable',
  'messaging.text_too_long': 'messages.refused.too_long', 'messaging.text_empty': 'messages.refused.empty', 'messaging.text_unknown': 'messages.refused.unknown',
};
function refusedText(r: Refusal, t: T): string {
  const key = r.code && TEXT_REFUSAL[r.code];
  return key ? t(key, { variable: `{${String(r.params?.variable ?? '')}}`, max: String(r.params?.max ?? '') }) : t('draft.cannot_save', { why: refused(r, t) });
}

/** The placeholders a text uses, `{name}`. */
const placeholders = (text: string) => [...text.matchAll(/\{([a-z_][a-z0-9_]*)\}/gi)].map((m) => m[1]);

/** SMS length: GSM-7 (160, then 153 per part) unless a character needs UCS-2 (70, then 67). */
const GSM = /^[@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞÆæßÉ !"#¤%&'()*+,\-./0-9:;<=>?¡A-ZÄÖÑÜ§¿a-zäöñüà^{}\\[~\]|€]*$/;
export function smsParts(text: string): { chars: number; limit: number; parts: number } {
  const gsm = GSM.test(text);
  const chars = gsm ? [...text].reduce((n, c) => n + ('^{}\\[~]|€'.includes(c) ? 2 : 1), 0) : [...text].length;
  const [one, many] = gsm ? [160, 153] : [70, 67];
  return { chars, limit: one, parts: chars <= one ? 1 : Math.ceil(chars / many) };
}

export function MessagesPage({ v, t, edit }: { v: Loaded<MessagesConfig>; t: T; edit: Edit }) {
  return <Resourced v={v} t={t}>{(d) => <Messages d={d} t={t} edit={edit} />}</Resourced>;
}

function Messages({ d, t, edit }: { d: MessagesConfig; t: T; edit: Edit }) {
  const [key, setKey] = useState(d.templates[0]?.key ?? '');
  const [channel, setChannel] = useState(d.channels[0]);
  const [locale, setLocale] = useState(d.locales[0]);
  const tpl = d.templates.find((x) => x.key === key) ?? d.templates[0];
  const live = ownTexts(d);
  const drafted = draftedTexts(edit.draft, live);
  const tag = (x: Template) => (!sameTexts(live[x.key] ?? {}, drafted[x.key] ?? {}) ? 'draft' : live[x.key] ? 'edited' : 'pack');
  return (
    <div className="messages">
      {!edit.connected && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: DRAFT_ENDPOINT })}
        </p>
      )}
      {edit.refusal && (
        <p className="card note error" role="alert" data-state="refused">
          {refusedText(edit.refusal, t)}
        </p>
      )}
      <div className="messages-body">
        <nav className="card templates" aria-label={t('messages.templates')}>
          {d.templates.map((x) => (
            <button key={x.key} type="button" aria-current={x.key === tpl.key ? 'true' : undefined} onClick={() => setKey(x.key)} data-template={x.key}>
              <span className="tpl-head">
                <span>{x.label}</span>
                <span className={`tpl-tag ${tag(x)}`}>{t(`messages.tag.${tag(x)}` as Key)}</span>
              </span>
            </button>
          ))}
        </nav>
        <Editor key={`${tpl.key}:${channel}:${locale}`} d={d} tpl={tpl} channel={channel} locale={locale} setChannel={setChannel} setLocale={setLocale} t={t} edit={edit} live={live} drafted={drafted} />
      </div>
    </div>
  );
}

function Editor({ d, tpl, channel, locale, setChannel, setLocale, t, edit, live, drafted }: {
  d: MessagesConfig;
  tpl: Template;
  channel: string;
  locale: string;
  setChannel: (c: string) => void;
  setLocale: (l: string) => void;
  t: T;
  edit: Edit;
  live: OwnTexts;
  drafted: OwnTexts;
}) {
  const box = useRef<HTMLTextAreaElement>(null);
  const variant = tpl.default_variant ?? '';
  const path = [tpl.key, variant, channel, locale];
  const text0 = tpl.texts?.[channel]?.[locale] ?? { pack: '', tenant: null };
  const mine = drafted[tpl.key]?.[variant]?.[channel]?.[locale];
  const [text, setText] = useState(mine ?? text0.pack);
  const unknown = [...new Set(placeholders(text).filter((p) => !(p in tpl.variables)))];
  const disabled = !edit.connected || !tpl.texts;
  // A valid text goes into the drafted map, or out of it when it is the pack's again; the draft holds the map
  // unless it is the live one again. An invalid text stays here, with its error.
  const change = (next: string) => {
    setText(next);
    if (placeholders(next).some((p) => !(p in tpl.variables))) return;
    const after = withText(drafted, path, next === text0.pack ? undefined : next);
    edit.set(TEXTS_KEY, sameTexts(after, live) ? undefined : after);
  };
  const changed = (live[tpl.key]?.[variant]?.[channel]?.[locale]) !== mine;
  const others = Object.keys(tpl.variants ?? {}).length;
  const insert = (name: string) => {
    const el = box.current;
    const at = el ? el.selectionStart : text.length;
    const end = el ? el.selectionEnd : text.length;
    change(`${text.slice(0, at)}{${name}}${text.slice(end)}`);
  };
  const sample = (name: string) => t(SAMPLE_KEY[tpl.variables[name]] ?? 'messages.sample.text');
  const preview = text.replace(/\{([a-z_][a-z0-9_]*)\}/gi, (m, n: string) => (n in tpl.variables ? sample(n) : m));
  const sms = smsParts(preview);
  const own = mine !== undefined;
  return (
    <section className="editor">
      <div className="card editor-card">
        <div className="editor-head">
          <div>
            <h2>{tpl.label}</h2>
            <SupportName name={tpl.key} t={t} />
            {!tpl.texts && <p className="range" role="note">{t('messages.no_default')}</p>}
            {tpl.texts && others > 0 && <p className="range" role="note">{t('messages.variants', { n: others })}</p>}
          </div>
          <div className="pills" role="group" aria-label={t('messages.channel')}>
            {d.channels.map((c) => (
              <button key={c} type="button" aria-pressed={c === channel} onClick={() => setChannel(c)}>
                {t(CHANNEL_KEY[c] ?? 'messages.channel.in_app')}
              </button>
            ))}
          </div>
          <div className="pills" role="group" aria-label={t('messages.language')}>
            {d.locales.map((l) => (
              <button key={l} type="button" aria-pressed={l === locale} onClick={() => setLocale(l)}>
                {l.toUpperCase()}
              </button>
            ))}
          </div>
        </div>
        <label className="field">
          {t('messages.text')}
          <textarea ref={box} value={text} disabled={disabled} aria-invalid={unknown.length > 0 || undefined} onChange={(e) => change(e.target.value)} />
        </label>
        {unknown.length > 0 && (
          <p className="error" role="alert">
            {t('messages.unknown_variable', { names: unknown.map((u) => `{${u}}`).join(', ') })}
          </p>
        )}
        <div className="vars">
          <span className="range">{t('messages.insert')}</span>
          {Object.keys(tpl.variables).map((v) => (
            <button key={v} type="button" className="var" disabled={disabled} onClick={() => insert(v)}>{`{${v}}`}</button>
          ))}
        </div>
        <div className="editor-foot">
          <span className="range" data-testid="counter">
            {channel === 'sms' ? t('messages.sms_count', { chars: sms.chars, limit: sms.limit, parts: sms.parts }) : t(CHANNEL_NOTE[channel] ?? 'messages.in_app_note')}
          </span>
          {own && !disabled && (
            <button type="button" className="link" onClick={() => change(text0.pack)}>
              {t('messages.reset', { locale: locale.toUpperCase() })}
            </button>
          )}
          {changed && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
        </div>
      </div>
      <div className="card preview-card">
        <span className="eyebrow">{t('messages.preview')}</span>
        <div className="bubble" data-testid="message-preview">
          {preview}
        </div>
        <div className="editor-foot">
          {d.quiet_hours.channels.includes(channel) && <span className="range">{t('messages.quiet_hours', { start: d.quiet_hours.start, end: d.quiet_hours.end })}</span>}
          <button type="button" className="btn quiet" disabled title={t('messages.test_not_connected', { endpoint: 'POST /v1/config/messages/test' })}>
            {t('messages.send_test', { n: d.test_recipients })}
          </button>
        </div>
        <p className="range">{t('messages.test_not_connected', { endpoint: 'POST /v1/config/messages/test' })}</p>
      </div>
    </section>
  );
}
