import { useRef, useState } from 'react';
import { call, why } from '../draft';
import type { Key, T } from '../i18n';
import type { Loaded } from '../source';
import { refused, Resourced, SupportName } from './state';
import type { TenantList } from './tenants';

/** One pack as `GET /v1/platform/packs` names it (crates/server/src/platform/packs.rs, ADR 029): a pack declares no
 *  version, so what tells two apart is the digest of its files. `origin`: `built-in`, or the name of its folder. */
export type PackEntry = { id: string; origin: string; digest: string };
/** `candidates` is null when this server has no place for a next version (`AP_PACKS_CANDIDATE_PATH` unset). */
export type Packs = { contract: number; items: PackEntry[]; candidates: PackEntry[] | null };
/** `GET /v1/platform/packs/{id}/dry-run?tenant=`: what the candidate would do to one agency's stored changes. It
 *  writes nothing. Each finding has a kind and a reason (`code`, `params`). */
export type DryRun = {
  pack: string; tenant: string; current: PackEntry; candidate: PackEntry;
  findings: { kind: string; code: string; params: Record<string, unknown> }[];
};

const FINDING: Record<string, Key> = {
  'upgrade.key_removed': 'versions.finding.key_removed',
  'upgrade.not_settable': 'versions.finding.not_settable',
  'upgrade.now_secret': 'versions.finding.now_secret',
  'upgrade.out_of_range': 'versions.finding.out_of_range',
  'upgrade.value_refused': 'versions.finding.value_refused',
  'upgrade.default_changed': 'versions.finding.default_changed',
  'upgrade.targeted_changed': 'versions.finding.targeted_changed',
  'upgrade.overlay_stale': 'versions.finding.overlay_stale',
  'upgrade.overlay_refused': 'versions.finding.overlay_refused',
};
const LEVEL: Record<string, Key> = { unit: 'versions.level.unit', unpublished: 'versions.level.unpublished' };
const REFUSAL: Record<string, Key> = {
  'platform.unknown_tenant': 'versions.refused.unknown_tenant',
  'platform.pack_not_run': 'versions.refused.pack_not_run',
  'platform.unknown_pack': 'versions.refused.unknown_pack',
  'platform.no_candidates': 'versions.refused.unknown_pack',
};
const short = (digest: string) => digest.replace(/^sha256:/, '').slice(0, 12);

/** The packs this server runs, each with the next version waiting beside it, and the try of a next version on one
 *  agency, which changes nothing. Moving an agency has no endpoint: the page says so and offers no button. */
export function PacksPage({ v, list, t, token }: { v: Loaded<Packs>; list: Loaded<TenantList>; t: T; token: string | undefined }) {
  return (
    <Resourced v={v} t={t}>
      {(d) => {
        const next = (id: string) => d.candidates?.find((c) => c.id === id);
        const fresh = (d.candidates ?? []).filter((c) => !d.items.some((p) => p.id === c.id));
        // the server tries a next version only on a built-in pack: every agency runs it
        const triable = d.items.filter((p) => p.origin === 'built-in' && next(p.id));
        return (
          <div className="packs">
            <p className="muted">{t('versions.note')}</p>
            <p data-testid="contract">{t('versions.contract', { n: d.contract })}</p>
            {d.candidates === null && <p className="card note" data-state="no-candidates">{t('versions.no_candidates')}</p>}
            {d.items.map((p) => {
              const c = next(p.id);
              return (
                <section key={p.id} className="card" data-pack={p.id}>
                  <h2>{p.id}</h2>
                  <p>{p.origin === 'built-in' ? t('versions.built_in') : t('versions.from', { folder: p.origin })}</p>
                  <p data-next={c ? (c.digest === p.digest ? 'same' : 'new') : 'none'}>
                    {!c ? t('versions.none_waiting') : c.digest === p.digest ? t('versions.same_waiting') : t('versions.new_waiting')}
                  </p>
                  <SupportName name={c && c.digest !== p.digest ? `${short(p.digest)} → ${short(c.digest)}` : short(p.digest)} t={t} />
                </section>
              );
            })}
            {fresh.length > 0 && (
              <section className="card" data-section="fresh">
                <h2>{t('versions.fresh')}</h2>
                {fresh.map((c) => <p key={c.id}>{c.id}</p>)}
              </section>
            )}
            {triable.length > 0 && <TryMove packs={triable} list={list} t={t} token={token} />}
          </div>
        );
      }}
    </Resourced>
  );
}

type Tried = { state: 'idle' } | { state: 'asking' } | { state: 'ok'; run: DryRun } | { state: 'error'; message: string; status?: number; code?: string };

function TryMove({ packs, list, t, token }: { packs: PackEntry[]; list: Loaded<TenantList>; t: T; token: string | undefined }) {
  const agencies = list.state === 'ok' ? list.data.items : [];
  const [agency, setAgency] = useState('');
  const [pack, setPack] = useState(packs[0].id);
  const [tried, setTried] = useState<Tried>({ state: 'idle' });
  const chosen = agency || agencies[0]?.id || '';
  // the question an answer is for: a new choice or a new try makes an earlier answer one nobody asked any more
  const asked = useRef(0);
  const pick = (f: () => void) => (f(), (asked.current += 1), setTried({ state: 'idle' }));
  const tryIt = async () => {
    const n = (asked.current += 1);
    setTried({ state: 'asking' });
    const shown = (x: Tried) => n === asked.current && setTried(x);
    try {
      shown({ state: 'ok', run: (await call('GET', `/v1/platform/packs/${encodeURIComponent(pack)}/dry-run?tenant=${encodeURIComponent(chosen)}`, token, '')) as DryRun });
    } catch (e) {
      shown(why(e));
    }
  };
  return (
    <section className="card" data-section="try" aria-label={t('versions.try.title')}>
      <h2>{t('versions.try.title')}</h2>
      <p className="muted">{t('versions.try.note')}</p>
      <label>
        {t('versions.try.agency')}
        <select value={chosen} onChange={(e) => pick(() => setAgency(e.target.value))} disabled={!agencies.length}>
          {agencies.map((a) => <option key={a.id} value={a.id}>{a.name}</option>)}
        </select>
      </label>
      {packs.length > 1 && (
        <label>
          {t('versions.try.pack')}
          <select value={pack} onChange={(e) => pick(() => setPack(e.target.value))}>
            {packs.map((p) => <option key={p.id} value={p.id}>{p.id}</option>)}
          </select>
        </label>
      )}
      <p><button type="button" className="btn" onClick={tryIt} disabled={!chosen || tried.state === 'asking'}>{t('versions.try.go')}</button></p>
      {tried.state === 'asking' && <p className="muted" role="status">{t('state.loading')}</p>}
      {tried.state === 'error' && (
        <p className="error" role="alert">{tried.code && REFUSAL[tried.code] ? t(REFUSAL[tried.code]) : refused(tried, t)}</p>
      )}
      {tried.state === 'ok' && (
        <div data-testid="findings" data-count={tried.run.findings.length}>
          {tried.run.findings.length === 0 ? (
            <p className="ok">{t('versions.try.nothing')}</p>
          ) : (
            tried.run.findings.map((f, i) => {
              const p = f.params;
              const level = LEVEL[String(p.level ?? '')];
              const name = String(p.key ?? p.path ?? '');
              return (
                <div key={i} className={`finding kind-${f.kind}`} data-kind={f.kind}>
                  <p>
                    {FINDING[f.code] ? t(FINDING[f.code], { min: String(p.min ?? ''), max: String(p.max ?? '') }) : t('versions.finding.other')}
                    {level && ` ${t(level)}`}
                  </p>
                  <SupportName name={[name, f.code, p.cause].filter(Boolean).join(' · ')} t={t} />
                </div>
              );
            })
          )}
          <p className="muted">{t('versions.try.no_move')}</p>
        </div>
      )}
    </section>
  );
}
