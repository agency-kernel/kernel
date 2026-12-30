/**
 * The tenant's published config versions, as the review page and the home page read them, from
 * `GET /v1/settings/versions` (crates/server/src/settings_drafts.rs): `{ version, items: [{ version, reason,
 * published_by, published_at, restored_from, overlay }] }`, newest first. `overlay` is every tenant value at that
 * version, so a version's change count is the keys that differ from the version before it: what was published, plus
 * any direct change (`PATCH /v1/settings`) made in between. A secret reads `{ "secret": true }` at every version, so
 * a new secret value counts no change.
 *
 * The answer's `version` is the settings version, which a direct change moves too: it is not the live version (the
 * newest item is), but the next publish is numbered after it.
 */
export type Versions = {
  /** The newest published version (0: none). */
  live: number;
  /** The settings version now: a publish takes the number after it. */
  current: number;
  items: {
    version: number;
    /** Who published, by name; absent while the server gives only a user id (`byId`). */
    by?: string;
    byId?: string;
    at: string;
    reason: string;
    changes: number;
    /** A publish planned on this page (the server has no planned publish). */
    scheduled?: string;
    zone?: string;
    /** Every tenant value at this version, as served (absent on a planned publish). */
    overlay?: Record<string, unknown>;
  }[];
};

/** One published change to one entry: its value before and after, at that version. */
export type KeyChange = { version: number; at: string; by?: string; byId?: string; reason: string; from: unknown; to: unknown };

/**
 * The versions at which `key` changed, newest first: each one whose value of `key` differs from the version before it
 * (a value not set reads `undefined`, the standard). The first version counts only when it sets the key. Every
 * factory-table page shows its own entries' history this way, from the one list of versions.
 *
 * Only a publish or a restore keeps a version: a direct change (`PUT /v1/settings`, a list confirmed by name) made
 * between two versions shows under the next one, with that one's reason, and one made since the newest is not in
 * any (see `sinceNewest`).
 */
export function keyChanges(v: Versions, key: string): KeyChange[] {
  const out: KeyChange[] = [];
  let before: unknown = undefined;
  for (const x of [...v.items].filter((i) => i.overlay).sort((a, b) => a.version - b.version)) {
    const now = x.overlay![key];
    if (JSON.stringify(now) !== JSON.stringify(before)) out.push({ version: x.version, at: x.at, by: x.by, byId: x.byId, reason: x.reason, from: before, to: now });
    before = now;
  }
  return out.reverse();
}

const plain = (x: unknown) => JSON.stringify(x ?? null);
/**
 * The entry's change made since the newest version, which no version holds (a direct save): from that version's value
 * (the standard when there is none yet) to `now`, the tenant value live now; null when they are the same.
 */
export function sinceNewest(v: Versions, key: string, now: unknown): { from: unknown; to: unknown } | null {
  const newest = [...v.items].filter((i) => i.overlay).sort((a, b) => b.version - a.version)[0];
  // no version yet (an agency that only ever saved directly): the standard is what a first version would differ from
  const from = newest?.overlay![key];
  return plain(from) === plain(now) ? null : { from, to: now };
}
type Served = { version: number; items: { version: number; reason: string; published_by: string; published_at: string; overlay: Record<string, unknown> }[] };

export function versionsFrom(j: unknown): Versions {
  const s = j as Served;
  const oldest = [...s.items].sort((a, b) => a.version - b.version);
  const changes = new Map<number, number>();
  let before: Record<string, unknown> = {};
  for (const v of oldest) {
    const keys = new Set([...Object.keys(before), ...Object.keys(v.overlay)]);
    changes.set(v.version, [...keys].filter((k) => JSON.stringify(before[k]) !== JSON.stringify(v.overlay[k])).length);
    before = v.overlay;
  }
  return {
    live: s.items.reduce((n, v) => Math.max(n, v.version), 0),
    current: s.version,
    items: s.items.map((v) => ({ version: v.version, byId: v.published_by, at: v.published_at, reason: v.reason, changes: changes.get(v.version) ?? 0, overlay: v.overlay })),
  };
}
