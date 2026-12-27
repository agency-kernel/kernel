// `quiz@1` logic, shared by the web and native renderers and the unit tests. No I/O here: the score is worked out from
// the rows read, and goes nowhere.
import { evalArgs, type Row } from '@s4/runtime';
import { QUIZ_MAX } from '@s4/schema';

export const PASS_DEFAULT = 50;
export const TROPHY_DEFAULT = 80;

export interface Question {
  id: string;
  text: string;
  /** The answers given, each with its number: an empty one keeps its number and is not drawn. */
  answers: { n: number; text: string }[];
  right: number;
  explanation: string;
}
export type Shares = { pass: number; trophy: number };
export type Outcome = 'trophy' | 'passed' | 'retry';

/** The list control the block sends: all the questions one quiz may ask. */
export const QUIZ_ARGS: Record<string, string> = { limit: String(QUIZ_MAX) };

const said = (v: unknown): string => (v === null || v === undefined ? '' : String(v));

/** The questions that can be asked: one without a text, or whose right answer is not among those drawn, cannot. */
export function questionsOf(rows: readonly Row[], f: { question: string; answers: string[]; right: string; explanation?: string }): Question[] {
  return rows
    .map((r) => ({
      id: String(r.id),
      text: said(r[f.question]),
      answers: f.answers.map((a, i) => ({ n: i + 1, text: said(r[a]) })).filter((a) => a.text !== ''),
      right: /^\d+$/.test(said(r[f.right])) ? Number(r[f.right]) : 0,
      explanation: f.explanation ? said(r[f.explanation]) : '',
    }))
    .filter((q) => q.text !== '' && q.answers.length > 1 && q.answers.some((a) => a.n === q.right));
}

/** The shares to reach: the quiz's own, else the page's, else the defaults. The trophy never asks for less than passing. */
export function sharesOf(p: { pass_percent?: number; trophy_percent?: number; pass_from?: string; trophy_from?: string }, scope: Record<string, unknown>): Shares {
  const own = (from: string | undefined): number | undefined => {
    const n = from ? Number(evalArgs({ v: from }, scope).v || NaN) : NaN;
    return n >= 1 && n <= 100 ? n : undefined;
  };
  const pass = own(p.pass_from) ?? p.pass_percent ?? PASS_DEFAULT;
  return { pass, trophy: Math.max(pass, own(p.trophy_from) ?? p.trophy_percent ?? TROPHY_DEFAULT) };
}

/** How many of `given` (the number answered to each question, in order) are right. */
export const rightCount = (qs: readonly Question[], given: readonly number[]): number => qs.filter((q, i) => given[i] === q.right).length;

/** The result of `right` answers out of `total`. The percent shown is rounded down, so it never reads as a share that
 *  was not reached. */
export function outcomeOf(right: number, total: number, shares: Shares): { outcome: Outcome; percent: number } {
  const reached = (share: number) => right * 100 >= share * total;
  return { outcome: reached(shares.trophy) ? 'trophy' : reached(shares.pass) ? 'passed' : 'retry', percent: Math.floor((right * 100) / total) };
}

export const RESULT_TEXT: Record<Outcome, string> = { trophy: 'Bravo, the trophy is yours', passed: 'Passed', retry: 'Not yet: try again' };
