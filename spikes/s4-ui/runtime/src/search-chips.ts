// RULE-LST-004: a list's search as removable chips. The search text holds one search a line, and the server lists what any
// of them finds: the lines but the last are the chips, the last is what the reader is typing. One text, so the address,
// the kept list, the export and a bulk action carry the chips as they carry any search.
export const chipsOf = (q: string): string[] => q.split('\n').slice(0, -1);
export const typedOf = (q: string): string => q.split('\n').at(-1)!;
export const typeOver = (q: string, text: string): string => [...chipsOf(q), text.replace(/\n/g, ' ')].join('\n');
/** What is typed becomes a chip; an empty text or one already there adds none. */
export function addChip(q: string): string {
  const [chips, text] = [chipsOf(q), typedOf(q).trim()];
  return [...(text && !chips.includes(text) ? [...chips, text] : chips), ''].join('\n');
}
export const dropChip = (q: string, at: number): string => [...chipsOf(q).filter((_, i) => i !== at), typedOf(q)].join('\n');
