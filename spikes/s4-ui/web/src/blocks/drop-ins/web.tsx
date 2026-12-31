// The drop-ins block on the web (f-permanences): the drop-in sessions offered to the signed-in person, those under
// way and the next one to come. The block decides nothing: the query is Cedar's, the sessions are the kernel's
// (`GET /v1/drop-ins`), kept up to date by `live.ts`.
import { countText, formatValue, interpolate, type DropIn } from '@s4/runtime';
import { readTick, type NodeProps } from '@s4/runtime/host';
import type { DropInsProps } from '@s4/schema';
import { placesOf, shown, timesFor } from './logic.ts';
import { useDropIns, type DropInsApi } from './live.ts';
import './styles.css';

export function DropInsBlock({ node, ctx }: NodeProps) {
  const p = node.props as Omit<DropInsProps, 'title'> & { title?: string };
  const read = useDropIns(ctx.api as unknown as Partial<DropInsApi>, p.query, readTick(ctx));
  const id = `drop-ins-${node.id}`;
  const yourTime = ctx.s('runtime.your_time');
  const item = (d: DropIn) => {
    const places = placesOf(d);
    const when = (v: string) => formatValue(v, 'when', ctx.locale, timesFor(d, ctx.doc, yourTime));
    return (
      <li key={d.id} className="drop-ins-item" data-id={d.id}>
        <span className="drop-ins-name">{d.title}</span>
        <span className="drop-ins-when">{interpolate(ctx.s('drop_ins.from_to'), { from: when(d.starts_at), to: when(d.ends_at) })}</span>
        {places !== null && <span className="drop-ins-places">{countText(ctx, 'drop_ins.places', places)}</span>}
      </li>
    );
  };
  const error = read && 'error' in read ? read.error : null;
  const s = read && !('error' in read) ? shown(read) : null;
  return (
    <section className="drop-ins" aria-labelledby={`${id}-title`} data-node={node.id} aria-busy={read === null || undefined}>
      <h2 id={`${id}-title`}>{p.title ?? ctx.s('drop_ins.title')}</h2>
      {error && <p role="alert">{interpolate(ctx.s(`reason.${error.code}`), error.params)}</p>}
      {s?.empty && <p className="drop-ins-empty">{ctx.s('drop_ins.empty')}</p>}
      {s && s.now.length > 0 && (
        <>
          <h3 id={`${id}-now`}>{ctx.s('drop_ins.now')}</h3>
          <ul className="drop-ins-list" aria-labelledby={`${id}-now`} data-part="now">
            {s.now.map(item)}
          </ul>
        </>
      )}
      {s?.next && (
        <>
          <h3 id={`${id}-next`}>{ctx.s('drop_ins.next')}</h3>
          <ul className="drop-ins-list" aria-labelledby={`${id}-next`} data-part="next">
            {item(s.next)}
          </ul>
        </>
      )}
    </section>
  );
}
