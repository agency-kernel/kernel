// What `board@1` shows, for the web and native renderers. It opens on the board as stored for the page's record;
// "Propose" asks the server again and puts its proposal in place of the moves not saved; "Save" sends the board on the
// version it was read at, and reads it again. Everything is per record: another record starts afresh. A call that
// fails, or whose connection is cut, says which step failed: the first read (with the page's Retry), a proposal, a
// save, or the read after an accepted save (the board is saved; it is read again before anything moves).
import { useEffect, useMemo, useRef, useState } from 'react';
import type { ReasonCode } from '@s4/schema';
import { evalArgs, type RecordsApi, type Row } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { differs, move, namesOf, placementOf, saveBody, targetsOf, type Board, type Placement } from './logic.ts';

const UNREADABLE: ReasonCode = { code: 'internal.error', params: {} };

/** Which step failed: a save refused or cut, a proposal that could not be made, a read that failed with a board shown. */
export type Problem = { step: 'save' | 'offer' | 'read'; error: ReasonCode };

/** A call's answer, a cut connection read as a failure of its own (api.call throws then). */
const settled = <T,>(p: Promise<T>) => p.catch(() => ({ ok: false as const, status: 0, errors: [UNREADABLE] }));

export type BoardView =
  | { state: 'loading' }
  | { state: 'error'; error: ReasonCode }
  | {
      state: 'ready';
      board: Board;
      changed: boolean;
      saving: boolean;
      /** A proposal on its way: nothing moves and nothing is saved meanwhile. */
      asking: boolean;
      saved: boolean;
      /** Saved, but the board could not be read again: nothing moves or saves until it is. */
      unread: boolean;
      problem: Problem | null;
      /** The card last moved, whose control takes the focus back. */
      moved: string | null;
      column: (owner: string | null) => string;
      card: (id: string) => string;
      because: (why: string | null) => string | null;
      /** Where a card may go now: nowhere while a save is on its way, or on a board that cannot be saved. */
      targets: (card: string) => string[];
      place: (card: string, to: string) => void;
      propose: () => void;
      /** Reads the stored board again (after a refused save or a failed read), dropping the moves not saved. */
      reread: () => void;
      /** Null where the board is read only. */
      save: (() => void) | null;
    };

/** The rows of one names list, read once per its args (the page's tick reads them again after a command). */
function useNames(spec: { query: string; args?: Record<string, string> }, ctx: RenderCtx): Row[] {
  const args = evalArgs(spec.args, ctx.scope);
  const key = JSON.stringify([spec.query, args, ctx.tick]);
  const [rows, setRows] = useState<{ key: string; rows: Row[] } | null>(null);
  useEffect(() => {
    let on = true;
    (ctx.api as RecordsApi)
      .query(spec.query, args)
      .then((r) => on && setRows({ key, rows: r.rows ?? [] }))
      .catch(() => on && setRows({ key, rows: [] }));
    return () => {
      on = false;
    };
  }, [key]);
  return rows?.rows ?? [];
}

/** One record's board: what was read, the person's work, and the save on its way. */
type Held = { id: string; read: Placement | null; error: ReasonCode | null; work: Board | null; saving: boolean; asking: boolean; saved: boolean; unread: boolean; problem: Problem | null; moved: string | null };
const fresh = (id: string): Held => ({ id, read: null, error: null, work: null, saving: false, asking: false, saved: false, unread: false, problem: null, moved: null });

export function useBoard(p: any, ctx: RenderCtx): BoardView {
  const api = ctx.api as RecordsApi;
  const readDecl = ctx.doc.calls?.[p.read.call];
  // the save is offered only where the document carries its call: a reader who may not make it has a board to read
  const saveDecl = p.save ? ctx.doc.calls?.[p.save.call] : undefined;
  const args = evalArgs(p.read.args, ctx.scope);
  // the record it is of: nothing is asked until the page's address names it
  const id = readDecl && Object.values(args).every((v) => typeof v === 'string' && v) ? JSON.stringify(args) : null;
  const [held, setHeld] = useState<Held | null>(null);
  const current = useRef<string | null>(id);
  current.current = id;
  const asked = useRef(0);
  /** Changes the held board of record `of`, never another's (an answer for a record left meanwhile is dropped). */
  const change = (of: string, f: (h: Held) => Held) => setHeld((h) => (current.current !== of ? h : f(h && h.id === of ? h : fresh(of))));
  /** Asks the server; `use` says which of its boards becomes the work. Only the last question counts. */
  const ask = (of: string, use: 'stored' | 'offer'): Promise<Placement | null> => {
    // a record no longer shown is never asked about (a save that ends after the page moved on)
    if (current.current !== of) return Promise.resolve(null);
    const n = ++asked.current;
    return settled(api.call(p.read.call, readDecl!, JSON.parse(of), {})).then((r) => {
      if (n !== asked.current || current.current !== of) return null;
      const read = r.ok ? placementOf(r.body) : null;
      const error = (r.ok ? null : r.errors[0]) ?? UNREADABLE;
      // a board already shown stays when a read fails: which step failed is said beside it
      change(of, (h) =>
        read
          ? { ...h, read, error: null, asking: false, unread: false, problem: null, work: read[use] }
          : h.read
            ? { ...h, asking: false, problem: { step: use === 'offer' ? 'offer' : 'read', error } }
            : { ...h, asking: false, error },
      );
      return read;
    });
  };
  useEffect(() => {
    if (id) void ask(id, 'stored');
  }, [id]);
  // the page's Retry (a refresh) reads a board that could not be read at first again
  const tick = useRef(ctx.tick);
  useEffect(() => {
    if (tick.current === ctx.tick) return;
    tick.current = ctx.tick;
    if (id && held?.id === id && (!held.read || held.unread)) void ask(id, 'stored');
  }, [ctx.tick]);
  const columnNames = useNames(p.columns, ctx);
  const cardNames = useNames(p.cards, ctx);
  const owners = useMemo(() => namesOf(columnNames, p.columns.label, p.columns.key), [columnNames]);
  const people = useMemo(() => namesOf(cardNames, p.cards.label, p.cards.key), [cardNames]);
  const h = held && held.id === id ? held : null;
  if (!id || !h || (!h.read && !h.error)) return { state: 'loading' };
  if (!h.read) return { state: 'error', error: h.error ?? UNREADABLE };
  const board = h.work ?? h.read.stored;
  const unnamed = ctx.s('board.unnamed', 'Unnamed');
  // saved but not read again: what is shown is stored, on a version not known yet
  const locked = h.saving || h.asking || h.unread;
  return {
    state: 'ready',
    board,
    changed: !h.unread && differs(board, h.read.stored),
    saving: h.saving,
    asking: h.asking,
    saved: h.saved,
    unread: h.unread,
    problem: h.problem,
    moved: h.moved,
    column: (owner) => (owner && owners.get(owner)) || unnamed,
    card: (c) => people.get(c) ?? unnamed,
    // the server's reason, in the agency's words; a code it has no text for is not shown
    because: (why) => (why ? ctx.s(`board.because.${why}`, '') || null : null),
    // a proposal on its way replaces the work: no move is made meanwhile, nor during a save
    targets: (card) => (saveDecl && !locked ? targetsOf(board, card) : []),
    place: (card, to) => {
      if (locked) return;
      change(id, (x) => ({ ...x, saved: false, problem: null, moved: card, work: move(x.work ?? x.read!.stored, card, to) }));
    },
    // asking again while a proposal is on its way is fine: only the last answer counts
    propose: () => {
      if (h.saving) return;
      change(id, (x) => ({ ...x, saved: false, problem: null, moved: null, asking: true }));
      void ask(id, 'offer');
    },
    reread: () => {
      if (h.saving || h.asking) return;
      change(id, (x) => ({ ...x, problem: null, moved: null, asking: true }));
      void ask(id, 'stored');
    },
    save: !saveDecl
      ? null
      : () => {
          if (locked || !differs(board, h.read!.stored)) return;
          const of = id;
          change(of, (x) => ({ ...x, saving: true, saved: false, problem: null }));
          void settled(api.call(p.save.call, saveDecl, JSON.parse(of), saveBody(board)))
            .then(async (r) => {
              if (!r.ok) return change(of, (x) => ({ ...x, saving: false, problem: { step: 'save', error: r.errors[0] ?? UNREADABLE } }));
              // accepted: it is saved, whatever the read after it gives; nothing moves until the stored board (and its
              // new version) is read
              change(of, (x) => ({ ...x, saving: false, saved: true, unread: true, moved: null }));
              await ask(of, 'stored');
            });
        },
  };
}

const STEP: Record<Problem['step'], [string, string]> = {
  save: ['board.not_saved', 'The board was not saved.'],
  offer: ['board.not_proposed', 'Nothing could be suggested.'],
  read: ['board.not_read', 'The board could not be read again.'],
};

/** What a failed step says: which step, then the server's reason in the agency's words where the texts have them (the
 *  board's own words for a refusal of its save first, `board.reason.<code>`, then the platform's). */
export function problemText(s: (k: string, f?: string) => string, p: Problem, reason: (code: string, fallback: string, params: Record<string, string>) => string): string {
  const [key, text] = STEP[p.step];
  const why = s(`board.reason.${p.error.code}`, '') || reason(p.error.code, '', p.error.params ?? {});
  return why ? `${s(key, text)} ${why}` : s(key, text);
}
