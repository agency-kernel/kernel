// Which pages one principal may open. A page is worth a link when something on it is still theirs, which is only known
// once that page is resolved, and its own links ask the same of the pages behind them. A build asks it for every page in
// every role set, size, client and locale: a `Reachable` handed to each compile keeps the answers that are certain.

/** The certain answers, by principal (roles, size, client, locale), then by page. For one bundle only. */
export type Reachable = Map<string, Map<string, boolean>>;

/** How far an answer goes: `hoped` took a page for open that was not (it may say open too often, never closed);
 *  `undecided` read something not decided yet. Both are good for the one document, as before; neither is kept. */
type Doubt = 'hoped' | 'undecided';

export class Reach {
  private readonly own = new Map<string, boolean>();
  private readonly doubts = new Map<string, Doubt>();
  private readonly running = new Set<string>();
  private readonly assumed = new Set<string>();
  private found: string[] = [];
  private doubt?: Doubt;

  constructor(private readonly kept?: Map<string, boolean>) {}

  /** What is being answered rests on an answer in doubt. */
  rests(on: Doubt | undefined) {
    if (on && this.doubt !== 'undecided') this.doubt = on;
  }

  ok(page: string, resolve: () => boolean): boolean {
    this.rests(this.doubts.get(page));
    const known = this.own.get(page) ?? this.kept?.get(page);
    if (known !== undefined) return known;
    if (this.running.has(page)) {
      this.assumed.add(page); // pages that link to each other: taken for open, checked below
      return true;
    }
    const first = this.running.size === 0;
    if (first) [this.doubt, this.found] = [undefined, []];
    this.running.add(page);
    const ok = resolve();
    this.running.delete(page);
    this.own.set(page, ok);
    this.found.push(page);
    if (first) this.settle();
    return ok;
  }

  /** Keeps what is certain. A closed link only ever takes something off a page (schema/src/walk.ts), so a page closed
   *  with every hope granted is closed; the pages left in doubt are certain once the closed ones are known. */
  private settle() {
    if ([...this.assumed].some((p) => !this.own.get(p))) this.rests('hoped');
    for (const p of this.found) {
      const ok = this.own.get(p)!;
      if (!this.doubt || (this.doubt === 'hoped' && !ok)) this.kept?.set(p, ok);
      else this.doubts.set(p, this.doubt);
    }
    this.assumed.clear();
  }
}
