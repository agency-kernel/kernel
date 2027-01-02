// ds-lists: what a look adds to a list (tokens `list.*`), for every renderer.

/** How a list is drawn: its row actions side by side or in one menu, its header and name kept in sight.
 *  All off by default: the classic look. */
export function listLook(theme: Record<string, string>) {
  return {
    menu: theme['list.actions'] === 'menu',
    fixed: theme['list.frame'] === 'fixed',
  };
}
