// Whether a row offers one of its actions (G-PCL-3). A command action the row's flag (`row.can`) refuses stays,
// disabled with the reason beside it, unless the action says `when_unavailable: hide`: then the row leaves it out
// (inline and in its overflow menu alike). Any other action is offered. A presentation rule only: the server still
// decides every run.
export function actionOffered(a: { kind?: string; command?: string; when_unavailable?: string }, row: { can?: Record<string, boolean> } | undefined): boolean {
  if (a.when_unavailable !== 'hide' || !a.command) return true;
  return row?.can?.[a.command] === true;
}
