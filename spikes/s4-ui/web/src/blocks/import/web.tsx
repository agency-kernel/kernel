// `import@1` on the web: an Import button opening a modal dialog: download the template (Excel, with its drop-downs, or
// CSV), choose a file (read in the browser), see what was read, preview it (the same job, each row tried and undone),
// import (one bulk create job), then the result of each row. A running job goes on when the dialog is closed. Without the create command (pruned) the block is not sent at all; a reader the server does not let
// create (the list answer's `can.create`) gets nothing either.
import { useRef } from 'react';
import { countText, interpolate } from '@s4/runtime';
import type { NodeProps } from '@s4/runtime/host';
import { useImport, type RowResult } from './hooks.ts';
import './styles.css';

export function ImportBlock({ node, ctx }: NodeProps) {
  const imp = useImport(node, ctx);
  const dlg = useRef<HTMLDialogElement>(null);
  if (!imp.meta || !imp.allowed || !imp.fields.length) return null;
  const title: string = node.props.title ?? ctx.s('import.title', 'Import from a file');
  const ph = imp.phase;
  const save = (what: BlobPart, type: string, ext: string) => {
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([what], { type }));
    a.download = `${node.id}-template.${ext}`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(a.href), 60_000);
  };
  const csv = () => {
    save(`﻿${imp.template}`, 'text/csv;charset=utf-8', 'csv');
    (globalThis as any).__lastTemplate = imp.template;
  };
  const excel = async () => save((await imp.workbook()) as BlobPart, 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', 'xlsx');
  const results = (rows: RowResult[], key: string, text: string) => (
    <table className="import-results">
      <caption>{interpolate(ctx.s(key, text), { ok: String(rows.filter((r) => r.ok).length), refused: String(rows.filter((r) => !r.ok).length) })}</caption>
      <thead>
        <tr>
          <th scope="col">{ctx.s('import.row', 'Row')}</th>
          <th scope="col">{ctx.s('import.result', 'Result')}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.row} data-row={r.row} data-ok={r.ok ? 'yes' : 'no'}>
            <th scope="row">{r.row}</th>
            <td>{r.text}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
  const close = () => (dlg.current?.close(), imp.reset());
  return (
    <div className="import-block" data-node={node.id}>
      <button type="button" className="btn" onClick={() => dlg.current?.showModal()}>
        {title}
      </button>
      <dialog ref={dlg} aria-labelledby={`${node.id}-t`} className="import-dialog" onClose={imp.reset}>
        <h2 id={`${node.id}-t`}>{title}</h2>
        <p>{interpolate(ctx.s('import.columns', 'Columns: {columns}.'), { columns: imp.fields.map(imp.label).join(', ') })}</p>
        <p>{interpolate(ctx.s('import.limit', 'At most {max} rows.'), { max: String(imp.max) })}</p>
        <div className="import-templates">
          <button type="button" className="btn" onClick={excel}>
            {ctx.s('import.template_excel', 'Excel template')}
          </button>
          <button type="button" className="btn" onClick={csv}>
            {ctx.s('import.template_csv', 'CSV template')}
          </button>
        </div>
        {(ph.at === 'idle' || ph.at === 'ready') && (
          <label className="import-file">
            {ctx.s('import.file', 'Excel or CSV file')}
            <input type="file" accept=".xlsx,.csv,text/csv,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" onChange={(e) => e.target.files?.[0] && imp.loadFile(e.target.files[0])} />
          </label>
        )}
        {(ph.at === 'idle' || ph.at === 'ready') && ph.error && <p role="alert">{ph.error}</p>}
        {ph.at === 'ready' && (
          <div role="status" className="import-check">
            <p>{countText(ctx, 'import.read', ph.mapped.items.length, '{n} rows read.')}</p>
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
        {ph.at === 'ready' && ph.tried && results(ph.tried, 'import.preview_summary', '{ok} can be added, {refused} would be refused')}
        {ph.at === 'running' && (
          <p role="status">
            <progress max={ph.mapped.items.length} value={ph.count} /> {interpolate(ctx.s('import.progress', '{count} of {total}'), { count: String(ph.count), total: String(ph.mapped.items.length) })}
            <br />
            {ph.preview ? ctx.s('import.previewing', 'Trying the file: nothing is added.') : ctx.s('import.background', 'The import goes on if you leave this window.')}
          </p>
        )}
        {ph.at === 'finished' &&
          (ph.error ? (
            <p role="alert">{ph.error}</p>
          ) : (
            results(ph.results, 'import.summary', '{ok} added, {refused} refused')
          ))}
        <div className="import-actions">
          {ph.at === 'ready' && (
            <button type="button" className="btn" disabled={!ph.mapped.items.length} onClick={imp.preview}>
              {ctx.s('import.preview', 'Preview')}
            </button>
          )}
          {ph.at === 'ready' && (
            <button type="button" className="btn primary" disabled={!ph.mapped.items.length} onClick={imp.submit}>
              {countText(ctx, 'import.go', ph.mapped.items.length, 'Import {n} rows')}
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
