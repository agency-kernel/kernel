import { z } from 'zod';
import { Args, essential, Label, map } from '../common.ts';
import { BindingRef, QueryRef } from '../refs.ts';

/** Most questions one quiz asks: what one page of a list holds. */
export const QUIZ_MAX = 100;

const Percent = z.number().int().min(1).max(100);

/** `quiz@1` (k-media-catalogue-fields): the rows of a list asked one at a time, each with its answers, and a score at
 *  the end. It is worked out here, on the reader's device, from the right answers the list holds: the block runs no
 *  command, sends nothing and keeps nothing. Practice, never an exam. */
export const QuizProps = z
  .object({
    /** The questions, in the list's order. */
    query: QueryRef,
    args: Args.optional(),
    /** Narrows the list to the page's record (the quiz). Essential: a reader who may not read it gets no block. */
    filter_from: essential(map(BindingRef).optional()),
    title: Label.optional(),
    /** Each row's question, its answers in order (an empty one is not drawn), the number of the right one (1 is the
     *  first field of `answers`), and what is shown once answered. */
    fields: z.object({ question: z.string(), answers: z.array(z.string()).min(2).max(10), right: z.string(), explanation: z.string().optional() }).strict(),
    /** The share of right answers, in percent, that passes (default 50) and that wins the trophy (default 80). */
    pass_percent: Percent.optional(),
    trophy_percent: Percent.optional(),
    /** The quiz's own shares, read from the page's record; the ones above hold where it has none. */
    pass_from: BindingRef.optional(),
    trophy_from: BindingRef.optional(),
    /** What the result says, by share: trophy, passed, or below. */
    results: z.object({ trophy: Label.optional(), passed: Label.optional(), retry: Label.optional() }).strict().optional(),
    empty: z.object({ label: Label }).strict().optional(),
  })
  .strict();
