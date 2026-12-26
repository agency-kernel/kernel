// G-PCL-19: in the browser build, a drawer's overlay is drawn at the document's body. Drawn in place, it sat in the
// page's scroll view, whose transform makes `position: fixed` hold to the scrolled page rather than the window: a
// drawer as tall as the page, its foot (a pinned submit bar) out of sight. The device build is overlay.ts.
import type { ReactNode } from 'react';
import { createPortal } from 'react-dom';

/** The overlay at the document's body, fixed to the window. */
export function Overlay({ children }: { children: ReactNode }) {
  return createPortal(children, document.body);
}
