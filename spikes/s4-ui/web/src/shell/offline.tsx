// RULE-MOBUI-070: the line above the page while there is no network. Said once to a screen reader, gone by itself.
import { useOffline } from '@s4/runtime/host';

export function Offline({ text }: { text: string }) {
  const off = useOffline();
  return (
    <div role="status" data-offline={off || undefined} className={off ? 'update-soon' : undefined}>
      {off ? text : null}
    </div>
  );
}
