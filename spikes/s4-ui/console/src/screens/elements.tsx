import { useEffect, useRef, useState } from 'react';
import type { SKey, ST } from './i18n';
import { SupportDetails } from './support';
import { entryOf, general, move, partialOrder, setEntry, setLabel, type Doc, type Element, type PreviewNode, type Screen } from './model';

/**
 * The Screens page's element list (owner's design 21 Dec): one row per element of the selected screen, in the
 * draft's order: its kind, up and down, its text in the chosen language (blue border once the tenant has its own,
 * the pack's text as placeholder and note) and its visibility switch. The switch is locked for a required field of a
 * form ("can be renamed, not hidden") and for a field the previewed role cannot read ("access rule, can't be shown
 * here"): the overlay only drops and reorders, it never widens access. It is also locked for the last field shown
 * of a form, table or filter bar, which the apps would show whole with none left. "Reset screen to pack" drops every change
 * of the screen. Every change goes to the draft at once.
 */
type Texts = Map<string, Screen['texts'][number]>;

const KIND: Record<string, 'kind.column' | 'kind.filter'> = { table: 'kind.column', filters: 'kind.filter' };
/** The blocks the apps show whole when every field is hidden (overlay.ts blockProps); a detail block shows none. */
const FALLS_BACK = new Set(['form', 'table', 'filters']);

/** The fields the preview flags `internal` (the previewed role cannot read them), as `node.field`. */
function denied(n: PreviewNode, out = new Set<string>()): Set<string> {
  for (const f of n.fields) if (f.internal) out.add(`${n.id}.${f.name}`);
  for (const c of n.children) denied(c, out);
  return out;
}

/** What a block is, in plain words: the block's own kind, never its id. */
const BLOCKS: Record<string, SKey> = {
  detail: 'screens.block.detail', filters: 'screens.block.filters', form: 'screens.block.form', history: 'screens.block.history',
  split: 'screens.block.split', stack: 'screens.block.stack', table: 'screens.block.table', tabs: 'screens.block.tabs',
};
export const blockName = (block: string, t: ST) => t(BLOCKS[block] ?? 'screens.block.other');

/** Each section's name on one screen: its kind, numbered in page order when the kind repeats ("Form 1", "Form 2"). */
export function sectionNames(root: Element, t: ST): Map<string, string> {
  const all: Element[] = [];
  const walk = (e: Element) => e.children.forEach((k) => (all.push(k), walk(k)));
  walk(root);
  const count = new Map<string, number>();
  for (const e of all) count.set(e.block, (count.get(e.block) ?? 0) + 1);
  const seen = new Map<string, number>();
  return new Map(
    all.map((e) => {
      const n = (seen.get(e.block) ?? 0) + 1;
      seen.set(e.block, n);
      const kind = blockName(e.block, t);
      return [e.id, (count.get(e.block) ?? 0) > 1 ? t('screens.block.numbered', { kind, n }) : kind];
    }),
  );
}

type Common = {
  page: string;
  draft: Doc;
  lang: string;
  texts: Texts;
  locked: Set<string>;
  role: string;
  sel: string;
  setSel: (id: string) => void;
  save: (d: Doc) => void;
  sections: Map<string, string>;
  t: ST;
};

export function Elements({ s, name, draft, lang, role, sel, setSel, save, t }: {
  s: Screen;
  name: string;
  draft: Doc;
  lang: string;
  role: string;
  sel: string;
  setSel: (id: string) => void;
  save: (d: Doc) => void;
  t: ST;
}) {
  const texts: Texts = new Map(s.texts.map((x) => [x.key, x]));
  const locked = role ? denied(s.preview) : new Set<string>();
  const reset = () => {
    // back to the standard screen for everyone: an entry made for a target is not shown here, so it stays
    let d: Doc = { ...draft, nodes: (draft.nodes ?? []).filter((e) => e.page !== s.page || !general(e)) };
    for (const k of texts.keys()) for (const l of Object.keys(d.labels)) d = setLabel(d, l, k, undefined);
    save(d);
  };
  const c: Common = { page: s.page, draft, lang, texts, locked, role, sel, setSel, save, sections: sectionNames(s.elements, t), t };
  return (
    <section className="card elements" aria-label={t('screens.elements')}>
      <div className="el-head">
        <div>
          <h2>
            {name} · {lang.toUpperCase()}
          </h2>
          <SupportDetails names={[s.page, s.route]} />
        </div>
        <button type="button" className="link" onClick={reset}>
          {t('screens.reset_screen')}
        </button>
      </div>
      <Node e={s.elements} c={c} />
    </section>
  );
}

function Node({ e, c, parent }: { e: Element; c: Common; parent?: Element }) {
  const { page, draft, lang, texts, locked, role, sel, t } = c;
  const entry = entryOf(draft, page, e.id);
  const fields = partialOrder(e.fields, entry?.field_order, (f) => f.name);
  const kids = partialOrder(e.children, entry?.child_order, (k) => k.id);
  const names = e.fields.map((f) => f.name);
  const edit = (node: string, change: Parameters<typeof setEntry>[3]) => c.save(setEntry(draft, page, node, change));
  const hidden = entry?.hidden ?? false;
  return (
    <>
      {parent && (
        <Row
          id={`${parent.id}/${e.id}`}
          kind={t('screens.kind.section')}
          name={c.sections.get(e.id) ?? blockName(e.block, t)}
          support={e.id}
          note={t('screens.note.block')}
          on={!hidden}
          lock={null}
          onToggle={() => edit(e.id, (x) => ({ ...x, hidden: !hidden }))}
          onMove={(by) => {
            const order = entryOf(draft, page, parent.id)?.child_order;
            edit(parent.id, (x) => ({ ...x, child_order: move(parent.children.map((k) => k.id), order, e.id, by) }));
          }}
          selected={sel === e.id}
          t={t}
        />
      )}
      {!hidden &&
        fields.map((f) => {
          const id = `${e.id}.${f.name}`;
          const text = f.key ? texts.get(f.key) : undefined;
          const pack = text?.pack[lang] ?? text?.pack.en ?? f.name;
          const own = f.key ? draft.labels[lang]?.[f.key] : undefined;
          const off = entry?.hide_fields?.includes(f.name) ?? false;
          const required = e.block === 'form' && f.required;
          const no = locked.has(id);
          // a form, a table or a filter bar with no field left shows them all in the apps (overlay.ts blockProps), a
          // detail block shows none: the last one shown stays only where it falls back; a form's required fields stay
          const last = FALLS_BACK.has(e.block) && !off && e.fields.filter((x) => (e.block === 'form' && x.required) || !entry?.hide_fields?.includes(x.name)).length === 1;
          const lock = no ? t('screens.note.denied', { role }) : required ? t('screens.note.required') : last ? t('screens.note.last_shown') : null;
          const key = f.key;
          return (
            <Row
              key={id}
              id={id}
              kind={t(`screens.${KIND[e.block] ?? 'kind.field'}`)}
              name={pack}
              note={lock ?? (own !== undefined ? t('screens.note.pack', { text: pack }) : t('screens.note.pack_same'))}
              on={!off && !no}
              lock={lock}
              warn={no ? 'denied' : required ? 'required' : undefined}
              text={
                key
                  ? { value: own ?? '', placeholder: pack, own: own !== undefined, commit: (v) => c.save(setLabel(draft, lang, key, v.trim() && v !== pack ? v : undefined)) }
                  : undefined
              }
              onToggle={() =>
                edit(e.id, (x) => ({ ...x, hide_fields: off ? x.hide_fields?.filter((n) => n !== f.name) : [...(x.hide_fields ?? []), f.name] }))
              }
              onMove={(by) => edit(e.id, (x) => ({ ...x, field_order: move(names, entry?.field_order, f.name, by) }))}
              onFocus={() => c.setSel(id)}
              selected={sel === id}
              t={t}
            />
          );
        })}
      {!hidden && kids.map((k) => <Node key={k.id} e={k} c={c} parent={e} />)}
    </>
  );
}

function Row({ id, kind, name, support, note, on, lock, warn, text, onToggle, onMove, onFocus, selected, t }: {
  id: string;
  kind: string;
  name: string;
  /** The id support asks for, under a Details fold. */
  support?: string;
  note: string;
  on: boolean;
  /** Why the switch is locked, or null. */
  lock: string | null;
  warn?: 'denied' | 'required';
  text?: { value: string; placeholder: string; own: boolean; commit: (v: string) => void };
  onToggle: () => void;
  onMove: (by: -1 | 1) => void;
  onFocus?: () => void;
  selected: boolean;
  t: ST;
}) {
  const box = useRef<HTMLInputElement>(null);
  const [v, setV] = useState(text?.value ?? '');
  useEffect(() => setV(text?.value ?? ''), [text?.value]);
  useEffect(() => {
    if (selected && box.current && document.activeElement !== box.current) {
      box.current.scrollIntoView({ block: 'nearest' });
      box.current.focus();
    }
  }, [selected]);
  const commit = () => text && v !== text.value && text.commit(v);
  return (
    <div className={`el-row${selected ? ' selected' : ''}${on ? '' : ' off'}`} data-el={id}>
      <div className="el-moves">
        <button type="button" className="icon" aria-label={t('screens.move_up', { name })} onClick={() => onMove(-1)}>
          ↑
        </button>
        <button type="button" className="icon" aria-label={t('screens.move_down', { name })} onClick={() => onMove(1)}>
          ↓
        </button>
      </div>
      <div className="el-main">
        {text ? (
          <input
            ref={box}
            className={text.own ? 'own' : undefined}
            aria-label={t('screens.text_for', { name })}
            value={v}
            placeholder={text.placeholder}
            onChange={(e) => setV(e.target.value)}
            onFocus={onFocus}
            onBlur={commit}
            onKeyDown={(e) => e.key === 'Enter' && commit()}
          />
        ) : (
          <span className="el-name">{name}</span>
        )}
        <span className={`el-note${warn ? ` ${warn}` : ''}`}>
          <b>{kind}</b> · {note}
        </span>
        {support && <SupportDetails names={[support]} />}
      </div>
      <button
        type="button"
        className="switch"
        role="switch"
        aria-checked={on}
        aria-disabled={lock ? true : undefined}
        aria-label={t('screens.visible', { name })}
        title={lock ?? undefined}
        onClick={() => !lock && onToggle()}
      />
    </div>
  );
}
