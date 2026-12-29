// `form@1` and `form@2` on the records API, native: create, edit, or a blueprint command with its declared inputs. As
// the user edits, the write is previewed on the server (debounced, runtime `createPreview`) and each refusal it would
// get is shown at the field it names (an alert under the input), the rest at form level; the form holds no rule of
// its own. Submit runs the real write; on success the page's lists read again and `on_success` navigates. The same
// state rules as the web form (web/src/records-blocks.tsx RecordForm): one form state per record (`formKey`), edits
// win over a record arriving after them, a write answered after the user edited again does not overwrite the edit.
import { useEffect, useMemo, useRef, useState } from 'react';
import { View } from 'react-native';
import { createPreview, pickedName, fieldHelp, evalArgs, fieldOf, withDeviceZone, formValues, formFieldMeta, changedOwn, savedOver, tenantForm, formWrite, shutFields, savedAsIs, unanswered, writeFields, hiddenFields, sentFields, shortenHint, formKey, interpolate, refusalParams, visibleRefusals, writeBody, sentBody, drawnValues, shownFields, undrawn, type EntityMeta, type FieldState, type PreviewState, type RecordsApi, type WriteOutcome, createLocked, domId, repeatItem, savedText, type OnceWrite, followHint } from '@s4/runtime';
import { useFormRules, useHoldPopups, useToldValues, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { keptOptions, keptSave, sameAsKept, type KeptForm } from '@s4/runtime';
import { Btn, Card, ErrorState, H, Txt, useMeta, useRecords, useT } from '../kit.tsx';
import { useDrawerFoot } from '../../registry.tsx';
import { Input, RefPicker } from './inputs.tsx';
import { labelOf } from './logic.ts';
import { LookupInput } from './lookup.tsx';
import { yesNoValues } from '../../../../web/src/inputs/yes-no-logic.ts';
import { edited, missingWords, newEdit, otherAsked, otherOf, sourceOf } from '../../../../web/src/blocks/picker/logic.ts';

export function NativeRecordsForm(props: NodeProps) {
  return <RecordForm key={formKey(props.node.props, props.ctx.scope)} {...props} />;
}

function RecordForm({ node, ctx }: NodeProps) {
  const rec = useRecords({ query: node.props.record?.query, args: node.props.record?.args }, ctx);
  const src = rec.res.rows[0];
  // Kept from one draw to the next; the preview below follows `served`, which a record read again does not change.
  const served = useMeta(ctx, undefined, node.props.entity);
  const { p, meta } = useMemo(() => tenantForm(node.props, served, src), [node.props, served, src]);
  const given = formValues(p.values, { ...ctx.scope, row: src });
  const latest = useRef(newEdit(given));
  const [typedValues, setValues] = useState<Record<string, any>>(() => ({ ...given }));
  const [labels, setLabels] = useState<Record<string, string>>({});
  const [loadedFor, setLoadedFor] = useState<string | null>(null);
  const [touched, setTouched] = useState<ReadonlySet<string>>(new Set());
  const [submitted, setSubmitted] = useState(false);
  const [outcome, setOutcome] = useState<WriteOutcome | null>(null);
  const [state, setState] = useState<PreviewState>('idle');
  // k-offline-queue: the last save is kept on this phone, to be sent when the network is back
  const [waiting, setWaiting] = useState(false);
  /** The write went through and nothing changed since (a preview's `ok` saves nothing). */
  const [saved, setSaved] = useState(false);
  // and which write that is, with what it sent: a later save replaces it, the same save again sends nothing
  const kept = useRef<{ key: string; body: string } | null>(null);
  /** Where a create stands (`createLocked`): the ref answers a second press before the page is drawn again. */
  const [once, setOnce] = useState<OnceWrite>('ready');
  const sending = useRef<OnceWrite>('ready');
  const standsAt = (w: OnceWrite) => {
    sending.current = w;
    setOnce(w);
  };
  useEffect(() => {
    if (src && loadedFor !== String(src.id)) {
      const cur = latest.current;
      const merged = { ...Object.fromEntries(Object.entries(src).filter(([k]) => k !== 'can')), ...Object.fromEntries([...cur.touched].map((k) => [k, cur.values[k]])) };
      cur.values = merged;
      setValues(merged);
      stored.current = src;
      setLoadedFor(String(src.id));
    }
  }, [src]);
  // k-reader-time-zone: once the record and its fields are known, a time zone field it holds none for starts with the
  // device's zone, for the person to save or change; only on their own record (the row's `self_update` flag), never
  // on someone else's, whose zone the device does not know (rev7 kmob #197).
  const zoned = useRef(false);
  useEffect(() => {
    if (p.mode !== 'edit' || !loadedFor || !meta || zoned.current) return;
    if (src?.can?.[`${p.entity}.self_update`] !== true) return;
    zoned.current = true;
    const cur = latest.current;
    const next = withDeviceZone(cur.values, p.layout.flatMap((g: any) => g.fields.map(fieldOf)), meta);
    if (Object.keys(next).some((k) => next[k] !== cur.values[k])) {
      cur.values = next;
      setValues(next);
    }
  }, [loadedFor, meta]);
  const all = p.layout.flatMap((g: any) => g.fields.map(fieldOf)) as string[];
  // G-PCW-20: yes/no fields as booleans, for the rules, the boxes and the write alike.
  const yesNo = (v: Record<string, any>, of = all) => yesNoValues(meta, p, of, v);
  const values = yesNo(typedValues);
  const zone = p.zone_field && src?.[p.zone_field] ? String(src[p.zone_field]) : undefined;
  // G89: a self-edit form (marked by the compiler) is enabled on the row's own flags and sends only the fields they open.
  const write = p.command && ctx.api.decide('command', p.command) ? formWrite(p, src) : null;
  // one form of a repeat (ADR 033): a create that went through is over, sending it again would make a second record
  const locked = createLocked(ctx.scope, p.mode, once);
  const enabled = write !== null && !locked;
  const extra = Object.keys(given).filter((k) => !all.includes(k));
  const fixed = yesNo(Object.fromEntries(extra.map((k) => [k, given[k]])), extra);
  // A field whose `show_if` does not hold over the form's values is not drawn (FormView), and a create does not send it.
  // ADR 033: which fields show, are required or read-only for the values at hand; a hidden or a locked one is not sent.
  const rules = useFormRules(meta, { ...values, ...fixed }, ctx.api as RecordsApi, p.mode === 'create' ? null : (src ?? {}), p.command, shutFields(p, write, all, src));
  /** What the form draws for the values typed: its rules' states and the values. */
  const drawnFor = (typed: Record<string, any>) => {
    const states = rules.of({ ...yesNo(typed), ...fixed });
    const v = drawnValues(yesNo(typed), states);
    return { states, v };
  };
  // What the server holds, for the answers of a self edit: the record as it was read into the form, then as saved.
  const stored = useRef<Record<string, unknown>>({});
  const answersOf = (v: Record<string, unknown>) => ({ values: { ...v, ...fixed }, stored: stored.current });
  const send = async (body: Record<string, unknown>, opts?: { dryRun?: boolean; replaces?: string }) => {
    const { states, v } = drawnFor(latest.current.values);
    const off = hiddenFields(p.layout, v);
    const empty = unanswered(meta, shownFields(all, states).filter((n) => !off.has(n)), states, v);
    const asIs = savedAsIs(p, body, { ...src, ...stored.current, version: latest.current.values.version } as Record<string, any>, empty);
    return asIs ?? (ctx.api as RecordsApi).command(p.command, evalArgs(p.args, scope.current), body, opts);
  };
  const bodyOf = (typed: Record<string, any>) => {
    const { states, v } = drawnFor(typed);
    const body = writeBody(meta, p.command, p.mode, writeFields(p, write, [...sentFields(p.mode, all, hiddenFields(p.layout, v)), ...Object.keys(fixed)], src, answersOf(v)), { ...v, ...fixed });
    return sentBody(changedOwn(body, p.mode, typed), states);
  };
  const scope = useRef(ctx.scope);
  scope.current = ctx.scope;
  const preview = useMemo(
    () =>
      createPreview<Record<string, unknown>>({
        run: (body) => send(body, { dryRun: true }),
        onState: (st, out) => {
          setState(st);
          if (out) setOutcome(out);
        },
      }),
    [p.command, ctx.api],
  );
  useEffect(() => {
    preview.resume();
    return () => preview.dispose();
  }, [preview]);
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => void (gone.current = true);
  }, []);
  useEffect(() => {
    if (enabled && meta && latest.current.touched.size > 0) preview.schedule(bodyOf(latest.current.values));
  }, [write !== null, served, loadedFor, rules.known]); // not when a refused create opens again: its reason stays
  const change = (n: string, v: any, label?: string, filled?: Record<string, unknown>, auto?: boolean) => {
    if (createLocked(scope.current, p.mode, sending.current)) return;
    const cur = latest.current;
    // With what the choice fills, and without the choices that depended on it (ADR 035).
    Object.assign(cur, edited(meta, cur, all, n, v, label, filled, auto));
    setValues(cur.values);
    setLabels(cur.labels);
    setTouched(cur.touched);
    setSaved(false);
    setWaiting(false);
    if (enabled && meta) preview.schedule(bodyOf(cur.values));
  };
  // "Other" was chosen: its words are asked for here (the server cannot tell it from no choice), never in a hidden field.
  const missing = (typed: Record<string, any>, names: Record<string, string>) => {
    const { states, v } = drawnFor(typed);
    const off = hiddenFields(p.layout, v);
    return missingWords(meta, shownFields(all, states).filter((n) => !off.has(n)), v, names);
  };
  useHoldPopups(latest.current.byHand.size > 0 && !saved); // ADR 036: no popup over unsaved input (not the form's own choices)
  const [underway, setSending] = useState(0); // saves on their way: the ring ends with the last
  const busy = underway > 0;
  const keptForm: KeptForm = {
    kept,
    gone: () => gone.current,
    body: () => bodyOf(latest.current.values),
    retry: () => (ctx.api as RecordsApi).sendKept?.(),
    waiting: (on) => (setWaiting(on), setSaved(on)),
    refused: (a) => (standsAt('ready'), setOutcome(a), setState('refused')),
    sent: (a, same) => {
      standsAt('made');
      const unchanged = same || createLocked(scope.current, p.mode, sending.current); // nothing is edited in a locked form
      ctx.refresh?.();
      // nothing edited since: saved, as online (its next page, else the form says it is saved); else what was edited
      // since is still to save
      setOutcome(unchanged ? a : null);
      setState(unchanged ? 'ok' : 'idle');
      setSaved(unchanged);
      if (unchanged && p.on_success) return ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, { ...ctx.scope, record: a.record }));
      // the form takes the record's new version, so its next save is not refused as stale
      if (p.mode !== 'create' && a.record?.version !== undefined) {
        latest.current.values = savedOver(latest.current.values, a.record);
        setValues(latest.current.values);
      }
    },
  };
  const submit = async () => {
    if (createLocked(scope.current, p.mode, sending.current)) return;
    preview.supersede();
    setSubmitted(true);
    if (missing(latest.current.values, latest.current.labels).length) return setState('refused');
    const sent = latest.current.values;
    // k-offline-queue: the save already kept on this phone, unchanged since: there is nothing to send again
    if (sameAsKept(keptForm, bodyOf(sent))) return;
    setState('pending');
    setSending((n) => n + 1);
    standsAt('sending');
    const r = await send(bodyOf(sent), keptOptions(keptForm))
      .catch((e: unknown) => {
        standsAt('ready'); // no answer: whoever typed it may try again
        throw e;
      })
      .finally(() => gone.current || setSending((n) => n - 1));
    if (gone.current) return;
    const editedSince = !createLocked(scope.current, p.mode, sending.current) && JSON.stringify(bodyOf(latest.current.values)) !== JSON.stringify(bodyOf(sent));
    // kept on this phone: a create of a repeat stays as it was sent until its answer (`keptForm`)
    if (keptSave(ctx.api as RecordsApi, r, bodyOf(sent), editedSince, keptForm)) return setState('idle');
    standsAt(r.ok ? 'made' : 'ready');
    if (!editedSince) {
      setOutcome(r);
      setState(r.ok ? 'ok' : 'refused');
      setSaved(r.ok);
    }
    if (!r.ok) return;
    stored.current = { ...stored.current, ...bodyOf(sent), ...r.record };
    ctx.refresh?.();
    if (p.on_success && !editedSince) return ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, { ...ctx.scope, record: r.record }));
    const cur = latest.current;
    if (p.mode !== 'create' && r.record?.version !== undefined) {
      cur.values = savedOver(cur.values, r.record);
      setValues(cur.values);
    }
    if (editedSince && enabled && meta) preview.schedule(bodyOf(cur.values));
  };
  // a form of a repeat that was read once stays: its save may have put the record out of the reader's sight
  if (rec.error && !(repeatItem(ctx.scope) && loadedFor)) return <Card><ErrorState ctx={ctx} error={rec.error} meta={meta} /></Card>;
  // no loading state: the form is usable while its record is on its way, and keeps edits made meanwhile (form-race)
  return <FormView sending={busy} node={{ ...node, props: p }} ctx={ctx} meta={meta} values={values} labels={labels} outcome={outcome} rules={rules.states} saved={saved} locked={locked} touched={touched} afterSubmit={submitted} state={state} waiting={waiting} enabled={enabled} zone={zone} stored={p.record ? (src ?? {}) : undefined} change={change} submit={submit} />;
}

/** The form as drawn from its state (no fetching, no writes): what the unit tests render from catalogue cases. */
export function FormView({ node, ctx, meta, values, labels, outcome, rules = {}, saved = false, locked = false, touched, afterSubmit, state, waiting, enabled, zone, stored, change, submit, sending }: { sending?: boolean; node: any; ctx: RenderCtx; meta: EntityMeta | null; values: Record<string, any>; labels: Record<string, string>; outcome: WriteOutcome | null; rules?: Record<string, FieldState>; saved?: boolean; locked?: boolean; touched: ReadonlySet<string>; afterSubmit: boolean; state: PreviewState; waiting?: boolean; enabled: boolean; zone?: string; stored?: Record<string, unknown>; change(n: string, v: any, label?: string, filled?: Record<string, unknown>, auto?: boolean): void; submit(): void }) {
  const p = node.props;
  const th = useT();
  // G-PCL-19: a pinned submit bar goes to the foot of the drawer the form is in (inline outside a drawer); the button
  // there presses this form's latest submit
  const submitLabel = p.submit_label ?? ctx.s('form.submit');
  const pin = useDrawerFoot(p.submit_bar === 'pinned');
  const press = useRef(submit);
  press.current = submit;
  const off = !enabled || state === 'pending';
  useEffect(() => {
    if (!pin) return;
    pin({ label: submitLabel, disabled: off, press: () => press.current() });
    return () => pin(null);
  }, [pin, submitLabel, off]);
  const all = p.layout.flatMap((g: any) => g.fields.map(fieldOf)) as string[];
  // A field whose `show_if` does not hold over the form's values is not drawn; a refusal at it shows above the form.
  const drawn = drawnValues(values, rules);
  const hidden = hiddenFields(p.layout, drawn);
  // the other forms of its repeat leave out what this one would leave in its record
  useToldValues(ctx, node.id, { layout: p.layout, mode: p.mode, meta, drawn, hidden, states: rules, stored });
  const text = (code: string, params: Record<string, string>) => interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? code), refusalParams(meta, p.command, params));
  const errors: Record<string, string> = {};
  const formErrors: string[] = [];
  const shown = shownFields(all, rules).filter((n) => !hidden.has(n));
  for (const r of visibleRefusals(outcome, shown, touched, afterSubmit)) {
    const t = text(r.error.code, r.error.params as Record<string, string>);
    if (r.field) errors[r.field] = errors[r.field] ? `${errors[r.field]} ${t}` : t;
    else formErrors.push(t);
  }
  if (afterSubmit) for (const k of missingWords(meta, shown, drawn, labels)) errors[k] ??= text('field.missing', { field: k });
  const item = repeatItem(ctx.scope);
  const title = item && p.item_title ? String(item[p.item_title] ?? '') : (p.title ?? '');
  const status = waiting ? null : savedText(item !== null, saved, touched.size > 0, afterSubmit); // while it waits on this phone, the form says that instead
  const uid = domId(node.id, ctx.scope);
  return (
    <Card>
      <View role="form" aria-label={title || node.id} testID={`node-${node.id}`} data-preview={state} style={{ gap: th.space(3) }}>
        {title ? <H level={2}>{title}</H> : null}
        {waiting ? (
          <View role="status" testID="form-waiting" style={{ backgroundColor: th.c('status.infoSoft'), padding: th.space(2) }}>
            <Txt style={{ color: th.c('status.onInfo'), fontSize: th.small }}>{ctx.s('form.offline_waiting')}</Txt>
          </View>
        ) : null}
        {formErrors.length > 0 ? (
          <View role="alert" testID="form-error">
            {formErrors.map((t, i) => (
              <Txt key={i} style={{ color: th.c('status.danger') }}>
                {t}
              </Txt>
            ))}
          </View>
        ) : null}
        {p.layout.map((g: any, gi: number) => shownFields(g.fields.map(fieldOf), rules).some((n) => !hidden.has(n)) && (
          <View key={gi} role="group" aria-label={g.group ?? undefined} style={{ gap: th.space(2) }}>
            {g.group ? <H level={3}>{g.group}</H> : null}
            {g.fields.filter((f: any) => !hidden.has(fieldOf(f))).map((f: any) => {
              const n = fieldOf(f);
              const rule = rules[n];
              if (rule?.visible === false) return null;
              const id = `${uid}-${n}`;
              const base = formFieldMeta(meta, p.command, n);
              const asked = otherAsked(meta, shown, drawn, labels, n);
              if (asked === false) return null;
              const m = base && (asked || rule?.required) ? { ...base, required: true, nullable: false } : base;
              const hint = followHint(rule) ?? shortenHint(m, drawn, stored, undrawn(all, hidden, rules));
              const set = (v: any, label?: string, filled?: Record<string, unknown>, auto?: boolean) => (rule?.read_only ? undefined : change(n, v, label, filled, auto));
              const label = typeof f === 'object' && f.label ? f.label : (m?.label ?? labelOf(ctx.doc.strings, meta, f));
              return (
                <View key={n} style={{ gap: th.space(1) }} testID={`ff-${n}`}>
                  <Txt style={{ fontWeight: '600', ...(errors[n] ? { color: th.t['field.invalid.label'] ?? th.c('status.danger') } : {}) }}>{`${label}${m?.required ? ' *' : ''}`}</Txt>
                  {/* read-only by a form rule: nothing inside takes a touch, and a change is dropped */}
                  <View aria-disabled={rule?.read_only || locked || undefined} pointerEvents={rule?.read_only || locked ? 'none' : 'auto'} testID={rule?.read_only ? `ff-read-only-${n}` : undefined}>
                    {typeof f === 'object' && f.picker ? (
                      <RefPicker m={m} f={f} id={id} form={node.id} ctx={ctx} value={drawn[n]} values={drawn} meta={meta} other={all.includes(otherOf(m) ?? '')} filling={!rule?.read_only && !otherAsked(meta, shown, drawn, labels, otherOf(m) ?? '') && (p.mode === 'create' || (sourceOf(m)?.depends.some((d) => d.on !== undefined && touched.has(d.on)) ?? false))} label={label} shown={pickedName(n, labels, values, m?.label_column, !!rule?.read_only, stored) || (otherOf(m) && values[otherOf(m)!] ? ctx.s('picker.other', 'Other') : undefined)} err={errors[n]} set={(v, l, filled, auto) => set(v, l ?? '', filled, auto)} />
                    ) : sourceOf(m)?.connector ? (
                      <LookupInput m={m!} n={n} id={id} ctx={ctx} label={label} value={drawn[n]} err={errors[n]} set={(v, filled) => set(v, undefined, filled)} />
                    ) : (
                      <Input m={m} f={f} id={id} label={label} value={drawn[n]} err={errors[n]} zone={zone} locale={ctx.locale} ctx={ctx} set={(v) => set(v)} />
                    )}
                  </View>
                  {fieldHelp(f) ? (
                    <View nativeID={`${id}-help`} testID={`ff-help-${n}`}>
                      <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{fieldHelp(f)}</Txt>
                    </View>
                  ) : null}
                  {hint ? (
                    <View testID={`ff-hint-${n}`}>
                      <Txt style={{ color: th.c('text.muted'), fontSize: th.small }}>{interpolate(ctx.s(hint.key, hint.text), hint.params)}</Txt>
                    </View>
                  ) : null}
                  {errors[n] ? (
                    <View role="alert" testID={`ff-error-${n}`}>
                      <Txt style={{ color: th.c('status.danger'), fontSize: th.small }}>{errors[n]}</Txt>
                    </View>
                  ) : null}
                </View>
              );
            })}
          </View>
        ))}
        {pin ? null : <Btn label={submitLabel} primary busy={sending} disabled={!enabled || state === 'pending'} onPress={submit} />}
        {item ? (
          <View role="status" testID="form-saved">
            <Txt style={{ fontSize: th.small }}>{status ? ctx.s(status) : ''}</Txt>
          </View>
        ) : null}
      </View>
    </Card>
  );
}
