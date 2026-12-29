// `board@1` on native (k-assign-board-ui): the columns one under another, each card a button; a card picked shows
// where it can go, one button per column. The same proposal, moves and save as the web (hooks.ts).
import { useEffect, useRef, useState } from 'react';
import { View } from 'react-native';
import { interpolate } from '@s4/runtime';
import { useHoldPopups, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { BlockState, Btn, Card, ErrorState, H, Txt, useT } from '../../../../native/src/blocks/kit.tsx';
import { reasonText } from '../../../../native/src/blocks/records/logic.ts';
import { problemText, useBoard } from './hooks.ts';
import { LEFT } from './logic.ts';

export function NativeBoard({ node, ctx }: NodeProps) {
  const p = node.props;
  const th = useT();
  const view = useBoard(p, ctx);
  // ADR 036: no popup over moves not saved yet, nor over a save on its way
  useHoldPopups(view.state === 'ready' && (view.changed || view.saving));
  return (
    <Card style={{ gap: th.space(3) }}>
      <View testID={`node-${node.id}`} style={{ gap: th.space(3) }}>
        {p.title ? <H level={2}>{p.title}</H> : null}
        {view.state === 'loading' ? <BlockState kind="loading" ctx={ctx} /> : null}
        {view.state === 'error' ? (
<ErrorState ctx={ctx} error={view.error} />
        ) : null}
        {view.state === 'ready' ? <Columns p={p} ctx={ctx} view={view} /> : null}
      </View>
    </Card>
  );
}

type Ready = Extract<ReturnType<typeof useBoard>, { state: 'ready' }>;

function Columns({ p, ctx, view }: { p: any; ctx: RenderCtx; view: Ready }) {
  const th = useT();
  const [picked, setPicked] = useState<string | null>(null);
  // a card moved is drawn in another column: its own box takes the focus, so a screen reader keeps its place
  const boxes = useRef(new Map<string, View | null>());
  useEffect(() => {
    if (view.moved) (boxes.current.get(view.moved) as any)?.focus?.();
  }, [view.moved, view.board]);
  const { board } = view;
  const leftName = p.left?.label ?? ctx.s('board.left', 'Not placed');
  const name = (col: string) => (col === LEFT ? leftName : view.column(board.columns.find((c) => c.id === col)?.owner ?? null));
  const columns = [...board.columns.map((c) => ({ id: c.id, title: view.column(c.owner), frozen: c.frozen, cards: c.cards })), { id: LEFT, title: leftName, frozen: false, cards: board.left }];
  const small = { fontSize: th.small, color: th.c('text.muted') };
  return (
    <View style={{ gap: th.space(3) }}>
      {columns.map((col) => (
        <View key={col.id || 'left'} testID={`board-column-${col.id || 'left'}`} style={{ gap: th.space(2) }}>
          <H level={3}>{`${col.title} ${interpolate(ctx.s('board.count', '({n})'), { n: String(col.cards.length) })}`}</H>
          {col.frozen ? <Txt style={small}>{ctx.s('board.frozen', 'Fixed: its cards stay where they are.')}</Txt> : null}
          {col.cards.length === 0 ? <Txt style={small}>{ctx.s('board.empty', 'Nobody yet')}</Txt> : null}
          {col.cards.map((c) => {
            const who = view.card(c.id);
            const why = view.because(c.why);
            const to = view.targets(c.id).filter((t) => t !== col.id);
            const open = picked === c.id;
            return (
              <View key={c.id} testID={`board-card-${c.id}`} ref={(v) => void boxes.current.set(c.id, v)} tabIndex={-1} style={{ gap: th.space(1) }}>
                {to.length > 0 ? <Btn label={who} expanded={open} onPress={() => setPicked(open ? null : c.id)} /> : <Txt style={{ fontWeight: (th.t['font.weight.strong'] ?? '600') as any }}>{who}</Txt>}
                {why ? <Txt style={small}>{why}</Txt> : null}
                {open ? (
                  <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(2) }}>
                    {to.map((t) => (
                      <Btn
                        key={t || 'left'}
                        label={name(t)}
                        name={interpolate(ctx.s('board.put_who_in', '{name}: put in {column}'), { name: who, column: name(t) })}
                        onPress={() => {
                          setPicked(null);
                          view.place(c.id, t);
                        }}
                      />
                    ))}
                  </View>
                ) : null}
              </View>
            );
          })}
        </View>
      ))}
      {view.namesFailed ? <Txt style={small}>{ctx.s('board.names_unread', 'Some names could not be read.')}</Txt> : null}
      {board.truncated ? <Txt style={small}>{ctx.s('board.truncated', 'These suggestions may rest on an incomplete history.')}</Txt> : null}
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(2) }}>
        <Btn label={p.propose?.label ?? ctx.s('board.propose', 'Propose')} disabled={view.saving} onPress={view.propose} />
        {view.save ? <Btn primary label={p.save?.label ?? ctx.s('board.save', 'Save')} disabled={!view.changed || view.saving || view.asking || view.unread} onPress={view.save} /> : null}
        {view.problem ? <Btn label={ctx.s('board.read_again', 'Read again')} disabled={view.saving || view.asking} onPress={view.reread} /> : null}
      </View>
      <View role="status">
        <Txt style={small}>{view.problem?.step === 'unsure' ? '' : view.saved && view.unread && view.problem ? ctx.s('board.saved_unread', 'Saved. Read the board again to go on.') : view.saved ? ctx.s('board.saved', 'Saved') : view.changed ? ctx.s('board.unsaved', 'Changes not saved') : ''}</Txt>
      </View>
      {view.problem ? (
        <View role="alert">
          <Txt>{problemText(ctx.s, view.problem, (k, d, params) => reasonText(ctx.s, null, k, params, d))}</Txt>
        </View>
      ) : null}
    </View>
  );
}
