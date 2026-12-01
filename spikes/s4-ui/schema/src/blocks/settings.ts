import { z } from 'zod';
import { Label } from '../common.ts';
import { QueryRef } from '../refs.ts';

/** The agency's settings: every config key the tenant may set, its effective value, where it comes from (platform,
 * pack, agency) and whether this person may change it, as the settings API serves it. `query` is a tenant query of
 * kind `settings`: it is what Cedar decides, so a page with this block is linked only to whom may read the settings. */
export const SettingsProps = z
  .object({
    query: QueryRef,
    title: Label.optional(),
  })
  .strict();
