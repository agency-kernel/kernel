// The web yes/no box of a records form: "mixed" and said in words while nothing is chosen; an optional one is emptied
// again with its own button.
import type { RenderCtx } from '@s4/runtime/host';
import { yesNoOf } from './yes-no-logic.ts';

export function YesNoInput({ common, value, nullable, set, ctx }: { common: Record<string, unknown> & { id: string }; value: unknown; nullable: boolean; set: (v: boolean | null) => void; ctx: Pick<RenderCtx, 's'> }) {
  const on = yesNoOf(value);
  return (
    <span className="ff-choice" data-yes-no={String(on)}>
      <input
        {...common}
        type="checkbox"
        checked={on === true}
        ref={(el) => {
          if (el) el.indeterminate = on === null;
        }}
        onChange={(e) => set(e.target.checked)}
      />
      {on === null ? (
        <span className="ff-hint">{ctx.s('form.yes_no.unset', 'Not set')}</span>
      ) : (
        nullable && (
          <button type="button" className="btn" id={`${common.id}-clear`} aria-labelledby={`${common.id}-clear ${common.id}-label`} onClick={() => set(null)}>
            {ctx.s('form.yes_no.clear', 'Clear')}
          </button>
        )
      )}
    </span>
  );
}
