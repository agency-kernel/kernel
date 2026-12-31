// The agency's settings: every config key the tenant may set, as the settings API serves it (label in the reader's
// locale, effective value, the layer it comes from, bounds, options, and whether this person may change it). Each key
// is edited with the widget its type calls for; changes are previewed on the server (dry run) and every refusal is
// shown at its key. The block holds no rule, bound or role of its own: the API decides all of it.
import { useEffect, useMemo, useRef, useState } from 'react';
import { createPreview, formatValue, interpolate, isDurationUnit, readable, stored, storedText, unitName, unitsFrom, type DurationUnit, type PreviewState, type RecordsApi, type SettingItem, type Settings, type WriteOutcome } from '@s4/runtime';
import { readTick, useHoldPopups, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import type { ReasonCode } from '@s4/schema';

/** A value in words (`word.<value>`); a paired one (`coordinator:remote`) part by part. A part without a word stays. */
const worded = (ctx: RenderCtx, v: string) => v.split(':').map((part) => ctx.s(`word.${part}`, part)).join(' · ');
/** An allowed value's label: the API sends the values only; their labels are the key's own platform string, else the
 *  value's words. */
const optionLabel = (ctx: RenderCtx, it: SettingItem, v: string) => ctx.s(`settings.option.${it.key}.${v}`, worded(ctx, v));

/** A value as the user reads it (a list joined, an unset value as a dash). */
function shown(ctx: RenderCtx, it: SettingItem, v: unknown): string {
  if (v === null || v === undefined || v === '') return '—';
  // G-PCL-30: a duration in the unit people read (7 days, not 10080 minutes)
  if (it.type === 'int' && isDurationUnit(it.unit) && typeof v === 'number') return storedText(v, it.unit, ctx.locale);
  if (Array.isArray(v)) return v.map((x) => (it.type === 'date_list' ? formatValue(x, 'date', ctx.locale) : optionLabel(ctx, it, String(x)))).join(', ') || '—';
  return it.options.some((o) => o.value === String(v)) ? optionLabel(ctx, it, String(v)) : formatValue(v, undefined, ctx.locale);
}

let zones: string[] | null = null;
/** The IANA zones the browser knows (the server checks the value; this only lists choices). */
function timeZones(current: unknown): string[] {
  zones ??= typeof (Intl as any).supportedValuesOf === 'function' ? ((Intl as any).supportedValuesOf('timeZone') as string[]) : [];
  return typeof current === 'string' && current && !zones.includes(current) ? [current, ...zones] : zones;
}

/** The types edited with a widget (any type with options is a select); every other type is shown, not edited. */
const WIDGET_TYPES = ['int', 'time_zone', 'time_of_day', 'date_list', 'text', 'https_url'];

/** The widget a key's type calls for. */
function Widget({ ctx, it, value, set, id, err, disabled }: { ctx: RenderCtx; it: SettingItem; value: unknown; set: (v: unknown) => void; id: string; err?: string; disabled: boolean }) {
  const common = { id, disabled, 'aria-invalid': err ? true : undefined, 'aria-describedby': err ? `${id}-err` : undefined };
  if (it.options.length && it.type.endsWith('_list')) return <Choices ctx={ctx} it={it} value={Array.isArray(value) ? value.map(String) : []} set={set} common={common} />;
  if (it.options.length)
    return (
      <select {...common} value={value == null ? '' : String(value)} onChange={(e) => set(e.target.value)}>
        {value == null && <option value="">—</option>}
        {it.options.map((o) => (
          <option key={o.value} value={o.value}>
            {optionLabel(ctx, it, o.value)}
          </option>
        ))}
      </select>
    );
  switch (it.type) {
    case 'int':
      if (isDurationUnit(it.unit)) return <DurationInput ctx={ctx} it={it} unit={it.unit} value={value} set={set} common={common} />;
      return (
        <input
          {...common}
          type="number"
          inputMode="numeric"
          step={1}
          min={it.min ?? undefined}
          max={it.max ?? undefined}
          value={value == null ? '' : String(value)}
          onChange={(e) => set(e.target.value === '' ? EMPTY : Number(e.target.value))}
        />
      );
    case 'time_zone':
      return (
        <select {...common} value={value == null ? '' : String(value)} onChange={(e) => set(e.target.value)}>
          {timeZones(value).map((z) => (
            <option key={z} value={z}>
              {z}
            </option>
          ))}
        </select>
      );
    case 'time_of_day':
      return <input {...common} type="time" value={value == null ? '' : String(value)} onChange={(e) => set(e.target.value)} />;
    case 'date_list':
      return <DateList {...common} value={Array.isArray(value) ? (value as string[]) : []} set={set} />;
    case 'text':
      return <input {...common} type="text" value={value == null ? '' : String(value)} onChange={(e) => set(e.target.value)} />;
    case 'https_url':
      return <input {...common} type="url" inputMode="url" value={value == null ? '' : String(value)} onChange={(e) => set(e.target.value)} />;
    default:
      return null;
  }
}

/** Past this many choices they are folded under what is chosen. */
const FOLD = 8;
/** Several of a key's allowed values, each a box to tick. Some keys run in their order: a value keeps its place, one
 *  ticked goes last, and with two or more the order is said. */
function Choices({ ctx, it, value, set, common }: { ctx: RenderCtx; it: SettingItem; value: string[]; set: (v: unknown) => void; common: { id: string; disabled: boolean; 'aria-describedby'?: string } }) {
  const chosen = value.map((v) => optionLabel(ctx, it, v)).join(', ') || '—';
  const boxes = (
    <span className="ff-choices">
      {it.options.map((o) => (
        <label key={o.value} className="ff-choice">
          <input type="checkbox" value={o.value} disabled={common.disabled} checked={value.includes(o.value)} onChange={(e) => set(e.target.checked ? [...value, o.value] : value.filter((v) => v !== o.value))} />
          {optionLabel(ctx, it, o.value)}
        </label>
      ))}
    </span>
  );
  return (
    <div id={common.id} role="group" aria-label={it.label} aria-describedby={common['aria-describedby']} data-choices>
      {it.options.length > FOLD ? <details><summary>{chosen}</summary>{boxes}</details> : boxes}
      {it.options.length <= FOLD && value.length > 1 && <span className="meta" data-order>{interpolate(ctx.s('settings.in_order', 'In this order: {value}'), { value: chosen })}</span>}
    </div>
  );
}

/** G-PCL-30: a duration entered as an amount and a unit (the key's own or a larger one), stored in the key's unit.
 *  It opens in the unit the value reads best in; the bounds are the key's, in the unit chosen. */
function DurationInput({ ctx, it, unit, value, set, common }: { ctx: RenderCtx; it: SettingItem; unit: DurationUnit; value: unknown; set: (v: unknown) => void; common: Record<string, unknown> & { id: string; disabled: boolean } }) {
  const n = typeof value === 'number' ? value : null;
  const [shownUnit, setShownUnit] = useState<DurationUnit>(() => (n === null ? unit : readable(n, unit).unit));
  // What is being typed, kept as typed while the value is this field's own: "1.0" is not redrawn as "1" under the
  // caret (rev9 #258). A value from elsewhere (Undo, reset, a reload) is drawn anew, in the unit it reads best in.
  const [draft, setDraft] = useState<string | null>(null);
  const mine = useRef<unknown>(value);
  useEffect(() => {
    if (Object.is(value, mine.current)) return;
    mine.current = value;
    setDraft(null);
    setShownUnit(typeof value === 'number' ? readable(value, unit).unit : unit);
  }, [value, unit]);
  const own = (v: unknown) => ((mine.current = v), set(v));
  const per = stored(1, shownUnit, unit);
  const amount = n === null ? '' : String(Number.isInteger(n / per) ? n / per : Math.round((n / per) * 100) / 100);
  return (
    <span className="duration-input">
      <input
        {...common}
        type="number"
        inputMode="decimal"
        step="any"
        min={it.min == null ? undefined : Math.ceil(it.min / per)}
        max={it.max == null ? undefined : Math.floor(it.max / per)}
        value={draft ?? (value === EMPTY ? '' : amount)}
        onChange={(e) => (setDraft(e.target.value), own(e.target.value === '' ? EMPTY : stored(Number(e.target.value), shownUnit, unit)))}
        onBlur={() => setDraft(null)}
      />
      <select
        aria-label={interpolate(ctx.s('settings.duration_unit', 'Unit: {label}'), { label: it.label })}
        disabled={common.disabled}
        value={shownUnit}
        onChange={(e) => {
          const u = e.target.value as DurationUnit;
          setShownUnit(u);
          // the amount typed stays: 7 days becomes 7 hours
          if (n !== null) own(stored(draft !== null && draft !== '' ? Number(draft) : n / per, u, unit));
        }}
      >
        {unitsFrom(unit).map((u) => (
          <option key={u} value={u}>
            {unitName(u, ctx.locale)}
          </option>
        ))}
      </select>
    </span>
  );
}

/** A list of dates: one date input per entry, remove each, add one. */
function DateList({ id, value, set, disabled, ...aria }: { id: string; value: string[]; set: (v: unknown) => void; disabled: boolean; 'aria-invalid'?: boolean; 'aria-describedby'?: string }) {
  return (
    <ul className="date-list" id={id} role="list" {...aria}>
      {value.map((d, i) => (
        <li key={i}>
          <input type="date" disabled={disabled} aria-label={`${i + 1}`} value={d} onChange={(e) => set(value.map((x, j) => (j === i ? e.target.value : x)))} />
          {!disabled && (
            <button type="button" className="btn" aria-label={`− ${d}`} onClick={() => set(value.filter((_, j) => j !== i))}>
              −
            </button>
          )}
        </li>
      ))}
      {!disabled && (
        <li>
          <button type="button" className="btn" data-add onClick={() => set([...value, ''])}>
            +
          </button>
        </li>
      )}
    </ul>
  );
}

/** An emptied field: shown empty, never sent (an empty value is no value; `null` is "back to the default"). */
const EMPTY = '';
/** What a change sends: every changed key except emptied fields. */
const bodyOf = (changed: Record<string, unknown>) => Object.fromEntries(Object.entries(changed).filter(([, v]) => v !== EMPTY));

/**
 * An answer saying the settings moved under this person: a stale version, a changed key the agency may no longer set
 * (gone from the list), or edit access withdrawn. Each is answered by reading them again, which drops what can no
 * longer be saved.
 */
const settingsMoved = (r: { ok: boolean; conflict?: boolean; errors?: ReasonCode[]; error?: ReasonCode }, changed: Record<string, unknown>) =>
  !r.ok && (r.conflict || (r.errors ?? [r.error!]).some((e) => (e.code === 'config.not_tenant_scoped' && e.params.key in changed) || e.code.startsWith('access.')));

const outcomeOf = (r: { ok: boolean; error?: ReasonCode; errors?: ReasonCode[] }): WriteOutcome => (r.ok ? { ok: true } : { ok: false, error: r.error!, errors: r.errors });

export const SettingsBlock = ({ node, ctx }: NodeProps) => {
  const p = node.props;
  const api = ctx.api as unknown as RecordsApi;
  const [settings, setSettings] = useState<Settings | null>(null);
  const [loadError, setLoadError] = useState<ReasonCode | null>(null);
  const [changed, setChanged] = useState<Record<string, unknown>>({});
  useHoldPopups(Object.keys(changed).length > 0); // ADR 036: no popup over unsaved input
  const [outcome, setOutcome] = useState<WriteOutcome | null>(null);
  const [state, setState] = useState<PreviewState>('idle');
  const [notice, setNotice] = useState<'saved' | 'conflict' | null>(null);
  /** Changed keys whose stored value moved since this person started changing them: the value now stored. */
  const [moved, setMoved] = useState<Record<string, unknown>>({});
  const [saving, setSaving] = useState(false);
  // The latest read and changes, kept in step with every edit (handlers and answers read these, never a render's copy).
  const latest = useRef<{ settings: Settings | null; changed: Record<string, unknown>; moved: Record<string, unknown>; saving: boolean }>({ settings: null, changed: {}, moved: {}, saving: false });
  /** Bumped by every edit, preview call and save: an answer acts only if its call is still the latest. */
  const calls = useRef(0);
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => void (gone.current = true);
  }, []);

  /**
   * Read the settings again. What the user changed and has not saved stays on top, with the value now stored beside
   * it when that moved (someone else saved it); a changed key no longer listed or no longer editable is dropped, as
   * the API would refuse it on every save.
   */
  const load = async () => {
    const r = await api.settings(p.query);
    if (gone.current) return;
    if ('error' in r) return setLoadError(r.error);
    const cur = latest.current;
    const before = new Map((cur.settings?.items ?? []).map((i) => [i.key, i.value]));
    const now = new Map(r.settings.items.map((i) => [i.key, i]));
    cur.changed = Object.fromEntries(Object.entries(cur.changed).filter(([k]) => now.get(k)?.can_edit === true));
    const moved = { ...cur.moved };
    for (const k of Object.keys(moved)) if (!(k in cur.changed)) delete moved[k];
    for (const k of Object.keys(cur.changed)) if (before.has(k) && JSON.stringify(before.get(k)) !== JSON.stringify(now.get(k)!.value)) moved[k] = now.get(k)!.value;
    cur.moved = moved;
    cur.settings = r.settings;
    setChanged(cur.changed);
    setMoved(moved);
    setSettings(r.settings);
    setLoadError(null);
  };
  useEffect(() => void load(), [p.query, readTick(ctx)]);

  const preview = useMemo(
    () =>
      createPreview<Record<string, unknown>>({
        run: async (values) => {
          const mine = ++calls.current;
          const r = await api.patchSettings({ version: latest.current.settings?.version ?? 0, values }, { dryRun: true });
          // A later edit, preview or save has the say: this answer acts on nothing (a dry run held behind a save's
          // lock answers stale after that save; it must not turn "Saved" into a conflict).
          if (mine !== calls.current || gone.current) return outcomeOf(r);
          if (settingsMoved(r, latest.current.changed)) {
            // Stale: read the settings again (this person's changes stay on top, what moved shown beside them), say
            // why, and preview again on the new version so the stale answer clears.
            setNotice('conflict');
            await load();
            if (mine === calls.current && !gone.current && Object.keys(bodyOf(latest.current.changed)).length) preview.schedule(bodyOf(latest.current.changed));
          }
          return outcomeOf(r);
        },
        onState: (st, out) => {
          setState(st);
          if (out) setOutcome(out);
        },
      }),
    [ctx.api],
  );
  useEffect(() => {
    preview.resume();
    return () => preview.dispose();
  }, [preview]);

  const change = (key: string, v: unknown) => {
    const cur = latest.current;
    calls.current++;
    cur.changed = { ...cur.changed, [key]: v };
    setChanged(cur.changed);
    setNotice(null);
    const body = bodyOf(cur.changed);
    if (Object.keys(body).length) preview.schedule(body);
    else idle();
  };
  const idle = () => {
    calls.current++;
    preview.supersede();
    setOutcome(null);
    setState('idle');
  };

  const save = async () => {
    const cur = latest.current;
    const sent = bodyOf(cur.changed);
    if (!Object.keys(sent).length || cur.saving) return; // one save at a time (a double click is not a conflict)
    cur.saving = true;
    setSaving(true);
    calls.current++;
    preview.supersede();
    setState('pending');
    const r = await api.patchSettings({ version: cur.settings?.version ?? 0, values: sent });
    cur.saving = false;
    if (gone.current) return;
    setSaving(false);
    if (!r.ok) {
      if (settingsMoved(r, cur.changed)) {
        // Someone changed the settings since they were read: read them again, this person's changes on top and
        // the value now stored beside each one that moved.
        setNotice('conflict');
        setOutcome(null);
        setState('idle');
        return void load();
      }
      setOutcome(outcomeOf(r));
      return setState('refused');
    }
    // Saved: what changed since the write was sent stays changed (and is previewed); the rest is now stored.
    cur.changed = Object.fromEntries(Object.entries(cur.changed).filter(([k, v]) => !(k in sent) || JSON.stringify(v) !== JSON.stringify(sent[k])));
    cur.moved = Object.fromEntries(Object.entries(cur.moved).filter(([k]) => k in cur.changed));
    setChanged(cur.changed);
    setMoved(cur.moved);
    setOutcome(null);
    const rest = bodyOf(cur.changed);
    setState(Object.keys(rest).length ? 'pending' : 'ok');
    setNotice('saved');
    if (r.settings) {
      cur.settings = r.settings;
      setSettings(r.settings);
    } else await load();
    if (Object.keys(rest).length) preview.schedule(rest);
    ctx.refresh?.();
  };

  const items = settings?.items ?? [];
  const labelOf = (key: string) => items.find((i) => i.key === key)?.label ?? key;
  const text = (e: ReasonCode) => interpolate(ctx.s(`reason.${e.code}`, e.code), { ...e.params, ...(e.params.key ? { key: labelOf(e.params.key) } : {}) });
  // Every refusal of the answer at the key it names (several at one key joined), the rest at the top.
  const errors: Record<string, string> = {};
  const formErrors: string[] = [];
  if (outcome && !outcome.ok)
    for (const e of outcome.errors?.length ? outcome.errors : [outcome.error]) {
      const k = e.params.key;
      if (k && k in latest.current.changed) errors[k] = errors[k] ? `${errors[k]} ${text(e)}` : text(e);
      else formErrors.push(text(e));
    }
  const dirty = Object.keys(bodyOf(changed)).length > 0;
  const title = p.title ?? ctx.s('settings.title', 'Settings');

  return (
    <form className="block form settings" aria-label={title} data-node={node.id} data-preview={state} aria-busy={!settings && !loadError ? true : undefined} noValidate onSubmit={(e) => (e.preventDefault(), save())}>
      <h2>{title}</h2>
      {loadError && (
        <p role="alert" className="form-error">
          {text(loadError)}
        </p>
      )}
      {notice && (
        <p role="status" className="settings-notice" data-notice={notice}>
          {ctx.s(`settings.${notice}`, notice)}
        </p>
      )}
      {formErrors.length > 0 && (
        <ul role="alert" className="form-error">
          {formErrors.map((t, i) => (
            <li key={i}>{t}</li>
          ))}
        </ul>
      )}
      <div className="settings-list">
        {items.map((it) => {
          const id = `${node.id}-${it.key.replace(/[^a-zA-Z0-9_-]/g, '-')}`;
          const isChanged = it.key in changed;
          const value = isChanged ? changed[it.key] : it.value;
          const resets = isChanged && changed[it.key] === null;
          const hasWidget = it.options.length > 0 || WIDGET_TYPES.includes(it.type);
          const source = resets ? 'default' : isChanged ? 'changed' : it.source;
          return (
            <div className="ff settings-item" key={it.key} data-key={it.key} data-source={source} data-can-edit={it.can_edit || undefined}>
              {/* a group of boxes is named by itself (its aria-label), not by a label's `for` */}
              {it.options.length > 0 && it.type.endsWith('_list') && !resets ? <span className="ff-label" aria-hidden="true">{it.label}</span> : <label htmlFor={id} className="ff-label">{it.label}</label>}
              {!hasWidget || resets ? (
                <output id={id}>{shown(ctx, it, resets ? it.default : value)}</output>
              ) : (
                <Widget ctx={ctx} it={it} id={id} value={value} err={errors[it.key]} disabled={!it.can_edit} set={(v) => change(it.key, v)} />
              )}
              <span className="settings-source">
                {ctx.s(`settings.source.${source}`, source)}
                {it.source === 'tenant' && !isChanged && <> · {interpolate(ctx.s('settings.default', 'Default: {value}'), { value: shown(ctx, it, it.default) })}</>}
              </span>
              {it.can_edit && it.source === 'tenant' && !resets && (
                <button type="button" className="btn" data-reset onClick={() => change(it.key, null)}>
                  {ctx.s('settings.reset', 'Use the default')}
                </button>
              )}
              {it.key in moved && (
                <span className="settings-moved" data-moved role="note">
                  {interpolate(ctx.s('settings.moved', 'Changed by someone else: now {value}'), { value: shown(ctx, it, moved[it.key]) })}
                </span>
              )}
              {isChanged && (
                <button type="button" className="btn" data-undo onClick={() => undo(it.key)}>
                  {ctx.s('settings.undo', 'Undo')}
                </button>
              )}
              {errors[it.key] && (
                <span id={`${id}-err`} className="ff-error" role="alert">
                  {errors[it.key]}
                </span>
              )}
            </div>
          );
        })}
      </div>
      <button type="submit" className="btn primary" disabled={!dirty || saving} aria-disabled={dirty && !saving ? undefined : true} aria-busy={saving || undefined}>
        {ctx.s('form.submit', 'Save')}
      </button>
    </form>
  );

  function undo(key: string) {
    const cur = latest.current;
    calls.current++;
    const { [key]: _, ...rest } = cur.changed;
    const { [key]: __, ...still } = cur.moved;
    cur.changed = rest;
    cur.moved = still;
    setChanged(rest);
    setMoved(still);
    const body = bodyOf(rest);
    if (Object.keys(body).length) preview.schedule(body);
    else idle();
  }
};
