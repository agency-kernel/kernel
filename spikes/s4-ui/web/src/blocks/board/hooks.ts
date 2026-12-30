// What `board@1` shows, for the web and native renderers. It opens on the board as stored for the page's record;
// "Propose" asks the server again and puts its proposal in place of the moves not saved; "Save" sends the board on the
// version it was read at, and reads it again. Everything is per record: another record starts afresh. A call that
// fails, or whose connection is cut, says which step failed: the first read (with the page's Retry), a proposal, a
// save, or the read after an accepted save (the board is saved; it is read again before anything moves).
import { useEffect, useMemo, useRef, useState } from 'react';
import type { ReasonCode } from '@s4/schema';
import { evalArgs, type RecordsApi, type Row } from '@s4/runtime';
import { readTick, type RenderCtx } from '@s4/runtime/host';
import { differs, move, namesOf, placementOf, readNames, saveBody, shownIds, targetsOf, type Board, type Placement } from './logic.ts';

const UNREADABLE: ReasonCode = { code: 'internal.error', params: {} };

/** Which step failed: a save refused or cut, a proposal that could not be made, a read that failed with a board shown. */
/** A failed step. `unsure`: a save whose connection was cut, which may have reached the server. */
export type Problem = { step: 'save' | 'unsure' | 'offer' | 'read'; error: ReasonCode };

/** A call's answer, a cut connection read as a failure of its own (api.call throws then). */
/** A save answered so may have reached the server: no answer (a cut connection), or a gateway's in its place. */
const unsureOf = (status: number) => status === 0 || (status >= 502 && status <= 504);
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
      /** Some names could not be read: those read "Unnamed". */
      namesFailed: boolean;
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

type Names = { rows: Row[]; arrived: boolean; failed: boolean };
/** The rows of one names list for the ids the board shows, read once per its args and those ids (the page's tick
 *  reads them again after a command); a list longer than one page is named beyond it. The rows read so far stay
 *  while ids are added (a proposal); `arrived` once the read for these ids has ended. */
function useNames(spec: { query: string; args?: Record<string, string>; key?: string }, ids: readonly string[], ctx: RenderCtx): Names {
  const args = evalArgs(spec.args, ctx.scope);
  const key = JSON.stringify([spec.query, args, ids, readTick(ctx)]);
  const [names, setNames] = useState<{ key: string; rows: Row[]; failed: boolean } | null>(null);
  useEffect(() => {
    let on = true;
    if (!ids.length) return void setNames({ key, rows: [], failed: false });
    void readNames((a) => (ctx.api as RecordsApi).query(spec.query, a), args, ids, spec.key).then((r) => on && setNames({ key, ...r }));
    return () => {
      on = false;
    };
  }, [key]);
  return { rows: names?.rows ?? [], arrived: names?.key === key, failed: names?.key === key && names.failed };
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
  // the page's Retry, or a refresh that names this block, reads the stored board again: one that could not be read,
  // was saved and not read again, or has no move waiting to be saved (moves not saved are never dropped by it)
  const t = readTick(ctx);
  const tick = useRef(t);
  useEffect(() => {
    if (tick.current === t) return;
    tick.current = t;
    if (!id || held?.id !== id || held.saving || held.asking) return;
    if (held.read && !held.unread && held.work && differs(held.work, held.read.stored)) return;
    // locked until the answer, as Read again is: a move made while it reads would be replaced by it
    change(id, (x) => ({ ...x, asking: true }));
    void ask(id, 'stored');
  }, [t]);
  const shown = useMemo(() => shownIds(held && held.id === id ? held.read : null), [held?.id, held?.read, id]);
  const columnNames = useNames(p.columns, shown.owners, ctx);
  const cardNames = useNames(p.cards, shown.cards, ctx);
  const owners = useMemo(() => namesOf(columnNames.rows, p.columns.label, p.columns.key), [columnNames.rows]);
  const people = useMemo(() => namesOf(cardNames.rows, p.cards.label, p.cards.key), [cardNames.rows]);
  const h = held && held.id === id ? held : null;
  if (!id || !h || (!h.read && !h.error)) return { state: 'loading' };
  if (!h.read) return { state: 'error', error: h.error ?? UNREADABLE };
  const board = h.work ?? h.read.stored;
  const unnamed = ctx.s('board.unnamed', 'Unnamed');
  // a name on its way is not "Unnamed": that is said once the read for it has ended
  const naming = ctx.s('board.naming', '…');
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
    column: (owner) => (owner && owners.get(owner)) || (owner && !columnNames.arrived ? naming : unnamed),
    card: (c) => people.get(c) ?? (cardNames.arrived ? unnamed : naming),
    namesFailed: columnNames.failed || cardNames.failed,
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
              if (!r.ok) return change(of, (x) => ({ ...x, saving: false, problem: { step: unsureOf(r.status) ? 'unsure' : 'save', error: r.errors[0] ?? UNREADABLE } }));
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
  unsure: ['board.not_sure_saved', 'It is not certain that the board was saved: read it again to see.'],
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
