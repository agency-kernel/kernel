// k-overlay-in-apps: the document a screen shows, with the caller's live screen changes applied (ADR 030 decision 11).
// Records API only: a mock tenant has no published changes. While the changes are read the page waits (it never shows
// a node the agency hid, then removes it); a failed read shows the page as compiled.
import { useEffect, useState } from 'react';
import type { ScreenDoc, UpdateRequiredDoc } from '@s4/schema';
import { applyOverlay, mergeLive, pageEntities } from './overlay.ts';
import type { RecordsApi } from './records.ts';

type Doc = ScreenDoc | UpdateRequiredDoc | null;

/** What one read of the live changes gave: the document it was read for (`src`), for which principal (`api`), and the
 *  document with them applied (`out`). */
export type LiveApplied = { src: Doc; api: unknown; out: Doc };
/** How many of the last reads are kept: the page on screen, and the pages a person went through quickly. */
const KEPT = 4;

/** The document to show for `doc` from the reads done so far (`done`, oldest first): the one read for this document;
 *  else (G-PCL-17: the width crossed a step, a document of the same page came again) the last one read for this page,
 *  tenant and principal, so the page stays mounted and a half-filled form keeps its text, or a call its join; else
 *  null, the page waits. Never another page's, tenant's or person's (another principal is another records API). A read
 *  for a page already left that ends late changes nothing on the page shown (the call page was mounted twice for one
 *  arrival, #417). */
export function liveShown(done: readonly LiveApplied[], doc: Doc, api: unknown): Doc {
  if (!doc || doc.kind !== 'screen' || !api) return doc;
  const exact = done.find((a) => a.src === doc && a.api === api);
  if (exact) return exact.out;
  for (let i = done.length - 1; i >= 0; i--) {
    const a = done[i];
    if (a.api === api && a.src?.kind === 'screen' && a.src.tenant === doc.tenant && a.src.page === doc.page) return a.out;
  }
  return null;
}

export function useLiveDoc(doc: Doc, api: { kind: string } | null): Doc {
  const [done, setDone] = useState<LiveApplied[]>([]);
  const records = api?.kind === 'records' ? (api as RecordsApi) : null;
  useEffect(() => {
    if (!doc || doc.kind !== 'screen' || !records) return;
    let live = true;
    const finish = (out: Doc) => live && setDone((was) => [...was.filter((a) => a.src !== doc), { src: doc, api: records, out }].slice(-KEPT));
    Promise.all([Promise.all(pageEntities(doc, records.queries).map((e) => records.liveOverlay(e))), records.liveMenu()])
      .then(async ([list, menu]) => {
        const o = mergeLive(list, menu);
        if (!o) return finish(doc);
        // a field a create requires stays in its form: the forms' entities' metadata says which
        const forms = new Set<string>();
        const walk = (n: any) => {
          if (n?.type === 'block' && String(n.block).startsWith('form@') && n.props?.entity) forms.add(String(n.props.entity));
          for (const c of [...(n?.children ?? []), ...(n?.primary ?? []), ...(n?.secondary ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)]) walk(c);
        };
        walk(doc.root);
        const req = new Map<string, Set<string>>();
        await Promise.all([...forms].map(async (e) => req.set(e, new Set((await records.meta(e).catch(() => null))?.fields?.filter((f) => f.required).map((f) => f.name) ?? []))));
        finish(applyOverlay(doc, o, (e, f) => req.get(e)?.has(f) ?? true));
      })
      .catch(() => finish(doc));
    return () => {
      live = false;
    };
  }, [doc, records]);
  return liveShown(done, doc, records);
}
