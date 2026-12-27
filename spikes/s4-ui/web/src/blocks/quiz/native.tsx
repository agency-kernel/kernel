// `quiz@1` on native: the same questions, one at a time, and the same score (logic.ts). Nothing is sent.
import { useEffect, useRef, useState } from 'react';
import { View } from 'react-native';
import { countText, interpolate, type EntityMeta } from '@s4/runtime';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { BlockState, Btn, Card, ErrorState, H, Txt, useMeta, useRecords, useT, type Records } from '../../../../native/src/blocks/kit.tsx';
import { gameKey, useQuiz } from './hooks.ts';
import { outcomeOf, QUIZ_ARGS, RESULT_TEXT, rightCount, type Question, type Shares } from './logic.ts';

export function NativeQuiz({ node, ctx }: NodeProps) {
  return <QuizView node={node} ctx={ctx} meta={useMeta(ctx, node.props.query)} data={useRecords(node.props, ctx, QUIZ_ARGS)} />;
}

export function QuizView({ node, ctx, meta, data }: { node: any; ctx: RenderCtx; meta: EntityMeta | null; data: Records }) {
  const p = node.props;
  const th = useT();
  const quiz = useQuiz(p, ctx, { ...data.res, loading: data.loading, error: data.error });
  return (
    <Card style={{ gap: th.space(3) }}>
      <View testID={`node-${node.id}`} style={{ gap: th.space(3) }}>
        {p.title ? <H level={2}>{p.title}</H> : null}
        {quiz.state === 'loading' ? <BlockState kind="loading" ctx={ctx} /> : null}
        {quiz.state === 'error' ? <ErrorState ctx={ctx} error={quiz.error} meta={meta} /> : null}
        {quiz.state === 'empty' ? <BlockState kind="empty" ctx={ctx} text={p.empty?.label} /> : null}
        {quiz.state === 'ready' ? <Play key={gameKey(quiz)} p={p} ctx={ctx} questions={quiz.questions} shares={quiz.shares} /> : null}
        {quiz.state === 'ready' && quiz.left > 0 ? <Txt style={{ fontSize: th.small, color: th.c('text.muted') }}>{countText(ctx, 'quiz.left_out', quiz.left, '{n} more questions are not asked')}</Txt> : null}
      </View>
    </Card>
  );
}

/** `start`: where the unit tests begin, answers already given. */
export function Play({ p, ctx, questions, shares, start = { given: [], at: 0 } }: { p: any; ctx: RenderCtx; questions: Question[]; shares: Shares; start?: { given: number[]; at: number } }) {
  const th = useT();
  const [given, setGiven] = useState<number[]>(start.given);
  const [at, setAt] = useState(start.at);
  // As on the web: the next question, or the result, holds the focus its button had. Never on arrival.
  const head = useRef<View>(null);
  const moved = useRef(false);
  useEffect(() => {
    if (moved.current) head.current?.focus?.();
    moved.current = false;
  }, [at]);
  const go = (to: number) => {
    moved.current = true;
    setAt(to);
  };
  const total = questions.length;
  const small = { fontSize: th.small, color: th.c('text.muted') };
  if (at === total) {
    const right = rightCount(questions, given);
    const { outcome, percent } = outcomeOf(right, total, shares);
    return (
      <View testID={`quiz-${outcome}`} style={{ gap: th.space(2) }}>
        <View ref={head} tabIndex={-1}>
          <H level={3}>{p.results?.[outcome] ?? ctx.s(`quiz.${outcome}`, RESULT_TEXT[outcome])}</H>
        </View>
        <Txt>{countText(ctx, 'quiz.score', right, '{n} right out of {total} ({percent}%)', { total: String(total), percent: String(percent) })}</Txt>
        <Btn primary label={ctx.s('quiz.again', 'Start again')} onPress={() => (setGiven([]), go(0))} />
      </View>
    );
  }
  const q = questions[at];
  const chosen = given[at];
  const done = chosen !== undefined;
  const marked = (n: number) => (!done ? '' : n === q.right ? ctx.s('quiz.right_answer', 'Right answer') : n === chosen ? ctx.s('quiz.your_answer', 'Your answer') : '');
  return (
    <View style={{ gap: th.space(2) }}>
      <Txt style={small}>{interpolate(ctx.s('quiz.progress', 'Question {n} of {total}'), { n: String(at + 1), total: String(total) })}</Txt>
      <View ref={head} tabIndex={-1}>
        <H level={3}>{q.text}</H>
      </View>
      {q.answers.map((a) => (
        <View key={a.n} style={{ gap: th.space(1) }}>
          {/* never drawn as disabled: once answered it is there to be read, and choosing again does nothing */}
          <Btn label={a.text} name={marked(a.n) ? `${a.text}, ${marked(a.n)}` : undefined} pressed={done ? a.n === chosen : undefined} onPress={() => !done && setGiven([...given, a.n])} />
          {marked(a.n) ? <Txt style={small}>{marked(a.n)}</Txt> : null}
        </View>
      ))}
      <View role="status" aria-live="polite" style={{ gap: th.space(1) }}>
        {done ? <Txt style={{ fontWeight: '600' }}>{chosen === q.right ? ctx.s('quiz.right', 'Right') : ctx.s('quiz.wrong', 'Not quite')}</Txt> : null}
        {done && q.explanation ? <Txt>{q.explanation}</Txt> : null}
      </View>
      {done ? <Btn primary label={at + 1 < total ? ctx.s('quiz.next', 'Next question') : ctx.s('quiz.finish', 'See the result')} onPress={() => go(at + 1)} /> : null}
    </View>
  );
}
