// A person's onboarding dossier as `GET /v1/onboarding/{id}` serves it (ADR 032), and what both renderers show of
// it. The server derives the states and gives every label in the reader's locale; nothing here names a pack.
import type { Row } from './api.ts';

export type StepPhase = 'completed' | 'available' | 'locked';
export type DossierStep = Row & { id: string; state: StepPhase; done_on: string | null; by: string[]; kind: string; label: string | null };
/** The dossier's head: its journey and status, each with its label. */
export type Dossier = { journey: string; label: string | null; status: string; status_label: string | null };

/** The steps of a query's answer in the journey's order, each with a known state (an unknown one reads as locked,
 *  never as done). */
export function dossierSteps(rows: Row[]): DossierStep[] {
  return rows.map((r) => {
    const state = r.state === 'completed' || r.state === 'available' ? r.state : 'locked';
    return { ...r, state, label: typeof r.label === 'string' ? r.label : null, done_on: typeof r.done_on === 'string' ? r.done_on : null } as DossierStep;
  });
}

/** How many steps are completed, of how many. */
export const completedCount = (steps: DossierStep[]) => ({ count: steps.filter((s) => s.state === 'completed').length, of: steps.length });

/** The platform string key of a step's state. */
export const phaseKey = (s: StepPhase) => `onboarding.state.${s}`;
