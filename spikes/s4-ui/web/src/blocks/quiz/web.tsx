// `quiz@1` on the web (k-media-catalogue-fields): one question at a time, its answers as buttons, what was right once
// one is chosen, and the score at the end. Nothing leaves the page: no command, no request but the list's own.
import { useEffect, useRef, useState } from 'react';
import { countText, interpolate } from '@s4/runtime';
import { useBinding, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { BlockState, ErrorState } from '../../block-state.tsx';
import { Icon } from '../../icons.tsx';
import { useMeta } from '../../records-blocks.tsx';
import { gameKey, useQuiz } from './hooks.ts';
import { outcomeOf, QUIZ_ARGS, RESULT_TEXT, rightCount, type Question, type Shares } from './logic.ts';
import './styles.css';

export function QuizBlock({ node, ctx }: NodeProps) {
  const p = node.props;
  const meta = useMeta(ctx, p.query);
  const { res, loading } = useBinding(p, ctx, QUIZ_ARGS);
  const quiz = useQuiz(p, ctx, { ...res, loading });
  return (
    <section className="block quiz" data-node={node.id} aria-busy={loading || undefined}>
      {p.title && <h2>{p.title}</h2>}
      {quiz.state === 'loading' && <BlockState kind="loading" ctx={ctx} />}
      {quiz.state === 'error' && <ErrorState ctx={ctx} error={quiz.error} meta={meta} />}
      {quiz.state === 'empty' && <p data-empty>{p.empty?.label ?? ctx.s('table.empty')}</p>}
      {quiz.state === 'ready' && (
        <>
          <Play key={gameKey(quiz)} p={p} ctx={ctx} questions={quiz.questions} shares={quiz.shares} />
          {quiz.left > 0 && (
            <p className="meta" data-left-out={quiz.left}>
              {countText(ctx, 'quiz.left_out', quiz.left, '{n} more questions are not asked')}
            </p>
          )}
        </>
      )}
    </section>
  );
}

function Play({ p, ctx, questions, shares }: { p: any; ctx: RenderCtx; questions: Question[]; shares: Shares }) {
  const [given, setGiven] = useState<number[]>([]);
  const [at, setAt] = useState(0);
  // The next question, or the result, is read out and holds the focus its button had. Never on arrival.
  const head = useRef<HTMLHeadingElement>(null);
  const moved = useRef(false);
  useEffect(() => {
    if (moved.current) head.current?.focus();
    moved.current = false;
  }, [at]);
  const go = (to: number) => {
    moved.current = true;
    setAt(to);
  };
  const total = questions.length;
  if (at === total) {
    const right = rightCount(questions, given);
    const { outcome, percent } = outcomeOf(right, total, shares);
    return (
      <div className="quiz-result" data-result={outcome}>
        <h3 ref={head} tabIndex={-1}>
          {outcome === 'trophy' && <Icon name="trophy" />} {p.results?.[outcome] ?? ctx.s(`quiz.${outcome}`, RESULT_TEXT[outcome])}
        </h3>
        <p data-score>{countText(ctx, 'quiz.score', right, '{n} right out of {total} ({percent}%)', { total: String(total), percent: String(percent) })}</p>
        <button
          type="button"
          className="btn primary"
          onClick={() => {
            setGiven([]);
            go(0);
          }}
        >
          {ctx.s('quiz.again', 'Start again')}
        </button>
      </div>
    );
  }
  const q = questions[at];
  const chosen = given[at];
  const done = chosen !== undefined;
  return (
    <div data-question={q.id}>
      <p className="meta">{interpolate(ctx.s('quiz.progress', 'Question {n} of {total}'), { n: String(at + 1), total: String(total) })}</p>
      <h3 ref={head} tabIndex={-1}>
        {q.text}
      </h3>
      <ul className="quiz-answers">
        {q.answers.map((a) => {
          const mark = !done ? undefined : a.n === q.right ? 'right' : a.n === chosen ? 'wrong' : undefined;
          return (
            <li key={a.n}>
              {/* once answered they stay in reach (their marks are read), and choosing again does nothing */}
              <button type="button" className="btn quiz-answer" data-answer={a.n} data-mark={mark} aria-pressed={done ? a.n === chosen : undefined} aria-disabled={done || undefined} onClick={() => !done && setGiven([...given, a.n])}>
                <span>{a.text}</span>
                {mark && <span className="quiz-mark">{mark === 'right' ? ctx.s('quiz.right_answer', 'Right answer') : ctx.s('quiz.your_answer', 'Your answer')}</span>}
              </button>
            </li>
          );
        })}
      </ul>
      <div role="status">
        {done && (
          <>
            <p className="quiz-verdict">{chosen === q.right ? ctx.s('quiz.right', 'Right') : ctx.s('quiz.wrong', 'Not quite')}</p>
            {q.explanation && <p data-explanation>{q.explanation}</p>}
          </>
        )}
      </div>
      {done && (
        <button type="button" className="btn primary" onClick={() => go(at + 1)}>
          {at + 1 < total ? ctx.s('quiz.next', 'Next question') : ctx.s('quiz.finish', 'See the result')}
        </button>
      )}
    </div>
  );
}
