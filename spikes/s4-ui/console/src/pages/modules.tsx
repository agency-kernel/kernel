import type { Key, T } from '../i18n';
import { DRAFT_ENDPOINT, type Draft } from '../draft';
import type { Loaded } from '../source';
import { Resourced, SupportName } from './state';

/** `GET /v1/config/modules` (fixtures/README.md). */
export type ModulesConfig = {
  version: number;
  modules: { id: string; label: string; description?: string; version: string; needs: string[]; provides: { entities: number; pages: number; automations: number } }[];
  enabled: { pack: string[]; tenant: string[] | null };
  // `module`: the one whose records it follows, null for records that are always there; `mode: shadow`: the pack ships it
  // so that it writes and sends nothing, whatever the settings say (GET /v1/config/modules)
  automations: { id: string; label: string; description?: string; module: string | null; mode?: 'live' | 'shadow' }[];
  paused: { platform: string[]; tenant: string[] };
  shadow: { platform: string[]; tenant: string[] };
};
type Edit = { connected: boolean; draft: Draft; set: (key: string, value: unknown) => void };
type State = 'on' | 'shadow' | 'paused';
const STATES: readonly State[] = ['on', 'shadow', 'paused'];
const STATE_KEY: Record<State, Key> = { on: 'modules.state.on', shadow: 'modules.state.shadow', paused: 'modules.state.paused' };

// The config keys this page edits (packs/core/config-registry.yaml): the draft holds each one's new tenant value.
const ENABLED = 'modules.enabled';
const PAUSED = 'automations.paused';
const SHADOW = 'automations.shadow';

const same = (a: readonly string[], b: readonly string[]) => a.length === b.length && [...a].sort().every((x, i) => x === [...b].sort()[i]);

export function ModulesPage({ v, t, edit }: { v: Loaded<ModulesConfig>; t: T; edit: Edit }) {
  return <Resourced v={v} t={t}>{(d) => <Modules d={d} t={t} edit={edit} />}</Resourced>;
}

function Modules({ d, t, edit }: { d: ModulesConfig; t: T; edit: Edit }) {
  const live = { enabled: d.enabled.tenant ?? d.enabled.pack, paused: d.paused.tenant, shadow: d.shadow.tenant };
  const enabled = (edit.draft[ENABLED] as string[] | undefined) ?? live.enabled;
  const paused = (edit.draft[PAUSED] as string[] | undefined) ?? live.paused;
  const shadow = (edit.draft[SHADOW] as string[] | undefined) ?? live.shadow;
  const disabled = !edit.connected;
  const label = (id: string) => d.modules.find((m) => m.id === id)?.label ?? id;
  // A list goes to the draft unless it is the live value again (then the key leaves the draft).
  const put = (key: string, next: string[], current: string[]) => edit.set(key, same(next, current) ? undefined : next);

  const toggle = (id: string) => {
    const next = enabled.includes(id) ? enabled.filter((x) => x !== id) : d.modules.map((m) => m.id).filter((x) => x === id || enabled.includes(x));
    put(ENABLED, next, live.enabled);
  };
  const choose = (id: string, s: State) => {
    put(PAUSED, s === 'paused' ? [...new Set([...paused, id])] : paused.filter((x) => x !== id), live.paused);
    put(SHADOW, s === 'shadow' ? [...new Set([...shadow, id])] : shadow.filter((x) => x !== id), live.shadow);
  };

  return (
    <div className="modules">
      {disabled && (
        <p className="card note" role="note" data-state="read-only">
          {t('settings.read_only', { endpoint: DRAFT_ENDPOINT })}
        </p>
      )}
      <div className="module-grid">
        {d.modules.map((m) => {
          const on = enabled.includes(m.id);
          const missing = m.needs.filter((n) => !enabled.includes(n));
          const warn = !on ? t('modules.off') : missing.length ? t('modules.needs', { modules: missing.map(label).join(', ') }) : null;
          return (
            <article key={m.id} className={`card module${on ? '' : ' off'}`} data-module={m.id}>
              <div className="module-head">
                <div>
                  <h2>
                    {m.label} {ENABLED in edit.draft && on !== live.enabled.includes(m.id) && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
                  </h2>
                  <SupportName name={`${m.id} ${m.version}`} t={t} />
                </div>
                <button type="button" role="switch" className="switch" aria-checked={on} aria-label={m.label} disabled={disabled} onClick={() => toggle(m.id)} />
              </div>
              {m.description && <p>{m.description}</p>}
              <span className="range">{t('modules.provides', { entities: m.provides.entities, pages: m.provides.pages, automations: m.provides.automations })}</span>
              {warn && <p className={`warn${on ? ' needs' : ''}`}>{warn}</p>}
            </article>
          );
        })}
      </div>
      <section className="card automations">
        <h2>{t('modules.automations')}</h2>
        <ul>
          {d.automations.map((a) => {
            const locked = d.paused.platform.includes(a.id) ? 'modules.locked.paused' : d.shadow.platform.includes(a.id) ? 'modules.locked.shadow' : a.mode === 'shadow' ? 'modules.locked.pack_shadow' : null;
            const moduleOff = a.module !== null && !enabled.includes(a.module);
            const state: State = paused.includes(a.id) ? 'paused' : shadow.includes(a.id) ? 'shadow' : 'on';
            const drafted = (PAUSED in edit.draft || SHADOW in edit.draft) && state !== (live.paused.includes(a.id) ? 'paused' : live.shadow.includes(a.id) ? 'shadow' : 'on');
            return (
              <li key={a.id} data-automation={a.id}>
                <div>
                  <b>
                    {a.label} {drafted && <span className="tag draft-tag">{t('settings.draft_badge')}</span>}
                  </b>
                  {a.description && <span className="range">{a.description}</span>}
                  <SupportName name={a.id} t={t} />
                </div>
                {locked ? (
                  <span className="chip locked">{t(locked as Key)}</span>
                ) : moduleOff ? (
                  <span className="chip">{t('modules.stopped', { module: label(a.module ?? '') })}</span>
                ) : (
                  <div className="segmented" role="group" aria-label={t('modules.state_of', { name: a.label })}>
                    {STATES.map((s) => (
                      <button key={s} type="button" aria-pressed={s === state} disabled={disabled} onClick={() => choose(a.id, s)}>
                        {t(STATE_KEY[s])}
                      </button>
                    ))}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      </section>
    </div>
  );
}
