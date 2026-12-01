import { z } from 'zod';
import { Args } from '../common.ts';
import { QueryRef, SourceRef } from '../refs.ts';

// ---- query binding: either a page data entry (`source`) or a block-level query
export const Binding = {
  source: SourceRef.optional(),
  query: QueryRef.optional(),
  args: Args.optional(),
};
