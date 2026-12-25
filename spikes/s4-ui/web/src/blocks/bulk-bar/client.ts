// Bulk jobs from the browser (blocks B3 and B5, same file on both branches): submit through the records API, then
// read the job until it settles (any state but `pending` and `running`), reporting progress. The server judges
// every item when the job runs; this only carries the answer.
import type { ReasonCode } from '@s4/schema';
import type { BulkItem, BulkJob, RecordsApi } from '@s4/runtime';

export const settled = (j: BulkJob) => j.state !== 'pending' && j.state !== 'running';

/** Runs a job to its end (or `maxPolls` reads); `wait` is the pause between reads (tests pass a short one). */
export async function runJob(
  api: Pick<RecordsApi, 'bulk' | 'bulkJob'>,
  entity: string,
  command: string,
  items: BulkItem[],
  opts: { onProgress?: (j: BulkJob) => void; wait?: (ms: number) => Promise<void>; maxPolls?: number; dryRun?: boolean } = {},
): Promise<{ ok: true; job: BulkJob } | { ok: false; error: ReasonCode }> {
  const wait = opts.wait ?? ((ms: number) => new Promise<void>((r) => setTimeout(r, ms)));
  const first = await api.bulk(entity, command, items, { dryRun: opts.dryRun });
  if (!first.ok) return first;
  let job = first.job;
  opts.onProgress?.(job);
  for (let i = 0; !settled(job) && i < (opts.maxPolls ?? 120); i++) {
    await wait(Math.min(2000, 250 * 2 ** Math.min(i, 3)));
    const r = await api.bulkJob(entity, job.id);
    if (!r.ok) return r;
    job = r.job;
    opts.onProgress?.(job);
  }
  return { ok: true, job };
}
