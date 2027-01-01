import { useState } from 'react';
import type { T } from '../i18n';

/** What a provider on offer asks (kernel connections/offers.rs, ADR 037): the form is drawn from it, so a new provider
 *  needs no page of its own. drops_keys: a change of it deletes the provider's keys, as they go to another place. */
export type Asked = { setting: string; type: 'text' | 'int' | 'bool' | 'host'; required: boolean; drops_keys: boolean; retest: boolean; texts: Record<string, string> };
export type Offer = { provider: string; settings: Asked[]; keys: string[] };
/** What an admin says yes to before the provider is used, in every language of the pack. */
export type Confirm = { provider: string; setting: string; texts: Record<string, string> };
/** The messages a provider has no template of its own for yet: each would be refused. */
export type TemplatesLeft = { provider: string; key: string; missing: { message: string; required: boolean }[] };
/** What the form reads of a kind; a server from before this step sends none of the three lists. */
export type Asks = { provider: string | null; state: string | null; settings: Record<string, unknown>; offers?: Offer[]; confirm?: Confirm[]; templates?: TemplatesLeft[] };

export const words = (texts: Record<string, string>, locale: string, id: string) => texts[locale.split('-')[0]] ?? texts.en ?? id;
export const offerOf = (c: Asks, provider: string) => c.offers?.find((o) => o.provider === provider);
export const confirmsOf = (c: Asks, provider: string) => (c.confirm ?? []).filter((x) => x.provider === provider);
/** The provider in use asks for a yes nobody gave: the server reads it as off until somebody does. */
export const unconfirmed = (c: Asks) => !!c.provider && confirmsOf(c, c.provider).some((x) => c.settings[x.setting] !== true);

/** The settings and confirmations of one provider, and the button that sends them. The server checks each again. */
export function ProviderForm({ c, provider, action, busy, t, locale, message, keyName, send }: {
  c: Asks; provider: string; action: string; busy: boolean; t: T; locale: string;
  message: (template: string) => string; keyName: (key: string) => string; send: (settings: Record<string, unknown>) => void;
}) {
  const own = provider === c.provider;
  const asked = offerOf(c, provider)?.settings ?? [];
  // a box nobody ticks is an answer where one is required: the server refuses the form without it
  const no = Object.fromEntries(asked.filter((a) => a.type === 'bool' && a.required).map((a) => [a.setting, false]));
  const [set, setSet] = useState<Record<string, unknown>>(own ? { ...no, ...c.settings } : no);
  const keys = offerOf(c, provider)?.keys ?? [];
  const confirms = confirmsOf(c, provider);
  const left = c.templates?.find((x) => x.provider === provider)?.missing ?? [];
  const empty = (v: unknown) => v === undefined || v === '';
  const filled = asked.every((a) => !a.required || a.type === 'bool' || !empty(set[a.setting]));
  // a connection that stays off needs no yes
  const agreed = (own && c.state === 'off') || confirms.every((x) => set[x.setting] === true);
  const drops = own && asked.some((a) => a.drops_keys && (set[a.setting] ?? '') !== (c.settings[a.setting] ?? ''));
  const put = (name: string, value: unknown) => setSet({ ...set, [name]: value });
  return (
    <form className="provider-form" data-form={provider} onSubmit={(e) => {
      e.preventDefault();
      send(Object.fromEntries(Object.entries(set).filter(([, v]) => !empty(v))));
    }}>
      {asked.map((a) => a.type === 'bool' ? (
        <label className="tick" key={a.setting}>
          <input type="checkbox" checked={set[a.setting] === true} onChange={(e) => put(a.setting, e.target.checked)} /> {words(a.texts, locale, a.setting)}
        </label>
      ) : (
        <label className="field" key={a.setting}>
          <span>{words(a.texts, locale, a.setting)}{!a.required && ` (${t('connections.optional')})`}</span>
          <input type={a.type === 'int' ? 'number' : 'text'} required={a.required} autoComplete="off" value={String(set[a.setting] ?? '')}
            onChange={(e) => put(a.setting, a.type === 'int' && e.target.value !== '' ? Number(e.target.value) : e.target.value)} />
        </label>
      ))}
      {confirms.map((x) => (
        <label className="tick" key={x.setting} data-confirm={x.setting}>
          <input type="checkbox" checked={set[x.setting] === true} onChange={(e) => put(x.setting, e.target.checked)} /> <span>{words(x.texts, locale, x.setting)}</span>
        </label>
      ))}
      {left.length > 0 && (
        <div className="muted" data-templates={provider}>
          <p>{t('connections.templates_missing')}</p>
          <ul>{left.map((m) => <li key={m.message}>{message(m.message)}{m.required && ` (${t('connections.template_always')})`}</li>)}</ul>
        </div>
      )}
      {keys.length > 0 && (!own || drops) && <p className="muted" data-needs-keys>{t(drops ? 'connections.keys_again' : 'connections.keys_needed', { keys: keys.map(keyName).join(', ') })}</p>}
      <button type="submit" className="btn primary" disabled={busy || !filled || !agreed}>{action}</button>
    </form>
  );
}
