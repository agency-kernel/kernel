// The native blocks of native/src/blocks, by block name: the records-API renderer of each block that has one. The
// registry (native/src/registry.tsx) draws a block with its records renderer when the document's data door is the
// records API, and with its mock renderer otherwise, as the web registry does.
import type { ComponentType } from 'react';
import type { NodeProps } from '@s4/runtime/host';
import { NativeRecordsTable } from './records/table.tsx';
import { NativeRecordsTile } from './records/tile.tsx';
import { NativeRecordsDetail } from './records/detail.tsx';
import { NativeRecordsForm } from './records/form.tsx';

export const RECORDS_BLOCKS: Record<string, ComponentType<NodeProps>> = {
  'table@2': NativeRecordsTable,
  'table@1': NativeRecordsTable,
  'tile@1': NativeRecordsTile,
  'detail@1': NativeRecordsDetail,
  'form@2': NativeRecordsForm,
  'form@1': NativeRecordsForm,
};
