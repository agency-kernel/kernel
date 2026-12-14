// `media-card@1` on the web: a responsive grid of cards. An image shows as a thumbnail whose alt text is its caption;
// a video shows a play button (keyboard reachable) that loads the player in place. An address the block may not load
// shows no media, only the caption and a note. A pack asset loads from `asset_base` relative to the page. The status badge uses the entity's state label.
import { useState } from 'react';
import type { NodeProps } from '@s4/runtime/host';
import { useCards } from './hooks.ts';
import './styles.css';

export function MediaCards({ node, ctx }: NodeProps) {
  const m = useCards(node, ctx);
  const [playing, setPlaying] = useState<string | null>(null);
  if (!m.ok) return null;
  const title: string = node.props.title ?? ctx.s('media.title', 'Media');
  return (
    <section className="block media-cards" data-node={node.id} aria-label={title} aria-busy={m.loading || undefined}>
      <h2>{title}</h2>
      <ul>
        {m.cards.map((c) => (
          <li key={c.id} data-id={c.id} data-kind={c.video ? 'video' : 'image'}>
            <div className="mc-media">
              {!c.src ? (
                <p className="mc-blocked">{ctx.s('media.blocked', 'Not shown: this address is not allowed here.')}</p>
              ) : c.video ? (
                playing === c.id ? (
                  <video src={c.src} controls autoPlay aria-label={c.caption} />
                ) : (
                  <button type="button" className="mc-play" aria-label={`${ctx.s('media.play', 'Play')} ${c.caption}`} onClick={() => setPlaying(c.id)}>
                    <span aria-hidden="true">▶</span>
                  </button>
                )
              ) : (
                <img src={c.src} alt={c.caption} loading="lazy" />
              )}
            </div>
            <div className="mc-text">
              <span className="mc-caption">{c.caption}</span>
              {c.status && <span className="mc-badge">{m.statusLabel(c.status)}</span>}
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
