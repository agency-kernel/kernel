// The native blocks of native/src/blocks, by block name: the records-API renderer of each block that has one. The
// registry (native/src/registry.tsx) draws a block with its records renderer when the document's data door is the
// records API, and with its mock renderer otherwise, as the web registry does.
import type { ComponentType } from 'react';
import type { NodeProps } from '@s4/runtime/host';
import { NativeRecordsTable } from './records/table.tsx';
import { NativeRecordsTile } from './records/tile.tsx';
import { NativeRecordsDetail } from './records/detail.tsx';
import { NativeRecordsForm } from './records/form.tsx';
import { NativeRecordsCalendar } from './records/calendar.tsx';
import { NativeHistory } from './records/history.tsx';
import { NativeOnboarding } from './records/onboarding.tsx';
import { NativeRouteForm } from './records/route-form.tsx';

export const RECORDS_BLOCKS: Record<string, ComponentType<NodeProps>> = {
  'table@2': NativeRecordsTable,
  'table@1': NativeRecordsTable,
  'tile@1': NativeRecordsTile,
  'detail@1': NativeRecordsDetail,
  'form@2': NativeRecordsForm,
  'form@1': NativeRecordsForm,
  'calendar@1': NativeRecordsCalendar,
};

/** Blocks that exist on the records API only (the mock door has no trail, saved views or settings): drawn on the
 *  records door, nothing elsewhere, as the web registry's `recordsOnly`. */
export const RECORDS_ONLY_BLOCKS: Record<string, ComponentType<NodeProps>> = {
  'history@1': NativeHistory,
  'onboarding@1': NativeOnboarding,
  'route-form@1': NativeRouteForm,
  'route-form@2': NativeRouteForm,
  'route-form@3': NativeRouteForm,
};
