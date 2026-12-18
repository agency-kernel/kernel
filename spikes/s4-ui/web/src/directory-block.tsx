// The staff directory (`directory@1`): a read-only list of the people a directory query answers, with a search box.
// `query` is a tenant query of kind `directory` (Cedar decides it like any query, so a page with this block is linked
// only to whom may read the directory); its fixed filters say who is listed (staff, tutors). The block shows only
// what the answer holds: a name, a kind and a site per person, a page at a time, never a count of anyone else; a
// refusal reads the same whether the directory is unknown, hidden or out of reach.
import { interpolate } from '@s4/runtime';
import { useBinding, type NodeProps } from '@s4/runtime/host';
import { MoreOrNarrow, useDirectorySearch } from './route-form-block.tsx';
import { BlockState, ErrorState } from './block-state.tsx';

export function DirectoryBlock({ node, ctx }: NodeProps) {
  const p = node.props;
  const { text, setText, q, limit, setLimit, settled } = useDirectorySearch();
  const { res, loading } = useBinding(p, ctx, { q, limit: String(limit) });
  const title = p.title ?? ctx.s('directory.title', 'Directory');
  const people = res.error ? [] : res.rows.filter((r) => r.id && r.display_name);
  return (
    <section className="block directory" data-node={node.id} aria-label={title} aria-busy={loading || undefined}>
      <h2>{title}</h2>
      <input type="search" className="directory-search" aria-label={ctx.s('directory.search', 'Search by name')} value={text} onChange={(e) => setText(e.target.value)} />
      {res.error ? (
        <div data-refused>
          <ErrorState ctx={ctx} error={res.error} />
        </div>
      ) : loading && people.length === 0 ? (
        <BlockState kind="loading" ctx={ctx} />
      ) : people.length ? (
        <ul className="directory-list">
          {people.map((r) => (
            <li key={String(r.id)} data-person={String(r.id)}>
              <span className="directory-name">{String(r.display_name)}</span>
              {r.kind ? <span className="badge">{ctx.s(`directory.kind.${r.kind}`, String(r.kind))}</span> : null}
              {r.site ? <span className="meta">{String(r.site)}</span> : null}
            </li>
          ))}
        </ul>
      ) : (
        !loading && (
          <p className="meta" role="status" data-none>
            {ctx.s(q ? 'picker.none' : 'directory.empty', q ? 'No match.' : 'Nobody to show.')}
          </p>
        )
      )}
      {res.more && !res.error && !loading && settled && <MoreOrNarrow ctx={ctx} limit={limit} setLimit={setLimit} />}
    </section>
  );
}
