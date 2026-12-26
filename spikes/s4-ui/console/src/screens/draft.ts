import { useRef, useState } from 'react';
import { loadOverlays, saveDraft } from './api';
import type { ST } from './i18n';
import type { Doc, Overlays } from './model';

/**
 * Saving to the screen overlay draft as the Forms and Filters tabs do (reviews #92, #94, #101): each change is planned
 * in its turn on the newest document answered; a stale version reads the document again and says so; the message is
 * cleared only when a round of changes starts. `save` answers whether its change was accepted.
 */
export function useDraftSave(token: string, tenant: string, o: Overlays, setO: (o: Overlays) => void, t: ST) {
  const [error, setError] = useState('');
  const latest = useRef(o);
  const queue = useRef(Promise.resolve());
  const waiting = useRef(0);
  const save = (plan: (d: Doc) => Doc): Promise<boolean> => {
    if (waiting.current === 0) setError('');
    waiting.current += 1;
    let done = false;
    queue.current = queue.current.then(async () => {
      const r = await saveDraft(token, tenant, latest.current, plan(latest.current.draft));
      waiting.current -= 1;
      done = r.state === 'ok';
      if (r.state === 'ok') (latest.current = r.data), setO(r.data);
      else if (r.state === 'error' && r.message === 'record.stale') {
        const again = await loadOverlays(token, tenant);
        if (again.state === 'ok') (latest.current = again.data), setO(again.data);
        setError(t('forms.stale'));
      } else if (r.state === 'error') setError(t('screens.error', { message: r.message }));
    });
    return queue.current.then(() => done);
  };
  return { save, error };
}
