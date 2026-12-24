// `onboarding@1` (ADR 032): a person's onboarding dossier, its status and each step done, available or locked.
// `query` is a tenant query of kind `onboarding` (`GET /v1/onboarding/{id}`): the server decides the journey, the
// states and every label (in the reader's locale); the block names no journey, step or status of a pack.
import { z } from 'zod';
import { Args, Label } from '../common.ts';
import { QueryRef } from '../refs.ts';

/** What an `onboarding` query reads of each step, as the route serves it. */
export const ONBOARDING_FIELDS = ['id', 'state', 'done_on', 'by', 'kind', 'label'] as const;

export const OnboardingProps = z
  .object({
    query: QueryRef,
    /** The person whose dossier it shows, e.g. `{ id: "param.id" }`. */
    args: Args.optional(),
    title: Label.optional(),
  })
  .strict();
export type OnboardingProps = z.infer<typeof OnboardingProps>;
