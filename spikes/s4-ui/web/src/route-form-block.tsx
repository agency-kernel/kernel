// A form posting to a declared module route (`route-form@1`, e.g. the series edit: this session, this and the
// following ones, or all of them; a session or a series to create). The screen document carries the route only when
// the caller may make the call (`doc.calls`: method, path and input, from fixtures/core/calls.yaml and the routes
// manifest); labels are platform strings by call (`call.<id>.<input>`, `call.<id>.<input>.<option>`). The block holds
// no rule of its own: every refusal is the server's, shown at the input it is about, or above the form.
//
// Where the routes manifest marks the route as previewing (`preview: true`, and only there: a route that ignored
// `?dry_run=true` would write for real), each complete change is previewed on the server: what the write would make
// (how many, the last one's start) and what it would clash with (the clashes the caller may see, linked, and a count
// of the others, of which nothing else is shown), and beside each input what the preview says of it without refusing
// (`checks`, G-PCB-13: availability, the room's seats), as a warning that never stops the save.
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { bothTimes, checksOf, conflictsOf, consentForm, consentOf, createPreview, DIRECTORY_MAX_PAGE, DIRECTORY_PAGE, evalArgs, fixedForm, formatValue, interpolate, optionLabel, startValues, summaryOf, type Conflict, type RecordsApi, type WriteOutcome } from '@s4/runtime';
import { toHash, useBinding, useHoldPopups, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import type { CallInput, CheckTone, DocCall, ReasonCode } from '@s4/schema';
import { MultiPicker } from './multi-picker.tsx';

type Values = Record<string, string>;
type Clashes = { visible: Conflict[]; hidden: number };
type Answer = { ok: boolean; body?: any; errors?: ReasonCode[]; raw?: any };
type Preview = { state: 'idle' | 'pending' | 'ok' | 'refused'; answer: Answer | null };

/** One form state per call and path arguments: the same drawer moved to another record (a link, back or forward, another
 * row's button) starts afresh, so nothing typed for one record is posted for another, and an answer for the first acts
 * on nothing under the second. */
export function RouteFormBlock(props: NodeProps) {
  const p = props.node.props;
  // fixed and start values too: another kind of session (another chooser option), or another day, is another form; another consent, a fresh tick
  return <RouteForm key={JSON.stringify([p.call, ...[p.args, p.values, p.start_values].map((v) => evalArgs(v, props.ctx.scope)), consentOf(p.consent, props.ctx.scope)])} {...props} />;
}

function RouteForm({ node, ctx }: NodeProps) {
  const p = node.props;
  const decl: DocCall | undefined = ctx.doc.calls?.[p.call];
  const id = p.call as string;
  const [values, setValues] = useState<Values>(() => (decl ? startValues(decl, p.inputs, evalArgs(p.start_values, ctx.scope), evalArgs(p.values, ctx.scope)) : {}));
  const [untouched] = useState(values);
  const [submitted, setSubmitted] = useState<Answer | null>(null);
  useHoldPopups(values !== untouched && !submitted?.ok); // ADR 036: no popup over unsaved input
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
    // a form that starts whole is previewed as it opens, as after a change
    if (decl?.preview && Object.keys(p.start_values ?? {}).length) {
      const now = form(values);
      if (now.ready) previews.schedule(now.body);
    }
    return () => {
      gone.current = true;
      previews.dispose();
    };
  }, [previews]);
  if (!decl) return null;
  // inputs fixed by the page (route-form@2 `values`, G56): sent, never shown
  const fixed = evalArgs(p.values, ctx.scope);
  const consent = consentOf(p.consent, ctx.scope);
  const form = (v: Values) => consentForm(decl, p.inputs, v, fixed, consent, ticked);
  const inputs = form(values).shown;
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
  // What the preview says without refusing: at the input it is about, or above the form where the page fixes that input.
  const notes: Record<string, Note[]> = {};
  for (const c of preview.state === 'ok' && !submitted ? checksOf(decl, preview.answer?.body, inputs, { ...values, ...fixed }) : [])
    (notes[shown.has(c.input) ? c.input : ''] ??= []).push({ input: c.input, tone: c.tone, state: c.state, text: interpolate(ctx.s(`call.${id}.check.${c.input}.${c.state}`, c.state), c.params) });
  const title = p.title ?? ctx.s(`call.${id}`, id);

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
    if (consent && (!consent.readable || !ticked)) return setAskTick(true);
    const mine = ++seq.current;
    // the submit's answer stands in for the preview's: drop the one in flight and what it showed
    previews.supersede();
    setPreview({ state: 'idle', answer: null });
    setSaving(true);
    setSubmitted(null);
    const r = await (ctx.api as RecordsApi).call(id, decl, evalArgs(p.args, ctx.scope), form(values).body);
    // a write that landed changed what the page shows, whether or not this form is still the one that asked
    if (r.ok) ctx.refresh?.();
    if (gone.current) return;
    setSaving(false);
    if (mine !== seq.current) return;
    setSubmitted(r.ok ? { ok: true, body: r.body } : { ok: false, errors: r.errors, raw: r.raw });
    if (r.ok && p.on_success) ctx.navigate(p.on_success.route, evalArgs(p.on_success.args, ctx.scope));
  };
  // a day with its year (a series may end next year), in the agency's zone when its tenant shows both times (as the
  // clash times are, rev8 #109), else the reader's
  const day = (t: string | null) => (t ? new Intl.DateTimeFormat(ctx.locale, { day: 'numeric', month: 'long', year: 'numeric', timeZone: bothTimes(ctx.doc).agency }).format(new Date(t)) : '');
  const when = (c: Conflict) => [c.starts_at, c.ends_at].filter(Boolean).map((t) => formatValue(t, 'datetime', ctx.locale, bothTimes(ctx.doc))).join(' – ');

  // a consent with no version or no address of its text: not open yet, and nothing to send
  if (consent && !consent.readable)
    return (
      <section className="block form route-form" aria-label={title} data-node={node.id} data-call={id} data-consent="unpublished">
        <h2>{title}</h2>
        <p role="status" className="settings-notice">
          {p.consent.unpublished}
        </p>
      </section>
    );
  const consentErr = askTick && !ticked ? `${node.id}-consent-err` : undefined;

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
      {notes[''] && <Notes id={`${node.id}-notes`} notes={notes['']} />}
      {inputs.map((i) => (
        <Input key={i.name} ctx={ctx} call={id} input={i} source={p.sources?.[i.name]} formId={node.id} label={label(i)} value={values[i.name] ?? ''} set={(v) => set(i.name, v)} errors={byInput[i.name]} notes={notes[i.name]} />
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
      {consent?.readable && (
        <div className="field consent" data-consent="shown">
          <label>
            <input type="checkbox" required checked={ticked} aria-invalid={consentErr ? true : undefined} aria-describedby={consentErr} onChange={(e) => (setTicked(e.target.checked), setSubmitted(null))} /> {interpolate(p.consent.label, { version: consent.version })}
          </label>{' '}
          <a href={consent.url} target="_blank" rel="noopener noreferrer">
            {ctx.s('form.consent_read', 'Read the terms')}
          </a>
          {consentErr && (
            <p id={consentErr} role="alert" className="field-error">
              {ctx.s('form.consent_required', 'Tick the box to accept the terms before sending')}
            </p>
          )}
        </div>
      )}
      <button type="submit" className="btn primary" disabled={saving} aria-busy={saving || undefined}>
        {ctx.s('form.submit', 'Save')}
      </button>
    </form>
  );
}

type Source = { query: string; value: string; label: string };
type InputProps = { ctx: RenderCtx; call: string; input: CallInput; source?: Source; formId: string; label: string; value: string; set: (v: string) => void; errors?: string[]; notes?: Note[] };
type Note = { input: string; tone: CheckTone; state: string; text: string };

/** What a preview says of an input beside refusing it, each with its tone; read out when it changes. */
function Notes({ id, notes }: { id: string; notes?: Note[] }) {
  return (
    <span id={id} role="status" className="ff-notes">
      {(notes ?? []).map((n) => (
        <span key={`${n.input}.${n.state}`} className={`ff-note tone-${n.tone}`} data-check={n.state}>
          {n.text}
        </span>
      ))}
    </span>
  );
}
/** The ids an input is described by: its refusal, its notes and whatever else is shown with it. */
const describedBy = (id: string, p: { errors?: string[]; notes?: Note[] }, ...more: (string | false | null | undefined)[]) => [p.errors?.length ? `${id}-err` : '', p.notes?.length ? `${id}-notes` : '', ...more].filter(Boolean).join(' ') || undefined;

/** Runs something now, or once the press under way has ended and its click has landed: a list that closed as the button
 * went down would move what is below it from under the pointer, and the click would be lost. */
function useAfterPress() {
  const pressed = useRef(false);
  const waiting = useRef<(() => void) | null>(null);
  useEffect(() => {
    const down = () => void (pressed.current = true);
    const up = () => {
      pressed.current = false;
      const run = waiting.current;
      waiting.current = null;
      if (run) setTimeout(run);
    };
    const on = [['pointerdown', down], ['pointerup', up], ['pointercancel', up]] as const;
    for (const [e, f] of on) document.addEventListener(e, f, true);
    return () => {
      for (const [e, f] of on) document.removeEventListener(e, f, true);
    };
  }, []);
  return (run: () => void) => (pressed.current ? void (waiting.current = run) : run());
}

/** A source read from the people directory is searched as the user types; any other source lists its rows. */
const isDirectory = (ctx: RenderCtx, source?: Source) => !!source && ctx.api.kind === 'records' && (ctx.api as RecordsApi).queries[source.query]?.kind === 'directory';

function Input(props: InputProps) {
  return props.input.type === 'ref' && isDirectory(props.ctx, props.source) ? <DirectoryPicker {...props} source={props.source!} /> : <PlainInput {...props} />;
}

/** Wait after the last keystroke before asking the directory (a UI timing only). */
const SEARCH_DEBOUNCE_MS = 250;

/**
 * The text typed in a directory search, the search it settles into after the debounce (`q`), and the page size read.
 * A new search and its first page are set together, and only when the search changes: a "More" asked meanwhile for the
 * same search is kept, and no larger read of the new search goes out first. `settled`: the text is the search read
 * (while it is not, a "More" would page the previous search).
 */
export function useDirectorySearch() {
  const [text, setText] = useState('');
  const [{ q, limit }, setRead] = useState({ q: '', limit: DIRECTORY_PAGE });
  useEffect(() => {
    const t = setTimeout(() => setRead((r) => (r.q === text.trim() ? r : { q: text.trim(), limit: DIRECTORY_PAGE })), SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(t);
  }, [text]);
  const setLimit = (f: (l: number) => number) => setRead((r) => ({ ...r, limit: f(r.limit) }));
  return { text, setText, q, limit, setLimit, settled: text.trim() === q };
}

/**
 * A reference picked from the people directory, as one field (G-PCB-21): a combobox with the field's label, which shows
 * who is chosen and, while open, the people the server answers for what is typed, a page at a time ("More" while
 * another page follows). The arrows move through the people, Enter picks the one marked (it never submits the form),
 * Escape or leaving the field closes it and keeps the choice; emptying the field clears it. Shows only what the answer
 * holds: no count, no "and N others", and a refusal reads the same whatever its cause.
 */
function DirectoryPicker({ ctx, input: i, source, formId, label, value, set, errors, notes }: InputProps & { source: Source }) {
  const id = `${formId}-${i.name}`;
  const { setText, q, limit, setLimit, settled } = useDirectorySearch();
  const [open, setOpen] = useState(false);
  const [typed, setTyped] = useState<string | null>(null);
  const [at, setAt] = useState(-1);
  const [chosen, setChosen] = useState<{ value: string; label: string } | null>(null);
  const field = useRef<HTMLInputElement>(null);
  // read once the field is opened: a form with several people reads none of them before
  const { res, loading } = useBinding({}, ctx, { q, limit: String(limit) }, open ? source.query : undefined);
  const options = !open || res.error ? [] : res.rows.map((r) => ({ value: String(r[source.value] ?? ''), label: String(r[source.label] ?? ''), site: r.site ? String(r.site) : '' })).filter((o) => o.value && o.label);
  const described = describedBy(id, { errors, notes }, open && res.error && `${id}-refused`);
  const type = (t: string | null) => (setTyped(t), setText(t ?? ''), setAt(-1));
  const root = useRef<HTMLDivElement>(null);
  const afterPress = useAfterPress();
  // the field shows who is sent at once; the list goes once the press that left it has ended
  const leave = () => {
    // emptied and left: nobody is chosen
    if (typed !== null && typed.trim() === '' && value) (setChosen(null), set(''));
    setTyped(null);
    setAt(-1);
    afterPress(() => {
      if (root.current?.contains(document.activeElement)) return;
      setText('');
      setOpen(false);
    });
  };
  const pick = (o: { value: string; label: string }) => (setChosen({ value: o.value, label: o.label }), set(o.value), type(null), setOpen(false));
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === 'Enter') {
      e.preventDefault();
      if (open && options[at]) pick(options[at]);
    } else if (e.key === 'Escape' && open) {
      // the drawer around the form stays open: this Escape is the list's (`data-escape`)
      type(null);
      setOpen(false);
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (!open) setOpen(true);
      else if (options.length) setAt((n) => (e.key === 'ArrowDown' ? (n + 1) % options.length : n <= 0 ? options.length - 1 : n - 1));
    }
  };
  return (
    <div className="ff picker ref-picker" data-input={i.name} data-picker="directory" ref={root} aria-busy={loading || undefined} onBlur={(e) => open && !e.currentTarget.contains(e.relatedTarget as Node | null) && leave()}>
      <label htmlFor={id} className="ff-label">
        {label}
      </label>
      <input
        id={id}
        ref={field}
        role="combobox"
        data-escape={open ? 'own' : undefined}
        autoComplete="off"
        aria-expanded={open}
        aria-controls={`${id}-options`}
        aria-autocomplete="list"
        aria-activedescendant={open && options[at] ? `${id}-o${at}` : undefined}
        aria-required={i.required || undefined}
        aria-invalid={errors?.length ? true : undefined}
        aria-describedby={described}
        placeholder={ctx.s('form.choose', '—')}
        value={typed ?? (value && chosen?.value === value ? chosen.label : '')}
        onFocus={(e) => (open || e.currentTarget.select(), setOpen(true))}
        onClick={() => setOpen(true)}
        onChange={(e) => (setOpen(true), type(e.target.value))}
        onKeyDown={onKeyDown}
      />
      {open && (
        <ul id={`${id}-options`} role="listbox" aria-label={label} className="ref-options">
          {options.map((o, n) => (
            // the field keeps the focus: the press picks before the field could be left
            <li key={o.value} id={`${id}-o${n}`} role="option" aria-selected={o.value === value} data-at={n === at || undefined} ref={n === at ? (el) => el?.scrollIntoView({ block: 'nearest' }) : undefined} onMouseDown={(e) => e.preventDefault()} onClick={() => pick(o)}>
              {o.site ? `${o.label} · ${o.site}` : o.label}
            </li>
          ))}
        </ul>
      )}
      {open && res.more && !res.error && !loading && settled && (
        // the button goes while its page is read: the field takes the focus back, so the list stays open
        <MoreOrNarrow ctx={ctx} limit={limit} setLimit={(f) => (field.current?.focus(), setLimit(f))} />
      )}
      {open && res.error && (
        <span id={`${id}-refused`} className="meta" role="status" data-refused>
          {interpolate(ctx.s(`reason.${res.error.code}`, res.error.code), res.error.params)}
        </span>
      )}
      {open && !loading && !res.error && options.length === 0 && (
        <span className="meta" role="status" data-none>
          {q ? ctx.s('picker.none', 'No match.') : ctx.s('directory.empty', 'Nobody to show.')}
        </span>
      )}
      {errors?.length ? (
        <span id={`${id}-err`} className="ff-error" role="alert">
          {errors.join(' ')}
        </span>
      ) : null}
      <Notes id={`${id}-notes`} notes={notes} />
    </div>
  );
}

function PlainInput({ ctx, call, input: i, source, formId, label, value, set, errors, notes }: InputProps) {
  const id = `${formId}-${i.name}`;
  // a reference picks from its source's rows (none when the page gives no source, or Cedar removed it)
  const rows = useBinding({}, ctx, {}, i.type === 'ref' ? source?.query : undefined).res.rows;
  const err = (
    <>
      {errors?.length ? (
        <span id={`${id}-err`} className="ff-error" role="alert">
          {errors.join(' ')}
        </span>
      ) : null}
      <Notes id={`${id}-notes`} notes={notes} />
    </>
  );
  const described = describedBy(id, { errors, notes });
  // several references of one source (G-PCB-14), as the records form picks them; none to pick when the page names no source
  if (i.type === 'list')
    return (
      <div className="ff" data-input={i.name}>
        <label htmlFor={id} className="ff-label">
          {label}
        </label>
        {source ? (
          <MultiPicker m={{ label, required: i.required } as any} f={{ picker: { query: source.query } }} id={id} ctx={ctx} value={value.split(',').filter(Boolean)} described={described} err={errors?.join(' ') || undefined} text={(r) => optionLabel(r, source.label, ctx.locale)} set={(v) => set(v.join(','))} />
        ) : (
          <input id={id} disabled value="" readOnly />
        )}
        {err}
      </div>
    );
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
                {optionLabel(r, source.label, ctx.locale)}
              </option>
            ))}
        </select>
        {err}
      </div>
    );
  // a time of day (G-PCW-36): the browser's time input, minutes sent
  const type = i.widget === 'minutes' ? 'time' : i.type === 'int' ? 'number' : i.type === 'text' ? 'text' : i.type === 'datetime' ? 'datetime-local' : i.type;
  return (
    <div className="ff" data-input={i.name}>
      <label htmlFor={id} className="ff-label">
        {label}
      </label>
      <input id={id} type={type} step={i.widget === 'minutes' ? 60 : i.type === 'int' ? 1 : undefined} value={value} required={i.required} aria-invalid={errors?.length ? true : undefined} aria-describedby={described} onChange={(e) => set(e.target.value)} />
      {err}
    </div>
  );
}

/** The next page while one follows, up to the most one read returns; past that, a hint to narrow the search. */
export function MoreOrNarrow({ ctx, limit, setLimit }: { ctx: RenderCtx; limit: number; setLimit: (f: (l: number) => number) => void }) {
  if (limit >= DIRECTORY_MAX_PAGE)
    return (
      <span className="meta" data-narrow>
        {ctx.s('picker.narrow', 'Type more of the name to narrow the list.')}
      </span>
    );
  return (
    <button type="button" className="btn picker-more" onClick={() => setLimit((l) => Math.min(l + DIRECTORY_PAGE, DIRECTORY_MAX_PAGE))}>
      {ctx.s('picker.more', 'More')}
    </button>
  );
}
