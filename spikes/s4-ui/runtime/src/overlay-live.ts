// k-overlay-in-apps: the document a screen shows, with the caller's live screen changes applied (ADR 030 decision 11).
// Records API only: a mock tenant has no published changes. While the changes are read the page waits (it never shows
// a node the agency hid, then removes it); a failed read shows the page as compiled.
import { useEffect, useState } from 'react';
import type { ScreenDoc, UpdateRequiredDoc } from '@s4/schema';
import { applyOverlay, mergeLive, pageEntities } from './overlay.ts';
import type { RecordsApi } from './records.ts';

type Doc = ScreenDoc | UpdateRequiredDoc | null;

export function useLiveDoc(doc: Doc, api: { kind: string } | null): Doc {
  const [applied, setApplied] = useState<{ src: Doc; api: unknown; out: Doc } | null>(null);
  const records = api?.kind === 'records' ? (api as RecordsApi) : null;
  useEffect(() => {
    if (!doc || doc.kind !== 'screen' || !records) return;
    let live = true;
    const done = (out: Doc) => live && setApplied({ src: doc, api: records, out });
    Promise.all([Promise.all(pageEntities(doc, records.queries).map((e) => records.liveOverlay(e))), records.liveMenu()])
      .then(async ([list, menu]) => {
        const o = mergeLive(list, menu);
        if (!o) return done(doc);
        // a field a create requires stays in its form: the forms' entities' metadata says which
        const forms = new Set<string>();
        const walk = (n: any) => {
          if (n?.type === 'block' && String(n.block).startsWith('form@') && n.props?.entity) forms.add(String(n.props.entity));
          for (const c of [...(n?.children ?? []), ...(n?.primary ?? []), ...(n?.secondary ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)]) walk(c);
        };
        walk(doc.root);
        const req = new Map<string, Set<string>>();
        await Promise.all([...forms].map(async (e) => req.set(e, new Set((await records.meta(e).catch(() => null))?.fields?.filter((f) => f.required).map((f) => f.name) ?? []))));
        done(applyOverlay(doc, o, (e, f) => req.get(e)?.has(f) ?? true));
      })
      .catch(() => done(doc));
    return () => {
      live = false;
    };
  }, [doc, records]);
  if (!doc || doc.kind !== 'screen' || !records) return doc;
  // what was applied for this document and this principal: another sign-in waits for its own read
  if (applied?.src === doc && applied.api === records) return applied.out;
  // G-PCL-17: while the changes are read for another document of the same page (the width crossed a step), the page
  // keeps the last one shown, so it stays mounted and a half-filled form keeps its text. Never another page's,
  // tenant's or person's (another principal is another records API).
  const prev = applied?.src;
  return applied && applied.api === records && prev?.kind === 'screen' && prev.tenant === doc.tenant && prev.page === doc.page ? applied.out : null;
}
