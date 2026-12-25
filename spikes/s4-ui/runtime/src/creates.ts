/**
 * Whether a list offers its create button: the list answer's `can.create`, and, when the server says which kinds the
 * caller creates (`creates`: field to values, a blueprint's `create.by_role`), a list narrowed to some values of that
 * field offers it only for one of them. A list that is not narrowed offers it: the form or the server says which.
 * The server refuses the write itself either way.
 */
export function offersCreate(answer: { can?: { create?: boolean }; creates?: Record<string, string[]> } | null, args: Record<string, string>): boolean {
  if (answer?.can?.create !== true) return false;
  return Object.entries(answer.creates ?? {}).every(([field, kinds]) => {
    const shown = args[`f.${field}`];
    return !shown || shown.split(',').some((v) => kinds.includes(v.trim()));
  });
}
