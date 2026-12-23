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
  }[];
};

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
    items: s.items.map((v) => ({ version: v.version, byId: v.published_by, at: v.published_at, reason: v.reason, changes: changes.get(v.version) ?? 0 })),
  };
}
