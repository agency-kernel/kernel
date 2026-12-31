// The "More" menu of a narrow screen, web and native: open on the page it was opened on, so choosing an entry closes it;
// Escape closes it and gives the focus back to what opened it.
import { useEffect, useRef, useState } from 'react';

export function useMore(page: string): [boolean, (open: boolean) => void] {
  const [at, setAt] = useState<string | null>(null);
  const opener = useRef<{ focus?: () => void } | null>(null);
  const open = at === page;
  useEffect(() => {
    // a phone's app has no keyboard listener of its own
    if (!open || typeof window === 'undefined' || typeof window.addEventListener !== 'function') return;
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      setAt(null);
      opener.current?.focus?.();
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, [open]);
  return [
    open,
    (o) => {
      if (o && typeof document !== 'undefined') opener.current = document.activeElement as HTMLElement | null;
      setAt(o ? page : null);
    },
  ];
}
