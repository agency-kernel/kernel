// `import@1` on the web: an Import button opening a modal dialog: download the template (the export's header row),
// choose a CSV file (parsed in the browser), check what was read, import (one bulk create job), then the result of
// each row. Without the create command (pruned) the block is not sent at all; a reader the server does not let
// create (the list answer's `can.create`) gets nothing either.
import { useRef } from 'react';
import { interpolate } from '@s4/runtime';
import type { NodeProps } from '@s4/runtime/host';
import { useImport } from './hooks.ts';
import './styles.css';

export function ImportBlock({ node, ctx }: NodeProps) {
  const imp = useImport(node, ctx);
  const dlg = useRef<HTMLDialogElement>(null);
  if (!imp.meta || !imp.allowed || !imp.fields.length) return null;
  const title: string = node.props.title ?? ctx.s('import.title', 'Import from a file');
  const ph = imp.phase;
  const download = () => {
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([`﻿${imp.template}`], { type: 'text/csv;charset=utf-8' }));
    a.download = `${node.id}-template.csv`;
    a.dataset.template = 'ready';
    document.body.appendChild(a);
    a.click();
    (globalThis as any).__lastTemplate = imp.template;
    a.remove();
  };
  const close = () => (dlg.current?.close(), imp.reset());
  return (
    <div className="import-block" data-node={node.id}>
      <button type="button" className="btn" onClick={() => dlg.current?.showModal()}>
        {title}
      </button>
      <dialog ref={dlg} aria-labelledby={`${node.id}-t`} className="import-dialog" onClose={imp.reset}>
        <h2 id={`${node.id}-t`}>{title}</h2>
        <p>{interpolate(ctx.s('import.columns', 'Columns: {columns}.'), { columns: imp.fields.map(imp.label).join(', ') })}</p>
        <button type="button" className="btn" onClick={download}>
          {ctx.s('import.template', 'Download the template')}
        </button>
        {(ph.at === 'idle' || ph.at === 'ready') && (
          <label className="import-file">
            {ctx.s('import.file', 'CSV file')}
            <input type="file" accept=".csv,text/csv" onChange={async (e) => e.target.files?.[0] && imp.load(await e.target.files[0].text())} />
          </label>
        )}
        {ph.at === 'ready' && (
          <div role="status" className="import-check">
            <p>{interpolate(ctx.s('import.read', '{n} rows read.'), { n: String(ph.mapped.items.length) })}</p>
            {ph.mapped.problems.length > 0 && (
              <ul>
                {ph.mapped.problems.map((x, i) => (
                  <li key={i} data-code={x.code}>
                    {imp.reason(x.code, x.params)}
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
        {ph.at === 'running' && (
          <p role="status">
            <progress max={ph.mapped.items.length} value={ph.count} /> {interpolate(ctx.s('import.progress', '{count} of {total}'), { count: String(ph.count), total: String(ph.mapped.items.length) })}
          </p>
        )}
        {ph.at === 'finished' &&
          (ph.error ? (
            <p role="alert">{ph.error}</p>
          ) : (
            <table className="import-results">
              <caption>
                {interpolate(ctx.s('import.summary', '{ok} added, {refused} refused'), { ok: String(ph.results.filter((r) => r.ok).length), refused: String(ph.results.filter((r) => !r.ok).length) })}
              </caption>
              <thead>
                <tr>
                  <th scope="col">{ctx.s('import.row', 'Row')}</th>
                  <th scope="col">{ctx.s('import.result', 'Result')}</th>
                </tr>
              </thead>
              <tbody>
                {ph.results.map((r) => (
                  <tr key={r.row} data-row={r.row} data-ok={r.ok ? 'yes' : 'no'}>
                    <th scope="row">{r.row}</th>
                    <td>{r.text}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          ))}
        <div className="import-actions">
          {ph.at === 'ready' && (
            <button type="button" className="btn primary" disabled={!ph.mapped.items.length} onClick={imp.submit}>
              {interpolate(ctx.s('import.go', 'Import {n} rows'), { n: String(ph.mapped.items.length) })}
            </button>
          )}
          <button type="button" className="btn" onClick={close}>
            {ctx.s('import.exit', 'Exit')}
          </button>
        </div>
      </dialog>
    </div>
  );
}
