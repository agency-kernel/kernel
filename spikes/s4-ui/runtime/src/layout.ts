// Layout constants both renderers share so that the same width gives the same container sizes
// (and so the same table/cards decision) on web and on React Native.
export const LAYOUT = {
  pad: 16,
  gap: 16,
  nav: { rail: 88, sidebar: 232, bottom: 64 },
  /** a table narrower than this (its own width) renders as cards */
  cardsBelow: 480,
} as const;

export function bodyWidth(width: number, pattern: string): number {
  const nav = pattern === 'rail' ? LAYOUT.nav.rail : pattern === 'sidebar' ? LAYOUT.nav.sidebar : 0;
  return Math.max(0, width - nav - LAYOUT.pad * 2);
}

export const ICONS: Record<string, string> = {
  route: '🧭', 'home-heart': '🏠', calendar: '📅', chart: '📊', user: '👤', help: '❔', users: '👥',
  layers: '🗂', receipt: '🧾', door: '🚪', chat: '💬', settings: '⚙️',
};
