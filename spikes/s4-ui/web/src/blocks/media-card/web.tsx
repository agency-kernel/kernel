// `media-card@1` on the web: a responsive grid of cards. An image shows as a thumbnail whose alt text is its caption;
// a video shows a play button (keyboard reachable) that loads the player in place. An address the block may not load
// shows no media, only the caption and a note; so does an item with no picture yet. An uploaded picture is read as the
// person signed in. A pack asset loads from `asset_base` relative to the page. The status badge uses the entity's state label.
import { useEffect, useRef, useState } from 'react';
import type { NodeProps, RenderCtx } from '@s4/runtime/host';
import { useCards, usePicture, type PictureAt } from './hooks.ts';
import './styles.css';

/** An uploaded picture, read once it nears the screen and drawn on a canvas: the page's policy loads no `blob:` image. */
function Uploaded({ ctx, at, caption }: { ctx: RenderCtx; at: PictureAt; caption: string }) {
  const el = useRef<HTMLCanvasElement>(null);
  const [near, setNear] = useState(false);
  const [bad, setBad] = useState(false);
  const blob = usePicture(ctx, at, near);
  useEffect(() => {
    if (!el.current || near) return;
    const seen = new IntersectionObserver((es) => es.some((e) => e.isIntersecting) && setNear(true), { rootMargin: '200px' });
    seen.observe(el.current);
    return () => seen.disconnect();
  }, [near]);
  useEffect(() => {
    if (!blob) return;
    let live = true;
    setBad(false);
    createImageBitmap(blob).then(
      (b) => {
        const c = el.current;
        if (live && c) {
          // No wider than a card needs on a dense screen: a large photo is not kept whole in memory.
          const scale = Math.min(1, 1280 / b.width);
          c.width = Math.max(1, Math.round(b.width * scale));
          c.height = Math.max(1, Math.round(b.height * scale));
          c.getContext('2d')?.drawImage(b, 0, 0, c.width, c.height);
        }
        b.close();
      },
      () => live && setBad(true),
    );
    return () => void (live = false);
  }, [blob]);
  if (blob === false || bad) return <p className="mc-blocked">{ctx.s('media.unreadable', 'This picture could not be loaded.')}</p>;
  return <canvas ref={el} role="img" aria-label={caption} aria-busy={!blob || undefined} />;
}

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
              {c.at ? (
                <Uploaded key={c.at.digest} ctx={ctx} at={c.at} caption={c.caption} />
              ) : c.empty ? (
                <p className="mc-blocked">{ctx.s('media.none', 'No picture yet.')}</p>
              ) : !c.src ? (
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
