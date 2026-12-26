// G-PCL-19: where a drawer's overlay is drawn. On a device the overlay is the drawer's own view (a phone draws a
// drawer as a system sheet, drawer-sheet.ts). The browser build is overlay.web.ts.
import type { ReactNode } from 'react';

/** The overlay in place. */
export function Overlay({ children }: { children: ReactNode }) {
  return children;
}
