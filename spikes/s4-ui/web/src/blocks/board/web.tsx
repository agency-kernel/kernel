// `board@1` on the web (k-assign-board-ui): the columns side by side (wrapped, one under another on a phone), each card
// with its name, why the server put it there, and a "Put in" choice; a mouse may drag it too. "Propose" asks the
// server again; "Save" keeps the board. A frozen column says so and keeps its cards.
import { useEffect, useId, useRef, useState } from 'react';
import { interpolate } from '@s4/runtime';
import { useHoldPopups, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { BlockState, ErrorState } from '../../block-state.tsx';
import { reasonText } from '../../../../native/src/blocks/records/logic.ts';
import { problemText, useBoard } from './hooks.ts';
import { LEFT, type Card } from './logic.ts';
import './styles.css';

export function BoardBlock({ node, ctx }: NodeProps) {
  const p = node.props;
  const view = useBoard(p, ctx);
  // ADR 036: no popup over moves not saved yet, nor over a save on its way
  useHoldPopups(view.state === 'ready' && (view.changed || view.saving));
  const title = p.title ?? ctx.s('board.title', 'Board');
  return (
    <section className="block board" data-node={node.id} aria-label={title} aria-busy={view.state === 'loading' || (view.state === 'ready' && view.saving) || undefined}>
      {p.title && <h2>{p.title}</h2>}
      {view.state === 'loading' && <BlockState kind="loading" ctx={ctx} />}
      {view.state === 'error' && (
<ErrorState ctx={ctx} error={view.error} />
      )}
      {view.state === 'ready' && <Columns p={p} ctx={ctx} view={view} />}
    </section>
  );
}

type Ready = Extract<ReturnType<typeof useBoard>, { state: 'ready' }>;

function Columns({ p, ctx, view }: { p: any; ctx: RenderCtx; view: Ready }) {
  const { board } = view;
  const [over, setOver] = useState<string | null>(null);
  const dragged = useRef<string | null>(null);
  const root = useRef<HTMLDivElement>(null);
  const proposeBtn = useRef<HTMLButtonElement>(null);
  // a card moved is now in another list: its choice takes the focus back, so the keys go on from where they were
  useEffect(() => {
    if (view.moved) root.current?.querySelector<HTMLSelectElement>(`[data-card="${CSS.escape(view.moved)}"] select`)?.focus();
  }, [view.moved, view.board]);
  const leftName = p.left?.label ?? ctx.s('board.left', 'Not placed');
  const name = (col: string) => (col === LEFT ? leftName : view.column(board.columns.find((c) => c.id === col)?.owner ?? null));
  const columns = [...board.columns.map((c) => ({ id: c.id, title: view.column(c.owner), frozen: c.frozen, cards: c.cards })), { id: LEFT, title: leftName, frozen: false, cards: board.left }];
  const drop = (to: string) => {
    const card = dragged.current;
    dragged.current = null;
    setOver(null);
    if (card) view.place(card, to);
  };
  return (
    <>
      <div className="board-columns" ref={root}>
        {columns.map((col) => (
          <section
            key={col.id || 'left'}
            className="board-column"
            data-column={col.id || 'left'}
            data-frozen={col.frozen || undefined}
            data-over={over === col.id || undefined}
            aria-label={col.title}
            onDragOver={(e) => {
              const card = dragged.current;
              if (!card || !view.targets(card).includes(col.id)) return;
              e.preventDefault();
              setOver(col.id);
            }}
            onDragLeave={() => setOver((o) => (o === col.id ? null : o))}
            onDrop={(e) => {
              e.preventDefault();
              drop(col.id);
            }}
          >
            <h3>
              {col.title} <span className="board-count">{interpolate(ctx.s('board.count', '({n})'), { n: String(col.cards.length) })}</span>
            </h3>
            {col.frozen && <p className="meta">{ctx.s('board.frozen', 'Fixed: its cards stay where they are.')}</p>}
            {col.cards.length === 0 ? (
              <p className="meta" data-empty>
                {ctx.s('board.empty', 'Nobody yet')}
              </p>
            ) : (
              <ul>
                {col.cards.map((c) => (
                  <CardItem key={c.id} card={c} ctx={ctx} view={view} name={name} at={col.id} onDrag={(id) => (dragged.current = id)} onDragEnd={() => ((dragged.current = null), setOver(null))} />
                ))}
              </ul>
            )}
          </section>
        ))}
      </div>
      {view.namesFailed && <p className="meta">{ctx.s('board.names_unread', 'Some names could not be read.')}</p>}
      {board.truncated && <p className="meta">{ctx.s('board.truncated', 'These suggestions may rest on an incomplete history.')}</p>}
      <div className="board-actions">
        <button ref={proposeBtn} type="button" className="btn" disabled={view.saving} onClick={view.propose}>
          {p.propose?.label ?? ctx.s('board.propose', 'Propose')}
        </button>
        {view.save && (
          <button type="button" className="btn primary" disabled={!view.changed || view.saving || view.asking || view.unread} onClick={view.save}>
            {p.save?.label ?? ctx.s('board.save', 'Save')}
          </button>
        )}
        {view.problem && (
          <button
            type="button"
            className="btn"
            disabled={view.saving || view.asking}
            onClick={() => {
              // the button goes once the board is read again: the focus stays in the board's actions
              proposeBtn.current?.focus();
              view.reread();
            }}
          >
            {ctx.s('board.read_again', 'Read again')}
          </button>
        )}
      </div>
      <p role="status" className="meta">
        {view.problem?.step === 'unsure' ? '' : view.saved && view.unread && view.problem ? ctx.s('board.saved_unread', 'Saved. Read the board again to go on.') : view.saved ? ctx.s('board.saved', 'Saved') : view.changed ? ctx.s('board.unsaved', 'Changes not saved') : ''}
      </p>
      {view.problem && <p role="alert">{problemText(ctx.s, view.problem, (k, d, params) => reasonText(ctx.s, null, k, params, d))}</p>}
    </>
  );
}

function CardItem({ card, ctx, view, name, at, onDrag, onDragEnd }: { card: Card; ctx: RenderCtx; view: Ready; name: (col: string) => string; at: string; onDrag: (id: string) => void; onDragEnd: () => void }) {
  const who = view.card(card.id);
  const why = view.because(card.why);
  const to = view.targets(card.id);
  const pick = useId();
  return (
    <li className="board-card" data-card={card.id} data-fixed={card.fixed || undefined} draggable={to.length > 0} onDragStart={(e) => (onDrag(card.id), e.dataTransfer.setData('text/plain', card.id))} onDragEnd={onDragEnd}>
      <span className="board-name">{who}</span>
      {why && <span className="meta board-why">{why}</span>}
      {to.length > 0 && (
        <span className="board-move">
          <label htmlFor={pick}>{ctx.s('board.put_in', 'Put in')}</label>
          {/* its name keeps the words shown ("put in") and says whose card it is */}
          <select id={pick} aria-label={interpolate(ctx.s('board.put_who', '{name}: put in'), { name: who })} value={at} onChange={(e) => view.place(card.id, e.target.value)}>
            {to.map((t) => (
              <option key={t || 'left'} value={t}>
                {name(t)}
              </option>
            ))}
          </select>
        </span>
      )}
    </li>
  );
}
