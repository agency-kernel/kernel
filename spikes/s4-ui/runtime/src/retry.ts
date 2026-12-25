// A read the server refuses for load (429) is asked again after its `Retry-After`, a limited number of times
// (k-ui-refused-read-no-crash). Only reads (GET): a write is never sent twice by the client on its own.

/** Asks at most this many more times after a 429. */
export const READ_RETRIES = 3;
/** The longest wait between two asks, whatever `Retry-After` says (a screen does not hang on one read). */
export const READ_RETRY_MAX_MS = 5000;
/** The wait when the 429 says none. */
export const READ_RETRY_DEFAULT_MS = 1000;

/** The wait a 429 asks for, in ms: `Retry-After` in seconds or as a date, bounded by READ_RETRY_MAX_MS. */
export function retryAfterMs(r: Response, now = Date.now()): number {
  const h = r.headers.get('retry-after');
  let ms = READ_RETRY_DEFAULT_MS;
  if (h && /^\d+(\.\d+)?$/.test(h.trim())) ms = Number(h) * 1000;
  else if (h && !Number.isNaN(Date.parse(h))) ms = Date.parse(h) - now;
  return Math.min(Math.max(ms, 0), READ_RETRY_MAX_MS);
}

export type RetryOptions = { retries?: number; sleep?: (ms: number) => Promise<void>; fetch?: typeof fetch };

/** `fetch`, with a refused read (429) asked again after its wait; any other answer, and every write, is returned as is. */
export async function fetchRetrying(input: string, init: RequestInit = {}, o: RetryOptions = {}): Promise<Response> {
  const send = o.fetch ?? fetch;
  const sleep = o.sleep ?? ((ms: number) => new Promise<void>((ok) => setTimeout(ok, ms)));
  const read = !init.method || init.method.toUpperCase() === 'GET';
  let left = read ? (o.retries ?? READ_RETRIES) : 0;
  for (;;) {
    const r = await send(input, init);
    if (r.status !== 429 || left <= 0 || init.signal?.aborted) return r;
    left--;
    await sleep(retryAfterMs(r));
  }
}
