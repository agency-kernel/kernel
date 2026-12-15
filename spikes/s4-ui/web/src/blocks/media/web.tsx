// `media@1` on the web: cards (thumbnail or icon, title, description) or a gallery of thumbnails with captions. A link
// opens in a new tab (noopener) only on a declared host or as a pack asset; otherwise the title is plain text and no
// image loads.
import type { Row } from '@s4/runtime';
import { useBinding, type NodeProps } from '@s4/runtime/host';
import { Icon } from '../../icons.tsx';
import { cardsOf, type MediaCard } from './logic.ts';
import './styles.css';

function Title({ c }: { c: MediaCard }) {
  return c.href ? (
    <a href={c.href} target="_blank" rel="noopener noreferrer">
      {c.title}
    </a>
  ) : (
    <span>{c.title}</span>
  );
}

export function Media({ node, ctx }: NodeProps) {
  const p = node.props;
  const { res, loading } = useBinding(p, ctx);
  if (!p.fields) return null;
  const cards = cardsOf(res.rows as Row[], p.fields, Array.isArray(p.hosts) ? p.hosts : []);
  const title: string = p.title ?? ctx.s('media.title', 'Media');
  const gallery = p.variant === 'gallery';
  return (
    <section className={`block media media-${gallery ? 'gallery' : 'cards'}`} data-node={node.id} aria-label={title} aria-busy={loading || undefined}>
      <h2>{title}</h2>
      {!loading && !cards.length ? (
        <p className="media-empty">{ctx.s('media.empty', 'Nothing to show yet.')}</p>
      ) : (
        <ul>
          {cards.map((c) => (
            <li key={c.id} data-card={c.id} data-link={c.href ? 'yes' : 'no'}>
              {gallery ? (
                <figure>
                  {c.thumb ? <img src={c.thumb} alt="" loading="lazy" referrerPolicy="no-referrer" /> : <span className="media-ph">{p.icon && <Icon name={p.icon} />}</span>}
                  <figcaption>
                    <Title c={c} />
                  </figcaption>
                </figure>
              ) : (
                <article>
                  {c.thumb ? <img src={c.thumb} alt="" loading="lazy" referrerPolicy="no-referrer" /> : <span className="media-ph">{p.icon && <Icon name={p.icon} />}</span>}
                  <div className="media-text">
                    <h3>
                      <Title c={c} />
                    </h3>
                    {c.description && <p>{c.description}</p>}
                  </div>
                </article>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
