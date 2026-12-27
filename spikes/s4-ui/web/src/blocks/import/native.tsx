// `import@1` on native: the same flow with the CSV pasted into a text box (no file picker in this build): check what
// was read, preview it, import (one bulk create job), then the result of each row.
import { useState } from 'react';
import { Pressable, View } from 'react-native';
import { Text, TextInput } from '../../../../native/src/text.tsx';
import { countText, interpolate } from '@s4/runtime';
import { useHoldPopups, type NodeProps } from '@s4/runtime/host';
import { useT } from '../../../../native/src/registry.tsx';
import { useImport, type RowResult } from './hooks.ts';

export function NativeImport({ node, ctx }: NodeProps) {
  const th = useT();
  const imp = useImport(node, ctx);
  const [text, setText] = useState('');
  useHoldPopups(!!text.trim() && imp.phase.at !== 'finished'); // ADR 036: no popup over unsaved input
  if (!imp.meta || !imp.allowed || !imp.fields.length) return null;
  const title: string = node.props.title ?? ctx.s('import.title', 'Import from a file');
  const ph = imp.phase;
  const t = { color: th.c('text.default'), fontSize: th.font, fontFamily: th.family };
  const btn = (label: string, onPress: () => void, disabled = false) => (
    <Pressable role="button" aria-disabled={disabled || undefined} disabled={disabled} onPress={onPress} style={{ minHeight: th.control, minWidth: 44, paddingHorizontal: 14, justifyContent: 'center', alignSelf: 'flex-start', borderRadius: th.radius, borderWidth: 1, borderColor: th.c('surface.border'), backgroundColor: th.c('surface.base'), opacity: disabled ? 0.45 : 1 }}>
      <Text style={t}>{label}</Text>
    </Pressable>
  );
  const list = (rows: RowResult[]) => (
    <View role="list" style={{ gap: th.space(1) }}>
      {rows.map((r) => (
        <View role="listitem" key={r.row}>
          <Text style={{ ...t, color: r.ok ? th.c('text.default') : th.c('status.danger') }}>
            {interpolate(ctx.s('import.row_result', 'Row {row}: {result}'), { row: String(r.row), result: r.text })}
          </Text>
        </View>
      ))}
    </View>
  );
  return (
    <View role="region" aria-label={title} style={{ gap: th.space(3), padding: th.space(4), borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, backgroundColor: th.c('surface.raised') }}>
      <Text role="heading" aria-level={2} style={{ ...t, fontWeight: '700' }}>
        {title}
      </Text>
      <Text style={{ ...t, color: th.c('text.muted') }}>{interpolate(ctx.s('import.columns', 'Columns: {columns}.'), { columns: imp.fields.map(imp.label).join(', ') })}</Text>
      <TextInput aria-label={ctx.s('import.paste', 'CSV text')} multiline numberOfLines={6} value={text} onChangeText={setText} style={{ ...t, minHeight: th.control * 3, borderWidth: 1, borderColor: th.c('surface.border'), borderRadius: th.radius, padding: th.space(2) }} />
      {btn(ctx.s('import.check', 'Check'), () => imp.load(text), !text.trim())}
      {ph.at === 'ready' ? (
        <View role="status" style={{ gap: th.space(1) }}>
          <Text style={t}>{countText(ctx, 'import.read', ph.mapped.items.length, '{n} rows read.')}</Text>
          {ph.mapped.problems.map((x, i) => (
            <Text key={i} style={{ ...t, color: th.c('status.warning') }}>
              {imp.reason(x.code, x.params)}
            </Text>
          ))}
          {ph.error ? (
            <Text role="alert" style={t}>
              {ph.error}
            </Text>
          ) : null}
          {ph.tried ? list(ph.tried) : null}
          {btn(ctx.s('import.preview', 'Preview'), imp.preview, !ph.mapped.items.length)}
          {btn(countText(ctx, 'import.go', ph.mapped.items.length, 'Import {n} rows'), imp.submit, !ph.mapped.items.length)}
        </View>
      ) : null}
      {ph.at === 'running' ? <Text role="status" style={t}>{interpolate(ctx.s('import.progress', '{count} of {total}'), { count: String(ph.count), total: String(ph.mapped.items.length) })}</Text> : null}
      {ph.at === 'finished' ? (
        ph.error ? (
          <Text role="alert" style={t}>
            {ph.error}
          </Text>
        ) : (
          list(ph.results)
        )
      ) : null}
    </View>
  );
}
