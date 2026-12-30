// `notice@2` (fx-scr-banner), web and native: reads its record, and draws the platform's own notice while it says something.
import { useEffect, useRef, useState, type ComponentType } from 'react';
import { timedNotice, type EntityMeta } from '@s4/runtime';
import { bindingArgs, useBinding, type NodeProps, type RenderCtx } from '@s4/runtime/host';
import { display, formatOptions } from '../../../../native/src/blocks/records/logic.ts';

/** The longest a timer waits: a banner of next month is looked at again each hour. */
const LOOK_MS = 3_600_000;

export function timed(Notice: ComponentType<NodeProps>, useMeta: (ctx: RenderCtx, query: string | undefined) => EntityMeta | null) {
  return function TimedNotice({ node, ctx }: NodeProps) {
    const p = node.props;
    const { res, loading } = useBinding(p, ctx);
    const meta = useMeta(ctx, p.query ?? ctx.doc.data?.[p.source]?.query);
    const [, look] = useState(0);
    // another record's banner is gone while the page's own is read; the same one read again keeps its banner
    const asked = JSON.stringify([p.query, p.source, bindingArgs(p, ctx), ctx.scope.params]);
    const answered = useRef(asked);
    if (!loading) answered.current = asked;
    const row = res.error || answered.current !== asked ? undefined : res.rows[0];
    const now = (ctx.api as { now?: () => number }).now?.() ?? Date.now();
    const { text, next } = timedNotice(p, row, now, ctx.locale, (f, v) => display(meta, f, v, p.formats?.[f], ctx.locale, formatOptions(ctx.doc)));
    useEffect(() => {
      if (next === null) return;
      const t = setTimeout(() => look((n) => n + 1), Math.min(Math.max(next - now, 0) + 50, LOOK_MS));
      return () => clearTimeout(t);
    });
    // the words of a value (a state's, an option's) come with the entity's metadata
    if (text === null || (!meta && /\{(?!left\})\w+\}/.test(p.label))) return null;
    return <Notice node={{ ...node, props: { label: text, tone: p.tone, still: p.label.includes('{left}') } }} ctx={ctx} />;
  };
}
