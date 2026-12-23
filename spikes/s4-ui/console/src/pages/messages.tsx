import { useRef, useState } from 'react';
import type { Key, T } from '../i18n';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import type { Loaded } from '../source';
import { Resourced, SupportName } from './state';

/** `GET /v1/config/messages` (fixtures/README.md). */
export type MessagesConfig = {
  version: number;
  channels: string[];
  locales: string[];
  test_recipients: number;
  quiet_hours: { start: string; end: string; channels: string[] };
  templates: { key: string; label: string; variables: Record<string, string>; texts: Record<string, Record<string, { pack: string; tenant: string | null }>> }[];
};
type Edit = { connected: boolean; draft: Draft; set: (key: string, value: unknown) => void };
type Template = MessagesConfig['templates'][number];

/** A text's draft entry: `message:<template>:<channel>:<locale>` (`null`: back to the pack wording). */
export const MESSAGE_DRAFT = 'message:';
const draftKey = (tpl: string, channel: string, locale: string) => `${MESSAGE_DRAFT}${tpl}:${channel}:${locale}`;
const CHANNEL_KEY: Record<string, Key> = { sms: 'messages.channel.sms', email: 'messages.channel.email', in_app: 'messages.channel.in_app' };
const SAMPLE_KEY: Record<string, Key> = { text: 'messages.sample.text', time: 'messages.sample.time' };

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
  const tag = (x: Template) =>
    Object.keys(edit.draft).some((k) => k.startsWith(`${MESSAGE_DRAFT}${x.key}:`))
      ? 'draft'
      : Object.values(x.texts).some((byLocale) => Object.values(byLocale).some((l) => l.tenant !== null))
        ? 'edited'
        : 'pack';
  return (
    <div className="messages">
      {!edit.connected && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: DRAFT_ENDPOINT })}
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
        <Editor key={`${tpl.key}:${channel}:${locale}`} d={d} tpl={tpl} channel={channel} locale={locale} setChannel={setChannel} setLocale={setLocale} t={t} edit={edit} />
      </div>
    </div>
  );
}

function Editor({ d, tpl, channel, locale, setChannel, setLocale, t, edit }: {
  d: MessagesConfig;
  tpl: Template;
  channel: string;
  locale: string;
  setChannel: (c: string) => void;
  setLocale: (l: string) => void;
  t: T;
  edit: Edit;
}) {
  const box = useRef<HTMLTextAreaElement>(null);
  const k = draftKey(tpl.key, channel, locale);
  const text0 = tpl.texts[channel]?.[locale] ?? { pack: '', tenant: null };
  const drafted = edit.draft[k] as string | null | undefined;
  const saved = drafted === undefined ? text0.tenant ?? text0.pack : drafted ?? text0.pack;
  const [text, setText] = useState(saved);
  const unknown = [...new Set(placeholders(text).filter((p) => !(p in tpl.variables)))];
  const disabled = !edit.connected;
  // A valid text goes to the draft unless it is the live text again; an invalid one stays here, with its error.
  const change = (next: string) => {
    setText(next);
    if (placeholders(next).some((p) => !(p in tpl.variables))) return;
    const live = text0.tenant ?? text0.pack;
    edit.set(k, next === live ? undefined : next === text0.pack ? null : next);
  };
  const insert = (name: string) => {
    const el = box.current;
    const at = el ? el.selectionStart : text.length;
    const end = el ? el.selectionEnd : text.length;
    change(`${text.slice(0, at)}{${name}}${text.slice(end)}`);
  };
  const sample = (name: string) => t(SAMPLE_KEY[tpl.variables[name]] ?? 'messages.sample.text');
  const preview = text.replace(/\{([a-z_][a-z0-9_]*)\}/gi, (m, n: string) => (n in tpl.variables ? sample(n) : m));
  const sms = smsParts(preview);
  const own = drafted !== undefined ? drafted !== null : text0.tenant !== null;
  return (
    <section className="editor">
      <div className="card editor-card">
        <div className="editor-head">
          <div>
            <h2>{tpl.label}</h2>
            <SupportName name={tpl.key} t={t} />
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
            {channel === 'sms' ? t('messages.sms_count', { chars: sms.chars, limit: sms.limit, parts: sms.parts }) : t(channel === 'email' ? 'messages.email_note' : 'messages.in_app_note')}
          </span>
          {own && !disabled && (
            <button type="button" className="link" onClick={() => change(text0.pack)}>
              {t('messages.reset', { locale: locale.toUpperCase() })}
            </button>
          )}
          {drafted !== undefined && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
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
