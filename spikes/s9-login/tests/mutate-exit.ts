// Exit code of the spike mutation runner: 0 only if every selected mutation ran and was killed.
export function exitCodeFor(rows: { killed: boolean }[], selected: number): number {
  return rows.length === selected && selected > 0 && rows.every((r) => r.killed) ? 0 : 1;
}
