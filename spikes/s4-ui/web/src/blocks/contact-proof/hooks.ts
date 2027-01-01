// What `contact-proof@1` does, for the web and native renderers: send a code, check the one typed, wait before the next.
// Each send counts against the record's hourly sends at the kernel, so a send is never retried and the button waits.
import { useEffect, useRef, useState } from 'react';
import type { ReasonCode } from '@s4/schema';
import type { RecordsApi } from '@s4/runtime';
import type { RenderCtx } from '@s4/runtime/host';
import { checkable, codeOf, RESEND_SECONDS, waitOf } from './logic.ts';

export type Proof = {
  /** `start`: no code asked yet; `sent`: one is on its way; `proved`: the code was right (the record is read again). */
  step: 'start' | 'sent' | 'proved';
  busy: boolean;
  error: ReasonCode | null;
  /** Seconds before another code may be asked for. */
  wait: number;
  code: string;
  setCode: (c: string) => void;
  send: () => void;
  check: () => void;
};

export function useContactProof(ctx: RenderCtx, entity: string | undefined, id: string | undefined, field: string): Proof {
  const api = (ctx.api as any)?.kind === 'records' ? (ctx.api as unknown as RecordsApi) : null;
  const [step, setStep] = useState<Proof['step']>('start');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ReasonCode | null>(null);
  const [wait, setWait] = useState(0);
  const [code, setCode] = useState('');
  const on = useRef(false);
  useEffect(() => {
    if (wait <= 0) return;
    const t = setTimeout(() => setWait((w) => Math.max(0, w - 1)), 1000);
    return () => clearTimeout(t);
  }, [wait]);
  const run = async (call: () => Promise<{ ok: true } | { ok: false; error: ReasonCode }>, done: () => void) => {
    if (on.current || !api || !entity || !id) return;
    on.current = true;
    setBusy(true);
    try {
      const r = await call();
      if (r.ok) (setError(null), done());
      else (setError(r.error), setWait((w) => Math.max(w, waitOf(r.error))));
    } catch {
      setError({ code: 'network.unreachable', params: {} });
    } finally {
      on.current = false;
      setBusy(false);
    }
  };
  return {
    step,
    busy,
    error,
    wait,
    code,
    setCode,
    send: () =>
      wait <= 0 &&
      run(
        () => api!.sendContactCode(entity!, id!, field),
        () => (setStep('sent'), setCode(''), setWait(RESEND_SECONDS)),
      ),
    check: () =>
      checkable(code) &&
      run(
        () => api!.checkContactCode(entity!, id!, field, codeOf(code)),
        () => (setStep('proved'), setCode(''), ctx.refresh?.()),
      ),
  };
}
