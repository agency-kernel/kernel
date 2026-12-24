// `form@1` and `form@2` on the records API, native: create, edit, or a blueprint command with its declared inputs. As
// the user edits, the write is previewed on the server (debounced, runtime `createPreview`) and each refusal it would
// get is shown at the field it names (an alert under the input), the rest at form level; the form holds no rule of
// its own. Submit runs the real write; on success the page's lists read again and `on_success` navigates. The same
// state rules as the web form (web/src/records-blocks.tsx RecordForm): one form state per record (`formKey`), edits
// win over a record arriving after them, a write answered after the user edited again does not overwrite the edit.
import { useEffect, useMemo, useRef, useState } from 'react';
import { View } from 'react-native';
import { createPreview, evalArgs, fieldOf, formValues, formFieldMeta, formWrite, writeFields, hiddenFields, sentFields, shortenHint, formKey, interpolate, refusalParams, visibleRefusals, writeBody, sentBody, drawnValues, shownFields, undrawn, type EntityMeta, type FieldState, type PreviewState, type RecordsApi, type WriteOutcome } from '@s4/runtime';
import { useFormRules, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { Btn, Card, ErrorState, H, Txt, useMeta, useRecords, useT } from '../kit.tsx';
import { Input, RefPicker } from './inputs.tsx';
import { labelOf } from './logic.ts';
import { clearedBy, clearedValues, sourceOf } from '../../../../web/src/blocks/picker/logic.ts';

export function NativeRecordsForm(props: NodeProps) {
  return <RecordForm key={formKey(props.node.props, props.ctx.scope)} {...props} />;
}

function RecordForm({ node, ctx }: NodeProps) {
  const p = node.props;
  const meta = useMeta(ctx, undefined, p.entity);
  const rec = useRecords({ query: p.record?.query, args: p.record?.args }, ctx);
  const src = rec.res.rows[0];
  const given = formValues(p.values, { ...ctx.scope, row: src });
  const latest = useRef<{ values: Record<string, any>; touched: Set<string>; labels: Record<string, string> }>({ values: { ...given }, touched: new Set(), labels: {} });
  const [values, setValues] = useState<Record<string, any>>(() => ({ ...given }));
  const [labels, setLabels] = useState<Record<string, string>>({});
  const [loadedFor, setLoadedFor] = useState<string | null>(null);
  const [touched, setTouched] = useState<ReadonlySet<string>>(new Set());
  const [submitted, setSubmitted] = useState(false);
  const [outcome, setOutcome] = useState<WriteOutcome | null>(null);
  const [state, setState] = useState<PreviewState>('idle');
  useEffect(() => {
    if (src && loadedFor !== String(src.id)) {
      const cur = latest.current;
      const merged = { ...Object.fromEntries(Object.entries(src).filter(([k]) => k !== 'can')), ...Object.fromEntries([...cur.touched].map((k) => [k, cur.values[k]])) };
      cur.values = merged;
      setValues(merged);
      setLoadedFor(String(src.id));
    }
  }, [src]);
  const all = p.layout.flatMap((g: any) => g.fields.map(fieldOf)) as string[];
  const zone = p.zone_field && src?.[p.zone_field] ? String(src[p.zone_field]) : undefined;
  // G89: a self-edit form (compiled `self_update`) is enabled on the row's `_can.self_update` and sends only those fields.
  const write = p.command && ctx.api.decide('command', p.command) ? formWrite(p, src) : null;
  const enabled = write !== null;
  const fixed = Object.fromEntries(Object.entries(given).filter(([k]) => !all.includes(k)));
  // A field whose `show_if` does not hold over the form's values is not drawn (FormView), and a create does not send it.
  // ADR 033: which fields show, are required or read-only for the values at hand; a hidden or a locked one is not sent.
  const rules = useFormRules(meta, { ...values, ...fixed }, ctx.api as RecordsApi, p.mode === 'create' ? null : (src ?? {}));
  const bodyOf = (typed: Record<string, any>) => {
    const states = rules.of({ ...typed, ...fixed });
    const v = drawnValues(typed, states);
    const body = writeBody(meta, p.command, p.mode, writeFields(p, write, [...sentFields(p.mode, all, hiddenFields(p.layout, v)), ...Object.keys(fixed)]), { ...v, ...fixed });
    return sentBody(body, states);
  };
  const scope = useRef(ctx.scope);
  scope.current = ctx.scope;
  const preview = useMemo(
    () =>
      createPreview<Record<string, unknown>>({
        run: (body) => (ctx.api as RecordsApi).command(p.command, evalArgs(p.args, scope.current), body, { dryRun: true }),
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
  }, [enabled, meta, loadedFor, rules.known]);
  const change = (n: string, v: any, extra: Record<string, string> = {}) => {
    const cur = latest.current;
    // A choice that depends on this field is cleared with it, and sent so (ADR 035: the server never clears one).
    const cleared = v === cur.values[n] ? [] : clearedBy(meta, n, all);
    cur.values = { ...cur.values, [n]: v, ...clearedValues(meta, cleared) };
    cur.labels = { ...cur.labels, ...extra, ...Object.fromEntries(cleared.map((k) => [k, ''])) };
    cur.touched = new Set([...cur.touched, n, ...cleared]);
    setValues(cur.values);
    setLabels(cur.labels);
    setTouched(cur.touched);
    if (enabled && meta) preview.schedule(bodyOf(cur.values));
  };
  const submit = async () => {
    preview.supersede();
    setSubmitted(true);
    setState('pending');
    const sent = latest.current.values;
    const r = await (ctx.api as RecordsApi).command(p.command, evalArgs(p.args, scope.current), bodyOf(sent));
    if (gone.current) return;
    const editedSince = JSON.stringify(bodyOf(latest.current.values)) !== JSON.stringify(bodyOf(sent));
    if (!editedSince) {
      setOutcome(r);
      setState(r.ok ? 'ok' : 'refused');
    }
    if (!r.ok) return;
    ctx.refresh?.();
    if (p.on_success && !editedSince) return ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, { ...ctx.scope, record: r.record }));
    const cur = latest.current;
    if (p.mode !== 'create' && r.record?.version !== undefined) {
      cur.values = { ...cur.values, version: r.record.version };
      setValues(cur.values);
    }
    if (editedSince && enabled && meta) preview.schedule(bodyOf(cur.values));
  };
  if (rec.error) return <Card><ErrorState ctx={ctx} error={rec.error} meta={meta} /></Card>;
  // no loading state: the form is usable while its record is on its way, and keeps edits made meanwhile (form-race)
  return <FormView node={node} ctx={ctx} meta={meta} values={values} labels={labels} outcome={outcome} rules={rules.states} touched={touched} afterSubmit={submitted} state={state} enabled={enabled} zone={zone} stored={p.record ? (src ?? {}) : undefined} change={change} submit={submit} />;
}

/** The form as drawn from its state (no fetching, no writes): what the unit tests render from catalogue cases. */
export function FormView({ node, ctx, meta, values, labels, outcome, rules = {}, touched, afterSubmit, state, enabled, zone, stored, change, submit }: { node: any; ctx: RenderCtx; meta: EntityMeta | null; values: Record<string, any>; labels: Record<string, string>; outcome: WriteOutcome | null; rules?: Record<string, FieldState>; touched: ReadonlySet<string>; afterSubmit: boolean; state: PreviewState; enabled: boolean; zone?: string; stored?: Record<string, unknown>; change(n: string, v: any, extra?: Record<string, string>): void; submit(): void }) {
  const p = node.props;
  const th = useT();
  const all = p.layout.flatMap((g: any) => g.fields.map(fieldOf)) as string[];
  // A field whose `show_if` does not hold over the form's values is not drawn; a refusal at it shows above the form.
  const drawn = drawnValues(values, rules);
  const hidden = hiddenFields(p.layout, drawn);
  const text = (code: string, params: Record<string, string>) => interpolate(ctx.s(`reason.${code}`, meta?.messages?.[`reason.${code}`] ?? code), refusalParams(meta, p.command, params));
  const errors: Record<string, string> = {};
  const formErrors: string[] = [];
  for (const r of visibleRefusals(outcome, shownFields(all, rules).filter((n) => !hidden.has(n)), touched, afterSubmit)) {
    const t = text(r.error.code, r.error.params as Record<string, string>);
    if (r.field) errors[r.field] = errors[r.field] ? `${errors[r.field]} ${t}` : t;
    else formErrors.push(t);
  }
  const title = p.title ?? '';
  return (
    <Card>
      <View role="form" aria-label={title || node.id} testID={`node-${node.id}`} data-preview={state} style={{ gap: th.space(3) }}>
        {title ? <H level={2}>{title}</H> : null}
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
              const id = `${node.id}-${n}`;
              const base = formFieldMeta(meta, p.command, n);
              const m = base && rule?.required ? { ...base, required: true, nullable: false } : base;
              const hint = shortenHint(m, drawn, stored, undrawn(all, hidden, rules));
              const set = (v: any, extra?: Record<string, string>) => (rule?.read_only ? undefined : change(n, v, extra));
              const label = typeof f === 'object' && f.label ? f.label : (m?.label ?? labelOf(ctx.doc.strings, meta, f));
              return (
                <View key={n} style={{ gap: th.space(1) }} testID={`ff-${n}`}>
                  <Txt style={{ fontWeight: '600', ...(errors[n] ? { color: th.t['field.invalid.label'] ?? th.c('status.danger') } : {}) }}>{`${label}${m?.required ? ' *' : ''}`}</Txt>
                  {/* read-only by a form rule: nothing inside takes a touch, and a change is dropped */}
                  <View aria-disabled={rule?.read_only || undefined} pointerEvents={rule?.read_only ? 'none' : 'auto'} testID={rule?.read_only ? `ff-read-only-${n}` : undefined}>
                    {typeof f === 'object' && f.picker ? (
                      <RefPicker m={m} f={f} id={id} ctx={ctx} value={drawn[n]} values={drawn} meta={meta} filling={!rule?.read_only && (p.mode === 'create' || (sourceOf(m)?.depends.some((d) => d.on !== undefined && touched.has(d.on)) ?? false))} label={label} shown={(!rule?.read_only && labels[n]) || (m?.label_column ? values[m.label_column] : undefined)} err={errors[n]} set={(v, l) => set(v, { [n]: l ?? '' })} />
                    ) : (
                      <Input m={m} f={f} id={id} label={label} value={drawn[n]} err={errors[n]} zone={zone} locale={ctx.locale} set={(v) => set(v)} />
                    )}
                  </View>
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
        <Btn label={p.submit_label ?? ctx.s('form.submit')} primary disabled={!enabled || state === 'pending'} onPress={submit} />
      </View>
    </Card>
  );
}
