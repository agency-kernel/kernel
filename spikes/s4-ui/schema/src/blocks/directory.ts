import { z } from 'zod';
import { Label } from '../common.ts';
import { QueryRef } from '../refs.ts';

/** The staff directory: the people a tenant query of kind `directory` answers, searched by name, read-only. Cedar
 * decides the query like any other, so the block (and a page showing only it) reaches only whom may read it. */
export const DirectoryProps = z
  .object({
    query: QueryRef,
    title: Label.optional(),
  })
  .strict();
