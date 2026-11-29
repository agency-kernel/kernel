// The staff directory (`directory@1`): a read-only list of the people a directory query answers, with a search box.
// `query` is a tenant query of kind `directory` (Cedar decides it like any query, so a page with this block is linked
// only to whom may read the directory); its `kind` argument fixes who is listed (staff, tutors). The block shows only
// what the answer holds: a name, a kind and a site per person, a page at a time, never a count of anyone else; a
// refusal reads the same whether the directory is unknown, hidden or out of reach.
import { useEffect, useState } from 'react';
import { DIRECTORY_PAGE, interpolate } from '@s4/runtime';
import { useBinding, type NodeProps } from '@s4/runtime/host';
import { MoreOrNarrow } from './route-form-block.tsx';

const SEARCH_DEBOUNCE_MS = 250;

export function DirectoryBlock({ node, ctx }: NodeProps) {
  const p = node.props;
  const [text, setText] = useState('');
  const [q, setQ] = useState('');
  const [limit, setLimit] = useState(DIRECTORY_PAGE);
  useEffect(() => {
    const t = setTimeout(() => setQ(text.trim()), SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(t);
  }, [text]);
  // a new search starts at its first page; a "More" asked meanwhile for the same search is kept
  useEffect(() => setLimit(DIRECTORY_PAGE), [q]);
  const { res, loading } = useBinding(p, ctx, { q, limit: String(limit) });
  const title = p.title ?? ctx.s('directory.title', 'Directory');
  const people = res.error ? [] : res.rows.filter((r) => r.id && r.display_name);
  return (
    <section className="block directory" data-node={node.id} aria-label={title} aria-busy={loading || undefined}>
      <h2>{title}</h2>
      <input type="search" className="directory-search" aria-label={ctx.s('directory.search', 'Search by name')} value={text} onChange={(e) => setText(e.target.value)} />
      {res.error ? (
        <p className="meta" role="status" data-refused>
          {interpolate(ctx.s(`reason.${res.error.code}`, res.error.code), res.error.params)}
        </p>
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
      {res.more && !res.error && !loading && <MoreOrNarrow ctx={ctx} limit={limit} setLimit={setLimit} />}
    </section>
  );
}
