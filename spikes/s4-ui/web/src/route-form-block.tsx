// A form posting to a declared module route (`route-form@1`, e.g. the series edit: this session, this and the
// following ones, or all of them). The screen document carries the route only when the caller may make the call
// (`doc.calls`: method, path and input, from fixtures/core/calls.yaml and the routes manifest); labels are platform
// strings by call (`call.<id>.<input>`, `call.<id>.<input>.<option>`). The block holds no rule of its own: every
// refusal is the server's, shown at the input it is about, or above the form.
import { useEffect, useRef, useState } from 'react';
import { bodyOf, evalArgs, interpolate, shownInputs, type RecordsApi } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import type { CallInput, DocCall, ReasonCode } from '@s4/schema';

type Values = Record<string, string>;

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
  const [values, setValues] = useState<Values>(() => (decl ? initial(decl) : {}));
  const [errors, setErrors] = useState<ReasonCode[]>([]);
  const [savedCount, setSaved] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  // An answer acts only while it is the latest call and the block is still on screen (re-armed on mount: StrictMode).
  const seq = useRef(0);
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
    };
  }, []);
  if (!decl) return null;
  const id = p.call as string;
  const inputs = shownInputs(decl, p.inputs, values);
  const label = (i: CallInput) => ctx.s(`call.${id}.${i.name}`, i.name);
  const text = (e: ReasonCode) => interpolate(ctx.s(`reason.${e.code}`, e.code), e.params);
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
    setValues((cur) => ({ ...cur, [name]: v }));
    setErrors([]);
    setSaved(null);
  };
  const submit = async () => {
    if (saving) return;
    const mine = ++seq.current;
    setSaving(true);
    setSaved(null);
    const r = await (ctx.api as RecordsApi).call(id, decl, evalArgs(p.args, ctx.scope), bodyOf(inputs, values));
    // a write that landed changed what the page shows, whether or not this form is still the one that asked
    if (r.ok) ctx.refresh?.();
    if (gone.current) return;
    setSaving(false);
    if (mine !== seq.current) return;
    if (!r.ok) return setErrors(r.errors);
    setErrors([]);
    setSaved(Array.isArray(r.body?.items) ? r.body.items.length : 0);
    if (p.on_success) ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, ctx.scope));
  };

  return (
    <form className="block form route-form" aria-label={title} data-node={node.id} data-call={id} noValidate onSubmit={(e) => (e.preventDefault(), submit())}>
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
        <Input key={i.name} ctx={ctx} call={id} input={i} formId={node.id} label={label(i)} value={values[i.name] ?? ''} set={(v) => set(i.name, v)} errors={byInput[i.name]} />
      ))}
      <button type="submit" className="btn primary" disabled={saving} aria-busy={saving || undefined}>
        {ctx.s('form.submit', 'Save')}
      </button>
    </form>
  );
}

function Input({ ctx, call, input: i, formId, label, value, set, errors }: { ctx: RenderCtx; call: string; input: CallInput; formId: string; label: string; value: string; set: (v: string) => void; errors?: string[] }) {
  const id = `${formId}-${i.name}`;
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
  const type = i.type === 'int' ? 'number' : i.type === 'text' ? 'text' : i.type;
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
