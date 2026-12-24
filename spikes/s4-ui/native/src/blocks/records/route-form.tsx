// `route-form@1` and `route-form@2` on native: a form posting to a declared module route (the series edit: this session, this and the
// following ones, or all of them). The same rules as the web block (web/src/route-form-block.tsx), which this mirrors:
// the document carries the route only when the caller may make the call (`doc.calls`), labels are platform strings by
// call (`call.<id>.<input>`, `call.<id>.<input>.<option>`), and every refusal is the server's, shown at the input it
// names or above the form. Where the route previews (`preview: true`), each complete change is previewed on the
// server: how many it would make, and what it would clash with (the visible clashes, linked, and a count of the rest).
// route-form@2 adds `values` (G56): inputs fixed by the page, sent with every preview and write and never shown.
// route-form@3 adds `consent` (kmob #147): a tick naming the agreement and linking its text, sent only once ticked.
// (fixedForm, as the web block). No DOM: a day, a time and a wall time are typed (`YYYY-MM-DD`, `HH:mm`, `YYYY-MM-DDTHH:mm`), as in the records form.
import { useEffect, useMemo, useRef, useState } from 'react';
import { View } from 'react-native';
import { bothTimes, conflictsOf, consentForm, consentOf, createPreview, DIRECTORY_MAX_PAGE, DIRECTORY_PAGE, evalArgs, formatValue, interpolate, summaryOf, type Conflict, type RecordsApi, type WriteOutcome } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import type { CallInput, DocCall, ReasonCode } from '@s4/schema';
import { useDirectorySearch } from '../../../../web/src/route-form-block.tsx';
import { Btn, Card, H, Link, Txt, UNREACHABLE, useRecords, useT } from '../kit.tsx';
import { reasonText } from './logic.ts';
import { Box, Check } from './inputs.tsx';

type Values = Record<string, string>;
export type Answer = { ok: boolean; body?: any; errors?: ReasonCode[]; raw?: any };
export type Preview = { state: 'idle' | 'pending' | 'ok' | 'refused'; answer: Answer | null };
type Source = { query: string; value: string; label: string };

const initial = (decl: DocCall): Values => Object.fromEntries(decl.input.filter((i) => i.type === 'choice' && i.required && i.options?.length).map((i) => [i.name, i.options![0]]));

/** One form state per call and path arguments: the same drawer moved to another record starts afresh, so nothing typed
 * for one record is posted for another, and an answer for the first acts on nothing under the second. */
export function NativeRouteForm(props: NodeProps) {
  const p = props.node.props;
  // another consent (another version or text): a fresh tick
  return <RouteForm key={JSON.stringify([p.call, evalArgs(p.args, props.ctx.scope), consentOf(p.consent, props.ctx.scope)])} {...props} />;
}

/** A call's answer; a call that never reached the server (a dropped network) answers as refused with
 * `network.unreachable`, so the form leaves "saving" and says so instead of waiting forever. */
export async function answerOf<T extends { ok: boolean }>(call: () => Promise<T>): Promise<T | { ok: false; errors: ReasonCode[]; raw?: undefined; body?: undefined }> {
  try {
    return await call();
  } catch {
    return { ok: false, errors: [UNREACHABLE] };
  }
}

function RouteForm({ node, ctx }: NodeProps) {
  const p = node.props;
  const decl: DocCall | undefined = ctx.doc.calls?.[p.call];
  const id = p.call as string;
  const [values, setValues] = useState<Values>(() => (decl ? initial(decl) : {}));
  const [submitted, setSubmitted] = useState<Answer | null>(null);
  const [preview, setPreview] = useState<Preview>({ state: 'idle', answer: null });
  const [saving, setSaving] = useState(false);
  // route-form@3 `consent` (kmob #147): ticked by the person, asked for when they send without it
  const [ticked, setTicked] = useState(false);
  const [askTick, setAskTick] = useState(false);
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
  const form = (v: Values) => routeForm(decl!, p, v, ctx.scope, ticked);
  const set = (name: string, v: string) => {
    seq.current++;
    const next = { ...values, [name]: v };
    setValues(next);
    setSubmitted(null);
    if (!decl.preview) return;
    const now = form(next);
    if (now.ready) previews.schedule(now.body);
    else {
      previews.supersede();
      setPreview({ state: 'idle', answer: null });
    }
  };
  const submit = async () => {
    if (saving) return;
    // no consent is sent unticked, nor to a text the person cannot read
    const consent = consentOf(p.consent, ctx.scope);
    if (consent && (!consent.readable || !ticked)) return setAskTick(true);
    const mine = ++seq.current;
    // the submit's answer stands in for the preview's: drop the one in flight and what it showed
    previews.supersede();
    setPreview({ state: 'idle', answer: null });
    setSaving(true);
    setSubmitted(null);
    const r = await answerOf(() => (ctx.api as RecordsApi).call(id, decl, evalArgs(p.args, ctx.scope), form(values).body));
    // a write that landed changed what the page shows, whether or not this form is still the one that asked
    if (r.ok) ctx.refresh?.();
    if (gone.current) return;
    setSaving(false);
    if (mine !== seq.current) return;
    setSubmitted(r.ok ? { ok: true, body: r.body } : { ok: false, errors: r.errors, raw: r.raw });
    if (r.ok && p.on_success) ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, ctx.scope));
  };
  const tick = { ticked, askTick, setTicked: (v: boolean) => (setTicked(v), setSubmitted(null)) };
  return <RouteFormView node={node} ctx={ctx} decl={decl} values={values} set={set} submit={submit} saving={saving} preview={preview} answered={submitted} tick={tick} />;
}

/** What the form shows and what it sends, for previews, writes and the drawn form alike: route-form@2's `values` are
 *  inputs the page fixes (G56), sent with every preview and write and never shown; route-form@1 has none. route-form@3's
 *  `consent` is sent only once `ticked` (consentForm). */
export function routeForm(decl: DocCall, p: { inputs?: string[]; values?: Record<string, string>; consent?: any }, values: Values, scope: Record<string, unknown>, ticked = false) {
  return consentForm(decl, p.inputs, values, evalArgs(p.values, scope), consentOf(p.consent, scope), ticked);
}

type Tick = { ticked: boolean; askTick: boolean; setTicked(v: boolean): void };

/** The form as drawn from its state (no fetching of its own but the pickers' reads, no writes): what the unit tests
 *  render from the fixture's call. */
/** `answered`: the answer to the last submit, if any. */
export function RouteFormView({ node, ctx, decl, values, set, submit, saving, preview, answered, tick }: { node: any; ctx: RenderCtx; decl: DocCall; values: Values; set(name: string, v: string): void; submit(): void; saving: boolean; preview: Preview; answered: Answer | null; tick?: Tick }) {
  const th = useT();
  const p = node.props;
  const id = p.call as string;
  const inputs = routeForm(decl, p, values, ctx.scope).shown;
  const label = (i: CallInput | string) => {
    const name = typeof i === 'string' ? i : i.name;
    return ctx.s(`call.${id}.${name}`, name);
  };
  // a code no text words (a dropped network) reads as the general error, never as the code itself
  const text = (e: ReasonCode) => reasonText(ctx.s, null, e.code, e.params as Record<string, string>, ctx.s('state.error', 'This cannot be shown right now.'));

  // What to show: the answer to the last submit, else the latest preview's.
  const shownAnswer = answered ?? (preview.state === 'ok' || preview.state === 'refused' ? preview.answer : null);
  const clashes = !shownAnswer ? null : shownAnswer.ok ? conflictsOf(decl, { params: shownAnswer.body }) : conflictsOf(decl, shownAnswer.raw);
  const errors = shownAnswer && !shownAnswer.ok ? (shownAnswer.errors ?? []).filter((e) => !clashes || e.code !== decl.conflicts) : [];
  const summary = preview.state === 'ok' && !answered ? summaryOf(decl, preview.answer?.body) : null;
  const savedCount = answered?.ok ? (summaryOf(decl, answered.body)?.count ?? 1) : null;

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
  // a day with its year (a series may end next year), in the agency's zone when its tenant shows both times (as the
  // clash times are, rev8 #109), else the reader's
  const day = (t: string | null) => (t ? new Intl.DateTimeFormat(ctx.locale, { day: 'numeric', month: 'long', year: 'numeric', timeZone: bothTimes(ctx.doc).agency }).format(new Date(t)) : '');
  const when = (c: Conflict) => [c.starts_at, c.ends_at].filter(Boolean).map((t) => formatValue(t, 'datetime', ctx.locale, bothTimes(ctx.doc))).join(' – ');
  const danger = { color: th.c('status.danger') };
  const consent = consentOf(p.consent, ctx.scope);
  // a consent with no version or no address of its text: not open yet, and nothing to send
  if (consent && !consent.readable)
    return (
      <Card>
        <View aria-label={title} testID={`node-${node.id}`} data-call={id} data-consent="unpublished" style={{ gap: th.space(3) }}>
          <H level={2}>{title}</H>
          <View role="status">
            <Txt>{p.consent.unpublished}</Txt>
          </View>
        </View>
      </Card>
    );
  const consentErr = consent && tick?.askTick && !tick.ticked;

  return (
    <Card>
      <View role="form" aria-label={title} testID={`node-${node.id}`} data-call={id} data-preview={decl.preview ? preview.state : undefined} style={{ gap: th.space(3) }}>
        <H level={2}>{title}</H>
        {savedCount !== null ? (
          <View role="status" testID="route-form-saved">
            <Txt>{interpolate(ctx.s(`call.${id}.saved`, '{count}'), { count: String(savedCount) })}</Txt>
          </View>
        ) : null}
        {above.length > 0 ? (
          <View role="alert" testID="form-error">
            {above.map((t, i) => (
              <Txt key={i} style={danger}>
                {t}
              </Txt>
            ))}
          </View>
        ) : null}
        {inputs.map((i) => (
          <CallField key={i.name} ctx={ctx} call={id} input={i} source={p.sources?.[i.name]} formId={node.id} label={label(i)} value={values[i.name] ?? ''} set={(v) => set(i.name, v)} errors={byInput[i.name]} />
        ))}
        {summary ? (
          <View role="status" testID="route-form-summary">
            <Txt>{interpolate(ctx.s(`call.${id}.summary`, '{count}'), { count: String(summary.count), first: day(summary.first), last: day(summary.last) })}</Txt>
          </View>
        ) : null}
        {clashes ? (
          <View role="alert" testID="route-form-conflicts" style={{ gap: th.space(1) }}>
            <Txt style={danger}>{ctx.s(`call.${id}.conflicts`, decl.conflicts ?? '')}</Txt>
            {clashes.visible.length > 0 ? (
              <View role="list">
                {clashes.visible.map((c) => {
                  const what = `${when(c)}${c.on.length ? ` · ${c.on.map(label).join(', ')}` : ''}`;
                  return (
                    <View key={c.id} role="listitem" testID={`conflict-${c.id}`}>
                      {p.conflict_link ? <Link ctx={ctx} to={{ route: p.conflict_link.route, args: evalArgs(p.conflict_link.args, { ...ctx.scope, conflict: c }) }}>{what}</Link> : <Txt>{what}</Txt>}
                    </View>
                  );
                })}
              </View>
            ) : null}
            {clashes.hidden > 0 ? (
              <View testID="conflicts-hidden">
                <Txt>{interpolate(ctx.s(`call.${id}.conflicts_hidden`, '{count}'), { count: String(clashes.hidden) })}</Txt>
              </View>
            ) : null}
          </View>
        ) : null}
        {consent?.readable ? (
          <View testID="route-form-consent" data-consent="shown" style={{ gap: th.space(1) }}>
            <Check label={interpolate(p.consent.label, { version: consent.version })} on={!!tick?.ticked} onPress={() => tick?.setTicked(!tick.ticked)} />
            <Link ctx={ctx} to={{ href: consent.url }}>
              {ctx.s('form.consent_read', 'Read the terms')}
            </Link>
            {consentErr ? (
              <View role="alert" testID="route-form-consent-err">
                <Txt style={danger}>{ctx.s('form.consent_required', 'Tick the box to accept the terms before sending')}</Txt>
              </View>
            ) : null}
          </View>
        ) : null}
        <Btn label={ctx.s('form.submit', 'Save')} primary disabled={saving} onPress={submit} />
      </View>
    </Card>
  );
}

type FieldProps = { ctx: RenderCtx; call: string; input: CallInput; source?: Source; formId: string; label: string; value: string; set: (v: string) => void; errors?: string[] };

/** A source read from the people directory is searched as the user types; any other source lists its rows. */
const isDirectory = (ctx: RenderCtx, source?: Source) => !!source && ctx.api.kind === 'records' && (ctx.api as RecordsApi).queries?.[source.query]?.kind === 'directory';

function CallField(props: FieldProps) {
  const th = useT();
  const { input: i, label, errors, formId } = props;
  const body = i.type === 'ref' ? isDirectory(props.ctx, props.source) ? <DirectoryPicker {...props} source={props.source!} /> : <RefChoice {...props} /> : <PlainField {...props} />;
  return (
    <View testID={`ff-${i.name}`} style={{ gap: th.space(1) }}>
      {i.type === 'choice' || i.type === 'ref' ? null : <Txt style={{ fontWeight: '600' }}>{`${label}${i.required ? ' *' : ''}`}</Txt>}
      {body}
      {errors?.length ? (
        <View role="alert" nativeID={`${formId}-${i.name}-err`} testID={`ff-error-${i.name}`}>
          <Txt style={{ color: th.c('status.danger'), fontSize: th.small }}>{errors.join(' ')}</Txt>
        </View>
      ) : null}
    </View>
  );
}

const PLACEHOLDER: Record<string, string> = { date: 'YYYY-MM-DD', time: 'HH:mm', datetime: 'YYYY-MM-DDTHH:mm' };

function PlainField({ ctx, call, input: i, formId, label, value, set, errors }: FieldProps) {
  const th = useT();
  if (i.type === 'choice')
    return (
      <View role="radiogroup" aria-label={label} aria-required={i.required || undefined}>
        <Txt style={{ fontWeight: '600' }}>{label}</Txt>
        {(i.options ?? []).map((o) => (
          <Check key={o} role="radio" label={ctx.s(`call.${call}.${i.name}.${o}`, o)} on={value === o} onPress={() => set(o)} />
        ))}
      </View>
    );
  const numeric = i.type === 'int' ? { inputMode: 'numeric', keyboardType: 'number-pad' } : i.type === 'date' || i.type === 'time' ? { inputMode: 'numeric' } : {};
  return <Box th={th} err={errors?.length} nativeID={`${formId}-${i.name}`} aria-label={label} aria-required={i.required || undefined} aria-invalid={errors?.length ? true : undefined} placeholder={PLACEHOLDER[i.type]} value={value} onChangeText={set} {...numeric} />;
}

/** A reference picked from its source's rows (none when the page gives no source, or Cedar removed it). */
function RefChoice({ ctx, input: i, source, label, value, set }: FieldProps) {
  const rows = useRecords({}, ctx, {}, source?.query).res.rows;
  return (
    <View role="radiogroup" aria-label={label} aria-required={i.required || undefined} aria-disabled={!source || undefined}>
      <Txt style={{ fontWeight: '600' }}>{`${label}${i.required ? ' *' : ''}`}</Txt>
      {source
        ? rows.map((r) => {
            const v = String(r[source.value]);
            return <Check key={v} role="radio" label={String(r[source.label] ?? v)} on={value === v} onPress={() => set(v)} />;
          })
        : null}
    </View>
  );
}

/**
 * A reference picked from the people directory: a search box and the people the server answers for it, a page at a
 * time ("More" while another page follows, up to the most one read returns, then a hint to narrow the search). Shows
 * only what the answer holds: no count, no "and N others", and a refusal reads the same whatever its cause. The person
 * chosen stays chosen (and shown) when a later search no longer lists them.
 */
function DirectoryPicker({ ctx, input: i, source, label, value, set }: FieldProps & { source: Source }) {
  const th = useT();
  const { text, setText, q, limit, setLimit, settled } = useDirectorySearch();
  const [chosen, setChosen] = useState<{ value: string; label: string } | null>(null);
  const { res, loading, error } = useRecords({}, ctx, { q, limit: String(limit) }, source.query);
  const options = error ? [] : res.rows.map((r) => ({ value: String(r[source.value] ?? ''), label: String(r[source.label] ?? ''), site: r.site ? String(r.site) : '' })).filter((o) => o.value && o.label);
  const keep = value && chosen?.value === value && !options.some((o) => o.value === value) ? chosen : null;
  const pick = (o: { value: string; label: string }) => (setChosen({ value: o.value, label: o.label }), set(o.value));
  return (
    <View testID="picker-directory" aria-busy={loading || undefined} style={{ gap: th.space(1) }}>
      <Txt style={{ fontWeight: '600' }}>{`${label}${i.required ? ' *' : ''}`}</Txt>
      <Box th={th} role="searchbox" aria-label={interpolate(ctx.s('picker.search', 'Search: {label}'), { label })} value={text} onChangeText={setText} />
      <View role="radiogroup" aria-label={label} aria-required={i.required || undefined}>
        {keep ? <Check role="radio" label={keep.label} on onPress={() => undefined} /> : null}
        {options.map((o) => (
          <Check key={o.value} role="radio" label={o.site ? `${o.label} · ${o.site}` : o.label} on={value === o.value} onPress={() => pick(o)} />
        ))}
      </View>
      {res.more && !error && !loading && settled ? (
        limit >= DIRECTORY_MAX_PAGE ? (
          <View testID="picker-narrow">
            <Txt style={{ color: th.c('text.muted') }}>{ctx.s('picker.narrow', 'Type more of the name to narrow the list.')}</Txt>
          </View>
        ) : (
          <Btn label={ctx.s('picker.more', 'More')} onPress={() => setLimit((l) => Math.min(l + DIRECTORY_PAGE, DIRECTORY_MAX_PAGE))} />
        )
      ) : null}
      {error ? (
        <View role="status" testID="picker-refused">
          <Txt style={{ color: th.c('text.muted') }}>{reasonText(ctx.s, null, error.code, error.params as Record<string, string>, ctx.s('state.error', 'This cannot be shown right now.'))}</Txt>
        </View>
      ) : null}
      {!loading && !error && options.length === 0 ? (
        <View role="status" testID="picker-none">
          <Txt style={{ color: th.c('text.muted') }}>{q ? ctx.s('picker.none', 'No match.') : ctx.s('directory.empty', 'Nobody to show.')}</Txt>
        </View>
      ) : null}
    </View>
  );
}
