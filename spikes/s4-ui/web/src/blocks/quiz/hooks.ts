// What `quiz@1` shows, for the web and native renderers: the questions of the page's quiz, or that they are being read,
// or why they are not. A page reads its data again after every command: the quiz being played stays as it is meanwhile.
import { useRef } from 'react';
import type { ReasonCode } from '@s4/schema';
import type { Row } from '@s4/runtime';
import { bindingArgs, type RenderCtx } from '@s4/runtime/host';
import { questionsOf, QUIZ_ARGS, sharesOf, type Question, type Shares } from './logic.ts';

export interface Read {
  rows: readonly Row[];
  total?: number;
  loading: boolean;
  error?: ReasonCode | null;
}
type Shown = { asked: string; questions: Question[]; shares: Shares; left: number };
export type Quiz = { state: 'loading' | 'empty' } | { state: 'error'; error: ReasonCode } | ({ state: 'ready' } & Shown);

export function useQuiz(p: any, ctx: RenderCtx, read: Read): Quiz {
  const kept = useRef<{ place: string; quiz: Shown } | null>(null);
  const args = bindingArgs(p, ctx, QUIZ_ARGS);
  const asked = args && JSON.stringify([p.query, args]);
  const place = JSON.stringify([ctx.doc.page, ctx.scope.params]);
  if (ctx.pageLoading || (args && read.loading)) {
    const k = kept.current;
    // the same quiz read again: the page's record is empty until it comes back, and so is what narrows the list
    return k && k.place === place && (!asked || asked === k.quiz.asked) ? { state: 'ready', ...k.quiz } : { state: 'loading' };
  }
  // The record the list is narrowed by was refused, or its read failed: said, never "no questions".
  const refused = Object.values<string>(p.filter_from ?? {}).map((v) => ctx.data[v.split('.')[0]]?.error).find(Boolean);
  const error = args ? read.error : refused;
  const questions = error || !asked ? [] : questionsOf(read.rows, p.fields);
  if (!asked || error || questions.length === 0) {
    kept.current = null;
    return error ? { state: 'error', error } : { state: 'empty' };
  }
  const quiz = { asked, questions, shares: sharesOf(p, ctx.scope), left: Math.max(0, (read.total ?? 0) - read.rows.length) };
  kept.current = { place, quiz };
  return { state: 'ready', ...quiz };
}

/** One game per quiz: other questions start a new one, the same ones read again do not. */
export const gameKey = (q: Shown): string => JSON.stringify([q.asked, q.questions.map((x) => x.id)]);
