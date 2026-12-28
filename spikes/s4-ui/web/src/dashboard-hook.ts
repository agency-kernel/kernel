// k-dashboard-personal: the state of a personal grid, the same on web and native. What shows is the person's kept
// layout over the document's tiles, else the standard. Customise opens a draft: moves, sizes, hide and show change
// it; Save keeps it with the person (`PUT /v1/me/prefs`), Cancel drops it, Back to the standard removes it.
import { useEffect, useMemo, useState } from 'react';
import type { DocNode, DocPersonal, TileSize } from '@s4/schema';
import { arrange, dashboardKey, decodeLayout, dropTile, encodeLayout, keepOthers, shiftTile, sameLayout, type Tile } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import type { RecordsApi } from '@s4/runtime';

/** A tile's name for its controls: the block's title or label as the document holds it, else its id. */
export function tileName(c: any): string {
  const p = c?.props ?? {};
  for (const v of [p.title, p.label]) if (typeof v === 'string' && v) return v;
  return String(c?.id ?? '');
}

export type PersonalGridState = {
  /** The tiles in the order they show, with their sizes; hidden ones included (`shown: false`). */
  tiles: Tile[];
  /** The children by id. */
  byId: Map<string, DocNode & { span: number }>;
  personal: DocPersonal;
  /** Whether the person can arrange this grid: their preferences are kept (the records API) and their kept layout
   *  has been read, so a draft never starts from the standard over a layout they keep. */
  canKeep: boolean;
  editing: boolean;
  /** Save sent and not answered yet. */
  saving: boolean;
  /** The last Save or reset was not kept. */
  failed: boolean;
  /** The draft differs from what shows. */
  changed: boolean;
  /** The last change, for the live region: the tile and its place. */
  said: string;
  begin: () => void;
  abandon: () => void;
  save: () => void;
  reset: () => void;
  step: (id: string, by: number) => void;
  drop: (id: string, onto: string) => void;
  resize: (id: string, size: TileSize | null) => void;
  show: (id: string, shown: boolean) => void;
  hideable: (id: string) => boolean;
};

export function usePersonalGrid(node: { id: string; personal: DocPersonal; children: (DocNode & { span: number })[] }, ctx: RenderCtx): PersonalGridState {
  const p = node.personal;
  const ids = useMemo(() => node.children.map((c) => c.id), [node]);
  const byId = useMemo(() => new Map(node.children.map((c) => [c.id, c])), [node]);
  const key = ctx.api.kind === 'records' ? dashboardKey(ctx.doc.route, node.id) : null;
  const [read, setRead] = useState(false);
  const canKeep = !!key && read;
  const [kept, setKept] = useState<Tile[] | null>(null);
  const [draft, setDraft] = useState<Tile[] | null>(null);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const [said, setSaid] = useState('');
  useEffect(() => {
    if (!key) return;
    let live = true;
    void (ctx.api as RecordsApi).prefs().then((prefs) => {
      // a read that failed (null) leaves the grid as it is: a draft from the standard would replace what is kept
      if (!live || prefs === null) return;
      setKept(decodeLayout(prefs?.[key]));
      setRead(true);
    });
    return () => {
      live = false;
    };
  }, [key]); // eslint-disable-line react-hooks/exhaustive-deps
  const shown = arrange(ids, p, kept);
  // the draft over the tiles the document holds now: one that left it (another size) is not drawn, a new one comes in
  const tiles = draft ? arrange(ids, p, draft) : shown;
  const held = new Set(ids);
  // the draft as a whole: what shows, with what it holds for the tiles this size does not
  const whole = (d: Tile[]) => keepOthers(arrange(ids, p, d), d);
  const hideable = (id: string) => p.hideable.includes(id);
  const place = (list: Tile[], id: string) => {
    const vis = arrange(ids, p, list).filter((t) => t.shown);
    const n = vis.findIndex((t) => t.id === id) + 1;
    if (!n) return ctx.s('dashboard.hidden_one', '{name}: hidden').replace('{name}', tileName(byId.get(id)));
    return ctx.s('dashboard.place', '{name}: place {n} of {m}').replace('{name}', tileName(byId.get(id))).replace('{n}', String(n)).replace('{m}', String(vis.length));
  };
  // nothing changes while a save is on its way: what is kept is what was sent
  const edit = (f: (t: Tile[]) => Tile[], id?: string) =>
    saving ||
    setDraft((d) => {
      const next = f(d ? whole(d) : shown);
      if (id) setSaid(place(next, id));
      return next;
    });
  const keep = async (value: string | null, then: Tile[] | null) => {
    if (!key) return;
    setSaving(true);
    setFailed(false);
    const ok = await (ctx.api as RecordsApi).setPrefs({ [key]: value });
    setSaving(false);
    if (!ok) return setFailed(true);
    setKept(then);
    setDraft(null);
  };
  return {
    tiles,
    byId,
    personal: p,
    canKeep,
    editing: draft !== null,
    saving,
    failed,
    changed: draft !== null && !sameLayout(tiles, shown),
    said,
    begin: () => {
      setFailed(false);
      setSaid('');
      // with what is kept for the tiles this size does not hold, so a wider size shows them as kept
      setDraft(keepOthers(shown, kept));
    },
    abandon: () => {
      if (saving) return;
      setFailed(false);
      setDraft(null);
    },
    save: () => {
      // the draft holds what is kept for the tiles this size does not (begin), so it is kept as a whole
      if (draft) {
        const all = whole(draft);
        void keep(encodeLayout(all), all);
      }
    },
    // the standard again: the kept layout is removed, so a later standard reaches this person too
    reset: () => void keep(null, null),
    step: (id, by) => edit((t) => shiftTile(t, id, by, (x) => x.shown && held.has(x.id)), id),
    drop: (id, onto) => edit((t) => dropTile(t, id, onto), id),
    resize: (id, size) => edit((t) => t.map((x) => (x.id === id ? { ...x, size } : x))),
    // a tile that may not be hidden stays shown, whatever asks
    show: (id, on) => edit((t) => t.map((x) => (x.id === id ? { ...x, shown: on || !hideable(id) } : x)), id),
    hideable,
  };
}



