// A form posting to a declared module route (`route-form@1`, e.g. the series edit: this session, this and the
// following ones, or all of them; a session or a series to create). The screen document carries the route only when
// the caller may make the call (`doc.calls`: method, path and input, from fixtures/core/calls.yaml and the routes
// manifest); labels are platform strings by call (`call.<id>.<input>`, `call.<id>.<input>.<option>`). The block holds
// no rule of its own: every refusal is the server's, shown at the input it is about, or above the form.
//
// Where the routes manifest marks the route as previewing (`preview: true`, and only there: a route that ignored
// `?dry_run=true` would write for real), each complete change is previewed on the server: what the write would make
// (how many, the last one's start) and what it would clash with (the clashes the caller may see, linked, and a count
// of the others, of which nothing else is shown).
import { useEffect, useMemo, useRef, useState } from 'react';
import { bodyOf, complete, conflictsOf, createPreview, evalArgs, formatValue, interpolate, shownInputs, summaryOf, type Conflict, type RecordsApi, type WriteOutcome } from '@s4/runtime';
import { toHash, useBinding, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import type { CallInput, DocCall, ReasonCode } from '@s4/schema';

type Values = Record<string, string>;
type Clashes = { visible: Conflict[]; hidden: number };
type Answer = { ok: boolean; body?: any; errors?: ReasonCode[]; raw?: any };
type Preview = { state: 'idle' | 'pending' | 'ok' | 'refused'; answer: Answer | null };

const initial = (decl: DocCall): Values => Object.fromEntries(decl.input.filter((i) => i.type === 'choice' && i.required && i.options?.length).map((i) => [i.name, i.options![0]]));

/** One form state per call and path arguments: the same drawer moved to another record (a link, back or forward, another
 * row's button) starts afresh, so nothing typed for one record is posted for another, and an answer for the first acts
 * on nothing under the second. */
export function RouteFormBlock(props: NodeProps) {
  const p = props.node.props;
  return <RouteForm key={JSON.stringify([p.call, evalArgs(p.args, props.ctx.scope)])} {...props} />;
}

function RouteForm({ node, ctx }: NodeProps) {
  const p = node.props;
  const decl: DocCall | undefined = ctx.doc.calls?.[p.call];
  const id = p.call as string;
  const [values, setValues] = useState<Values>(() => (decl ? initial(decl) : {}));
  const [submitted, setSubmitted] = useState<Answer | null>(null);
  const [preview, setPreview] = useState<Preview>({ state: 'idle', answer: null });
  const [saving, setSaving] = useState(false);
  // An answer acts only while it is the latest call and the block is still on screen (re-armed on mount: StrictMode).
  const seq = useRef(0);
  const gone = useRef(false);
  const previews = useMemo(
    () =>
      createPreview<Record<string, unknown>>({
        run: async (body) => {
          const r = await (ctx.api as RecordsApi).call(id, decl!, evalArgs(p.args, ctx.scope), body, { dryRun: true });
          return (r.ok ? { ok: true, body: r.body } : { ok: false, error: r.errors[0], errors: r.errors, raw: r.raw }) as unknown as WriteOutcome;
        },
        onState: (state, out) => {
          if (gone.current) return;
          const o = out as any;
          setPreview({ state: state === 'pending' ? 'pending' : state, answer: o ? { ok: !!o.ok, body: o.body, errors: o.errors, raw: o.raw } : null });
        },
      }),
    // one controller per form (the form is keyed on its call and arguments)
    [],
  );
  useEffect(() => {
    gone.current = false;
    previews.resume();
    return () => {
      gone.current = true;
      previews.dispose();
    };
  }, [previews]);
  if (!decl) return null;
  const inputs = shownInputs(decl, p.inputs, values);
  const label = (i: CallInput | string) => {
    const name = typeof i === 'string' ? i : i.name;
    return ctx.s(`call.${id}.${name}`, name);
  };
  const text = (e: ReasonCode) => interpolate(ctx.s(`reason.${e.code}`, e.code), e.params);

  // What to show: the answer to the last submit, else the latest preview's.
  const shownAnswer = submitted ?? (preview.state === 'ok' || preview.state === 'refused' ? preview.answer : null);
  const clashes: Clashes | null = !shownAnswer ? null : shownAnswer.ok ? conflictsOf(decl, { params: shownAnswer.body }) : conflictsOf(decl, shownAnswer.raw);
  const errors = shownAnswer && !shownAnswer.ok ? (shownAnswer.errors ?? []).filter((e) => !clashes || e.code !== decl.conflicts) : [];
  const summary = preview.state === 'ok' && !submitted ? summaryOf(decl, preview.answer?.body) : null;
  const savedCount = submitted?.ok ? (summaryOf(decl, submitted.body)?.count ?? 1) : null;

  // Where a refusal shows: the input it names (`field` or `input`, else the route's `at` for its code), if shown.
  const atOf = (e: ReasonCode) => e.params.field ?? e.params.input ?? decl.at?.[e.code];
  const shown = new Set(inputs.map((i) => i.name));
  const byInput: Record<string, string[]> = {};
  const above: string[] = [];
  for (const e of errors) {
    const at = atOf(e);
    if (at && shown.has(at)) (byInput[at] ??= []).push(text(e));
    else above.push(text(e));
  }
  const title = p.title ?? ctx.s(`call.${id}`, id);

  const set = (name: string, v: string) => {
    seq.current++;
    const next = { ...values, [name]: v };
    setValues(next);
    setSubmitted(null);
    if (!decl.preview) return;
    const now = shownInputs(decl, p.inputs, next);
    if (complete(now, next)) previews.schedule(bodyOf(now, next));
    else {
      previews.supersede();
      setPreview({ state: 'idle', answer: null });
    }
  };
  const submit = async () => {
    if (saving) return;
    const mine = ++seq.current;
    previews.supersede();
    setSaving(true);
    setSubmitted(null);
    const r = await (ctx.api as RecordsApi).call(id, decl, evalArgs(p.args, ctx.scope), bodyOf(inputs, values));
    // a write that landed changed what the page shows, whether or not this form is still the one that asked
    if (r.ok) ctx.refresh?.();
    if (gone.current) return;
    setSaving(false);
    if (mine !== seq.current) return;
    setSubmitted(r.ok ? { ok: true, body: r.body } : { ok: false, errors: r.errors, raw: r.raw });
    if (r.ok && p.on_success) ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, ctx.scope));
  };
  // a day in the reader's zone, with its year (a series may end next year)
  const day = (t: string | null) => (t ? new Intl.DateTimeFormat(ctx.locale, { day: 'numeric', month: 'long', year: 'numeric' }).format(new Date(t)) : '');
  const when = (c: Conflict) => [c.starts_at, c.ends_at].filter(Boolean).map((t) => formatValue(t, 'datetime', ctx.locale)).join(' – ');

  return (
    <form className="block form route-form" aria-label={title} data-node={node.id} data-call={id} data-preview={decl.preview ? preview.state : undefined} noValidate onSubmit={(e) => (e.preventDefault(), submit())}>
      <h2>{title}</h2>
      {savedCount !== null && (
        <p role="status" className="settings-notice" data-notice="saved">
          {interpolate(ctx.s(`call.${id}.saved`, '{count}'), { count: String(savedCount) })}
        </p>
      )}
      {above.length > 0 && (
        <ul role="alert" className="form-error" data-refusals>
          {above.map((t, i) => (
            <li key={i}>{t}</li>
          ))}
        </ul>
      )}
      {inputs.map((i) => (
        <Input key={i.name} ctx={ctx} call={id} input={i} source={p.sources?.[i.name]} formId={node.id} label={label(i)} value={values[i.name] ?? ''} set={(v) => set(i.name, v)} errors={byInput[i.name]} />
      ))}
      {summary && (
        <p role="status" className="route-form-summary" data-summary>
          {interpolate(ctx.s(`call.${id}.summary`, '{count}'), { count: String(summary.count), first: day(summary.first), last: day(summary.last) })}
        </p>
      )}
      {clashes && (
        <div role="alert" className="form-error route-form-conflicts" data-conflicts>
          <p>{ctx.s(`call.${id}.conflicts`, decl.conflicts ?? '')}</p>
          {clashes.visible.length > 0 && (
            <ul>
              {clashes.visible.map((c) => {
                const what = `${when(c)}${c.on.length ? ` · ${c.on.map(label).join(', ')}` : ''}`;
                return (
                  <li key={c.id} data-conflict={c.id}>
                    {p.conflict_link ? <a href={toHash(p.conflict_link.route, evalArgs(p.conflict_link.args, { ...ctx.scope, conflict: c }))}>{what}</a> : what}
                  </li>
                );
              })}
            </ul>
          )}
          {clashes.hidden > 0 && <p data-hidden={clashes.hidden}>{interpolate(ctx.s(`call.${id}.conflicts_hidden`, '{count}'), { count: String(clashes.hidden) })}</p>}
        </div>
      )}
      <button type="submit" className="btn primary" disabled={saving} aria-busy={saving || undefined}>
        {ctx.s('form.submit', 'Save')}
      </button>
    </form>
  );
}

function Input({ ctx, call, input: i, source, formId, label, value, set, errors }: { ctx: RenderCtx; call: string; input: CallInput; source?: { query: string; value: string; label: string }; formId: string; label: string; value: string; set: (v: string) => void; errors?: string[] }) {
  const id = `${formId}-${i.name}`;
  // a reference picks from its source's rows (none when the page gives no source, or Cedar removed it)
  const rows = useBinding({}, ctx, {}, i.type === 'ref' ? source?.query : undefined).res.rows;
  const err = errors?.length ? (
    <span id={`${id}-err`} className="ff-error" role="alert">
      {errors.join(' ')}
    </span>
  ) : null;
  const described = errors?.length ? `${id}-err` : undefined;
  if (i.type === 'choice')
    return (
      <fieldset className="ff" data-input={i.name} aria-describedby={described}>
        <legend className="ff-label">{label}</legend>
        {(i.options ?? []).map((o) => (
          <label key={o} className="ff-choice">
            <input type="radio" name={id} value={o} checked={value === o} onChange={() => set(o)} />
            {ctx.s(`call.${call}.${i.name}.${o}`, o)}
          </label>
        ))}
        {err}
      </fieldset>
    );
  if (i.type === 'ref')
    return (
      <div className="ff" data-input={i.name}>
        <label htmlFor={id} className="ff-label">
          {label}
        </label>
        <select id={id} value={value} required={i.required} disabled={!source} aria-invalid={errors?.length ? true : undefined} aria-describedby={described} onChange={(e) => set(e.target.value)}>
          <option value="">{ctx.s('form.choose', '—')}</option>
          {source &&
            rows.map((r) => (
              <option key={String(r[source.value])} value={String(r[source.value])}>
                {String(r[source.label] ?? r[source.value])}
              </option>
            ))}
        </select>
        {err}
      </div>
    );
  const type = i.type === 'int' ? 'number' : i.type === 'text' ? 'text' : i.type === 'datetime' ? 'datetime-local' : i.type;
  return (
    <div className="ff" data-input={i.name}>
      <label htmlFor={id} className="ff-label">
        {label}
      </label>
      <input id={id} type={type} step={i.type === 'int' ? 1 : undefined} value={value} required={i.required} aria-invalid={errors?.length ? true : undefined} aria-describedby={described} onChange={(e) => set(e.target.value)} />
      {err}
    </div>
  );
}
