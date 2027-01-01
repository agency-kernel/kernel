// A file field on a record's detail, native (ADR 031, files step 9): its name and size, a download handed to the share
// sheet, and for a caller who may edit the record an upload through the system picker, a replace and a removal. The
// same strings, calls and server checks as the web field (web/src/records-blocks.tsx); a refusal, or a network
// failure, is said in the field. The device effects are files-io.ts. Keyed by the record and the file's digest where
// it is drawn, so another record starts afresh.
import { useState } from 'react';
import { View } from 'react-native';
import { fileOf, getPath, type EntityMeta, type RecordsApi, type Row } from '@s4/runtime';
import type { ReasonCode } from '@s4/schema';
import type { RenderCtx } from '@s4/runtime/host';
import { Btn, Txt, useT } from '../kit.tsx';
// no extension: the bundler picks files-io.web.ts in a browser build, files-io.ts on a device
import { pickFile, shareFile } from '../../files-io';
import { display, reasonText } from './logic.ts';

export function FileField({ ctx, meta, row, field, changed }: { ctx: RenderCtx; meta: EntityMeta | null; row: Row; field: string; changed?: (v: unknown) => void }) {
  const th = useT();
  const [value, set] = useState<unknown>(getPath(row, field));
  const setValue = (v: unknown) => {
    set(v);
    changed?.(v);
  };
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const api = ctx.api as RecordsApi;
  const entity = meta?.entity ?? '';
  const id = String(row.id);
  const may = row.can?.[`${entity}.update`] === true;
  const file = fileOf(value);
  const refused = (e: ReasonCode) => setError(reasonText(ctx.s, meta, e.code, e.params as Record<string, string>));
  const run = (f: () => Promise<void>) => async () => {
    setBusy(true);
    setError(null);
    try {
      await f();
    } catch {
      setError(ctx.s('file.failed'));
    } finally {
      setBusy(false);
    }
  };
  const download = run(async () => {
    const r = await api.getFile(entity, id, field);
    if (!r.ok) return refused(r.error);
    await shareFile(r.blob, file?.name ?? field);
  });
  const upload = run(async () => {
    const picked = await pickFile();
    if (!picked) return;
    const r = await api.putFile(entity, id, field, picked.data, picked.name);
    if (!r.ok) return refused(r.error);
    setValue(r.file);
  });
  const remove = run(async () => {
    const r = await api.deleteFile(entity, id, field);
    if (!r.ok) return refused(r.error ?? { code: 'internal.error', params: {} });
    setValue(null);
  });
  return (
    <View testID={`file-${field}`} aria-busy={busy || undefined} style={{ gap: th.space(1) }}>
      <Txt>{display(meta, field, value, undefined, ctx.locale)}</Txt>
      {file || may ? (
        <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(2) }}>
          {file ? <Btn label={ctx.s('file.download')} disabled={busy} onPress={download} /> : null}
          {may ? <Btn label={ctx.s(file ? 'file.replace' : 'file.upload')} disabled={busy} onPress={upload} /> : null}
          {may && file ? <Btn label={ctx.s('file.remove')} disabled={busy} onPress={remove} /> : null}
        </View>
      ) : null}
      {error ? (
        <View role="alert">
          <Txt style={{ color: th.c('status.danger') }}>{error}</Txt>
        </View>
      ) : null}
    </View>
  );
}
