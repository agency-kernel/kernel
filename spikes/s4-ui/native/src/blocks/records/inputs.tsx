// The inputs of a native records form, chosen from the field's metadata as the web form chooses them: several options
// (checkboxes), a short integer range (a scale of choices), a number box, a segmented row or a choice list for a
// closed list, a day, a wall time (in the record's zone, sent as UTC), a long text, a text (email keyboard for an
// email rule); and the ref-picker, which searches the reference's target through the picker query. No DOM: a date is
// typed as `YYYY-MM-DD` (no platform date picker yet), as the native filter panel does.
import { useEffect, useState } from 'react';
import { Pressable, View } from 'react-native';
import { Text, TextInput } from '../../text.tsx';
import { SEGMENTED_WIDGET } from '@s4/schema';
import { decimalInput, describedIds, fieldHelp, decimalInputText, decimalOf, decimalScale, interpolate, isZoneField, type EntityMeta, type FieldMeta, type Row } from '@s4/runtime';
import { useTaken, withRoom, type RenderCtx } from '@s4/runtime/host';
import { segmentedFits } from '../../../../web/src/blocks/segmented/logic.ts';
import { clearable, filledBy, optionText, pickerArgs, sourceOf } from '../../../../web/src/blocks/picker/logic.ts';
import { useAdded, useOnlyOption } from '../../../../web/src/blocks/picker/hooks.ts';
import { yesNoOf } from '../../../../web/src/inputs/yes-no-logic.ts';
import { pickerHint } from '../../../../web/src/blocks/picker/hint.ts';
import { NativeSegmented } from '../../../../web/src/blocks/segmented/native.tsx';
import { Btn, useMeta, useRecords, useT } from '../kit.tsx';
import { fromLocalInput, intOf, localInput, scaleOf, toggled } from './logic.ts';

type InputProps = { m: FieldMeta | undefined; f: any; value: any; set: (v: any) => void; id: string; label: string; err?: string; zone?: string; locale?: string; ctx?: Pick<RenderCtx, 's'> };

/** A decimal box: the text as typed, the field set by `decimalInput`; a value set from outside replaces the text. */
function NativeDecimal({ th, err, a11y, value, set, locale = 'en', scale }: { th: any; err?: string; a11y: any; value: unknown; set: (v: string | null) => void; locale?: string; scale: number }) {
  const [text, setText] = useState(() => decimalInputText(value, locale, scale));
  useEffect(() => {
    if (decimalInput(text, locale, scale) !== (value === '' || value === undefined ? null : value)) setText(decimalInputText(value, locale, scale));
  }, [value]);
  const bad = decimalOf(text, locale, scale) === undefined;
  return (
    <Box
      th={th}
      err={err || bad}
      {...a11y}
      aria-invalid={bad || a11y['aria-invalid']}
      testID="ff-decimal"
      inputMode="decimal"
      keyboardType="decimal-pad"
      value={text}
      onChangeText={(t: string) => {
        setText(t);
        set(decimalInput(t, locale, scale));
      }}
    />
  );
}

export function Box({ th, err, ...rest }: any) {
  return (
    <TextInput
      {...rest}
      style={{ minHeight: th.control, borderWidth: 1, borderColor: err ? (th.t['field.invalid.border'] ?? th.c('status.danger')) : th.c('surface.border'), borderRadius: th.radius, paddingHorizontal: th.space(2), paddingVertical: th.space(1), fontSize: th.font, fontFamily: th.family, color: th.c('text.default'), backgroundColor: th.c('surface.base') }}
    />
  );
}

/** Space on a box or a choice in a browser: react-native-web presses only buttons and menu items with it. */
const onSpace = (press: () => void): object => ({
  onKeyDown: (e: any) => {
    if (e.key !== ' ') return;
    e.preventDefault();
    if (!e.repeat) press();
  },
});

export function Check({ on, label, onPress, role = 'checkbox' }: { on: boolean; label: string; onPress: () => void; role?: 'checkbox' | 'radio' }) {
  const th = useT();
  return (
    <Pressable role={role} aria-checked={on} aria-label={label} onPress={onPress} {...onSpace(onPress)} style={{ flexDirection: 'row', alignItems: 'center', gap: th.space(2), minHeight: 44 }}>
      <View aria-hidden style={{ width: 22, height: 22, borderWidth: 2, borderColor: th.c('text.muted'), borderRadius: role === 'radio' ? 11 : 4, backgroundColor: on ? th.c('brand.primary') : 'transparent' }} />
      <Text aria-hidden style={{ fontSize: th.font, fontFamily: th.family, color: th.c('text.default') }}>
        {label}
      </Text>
    </Pressable>
  );
}

/** What ties a field to its help (G-PCW-9): the text's id in a browser, the text itself to a device's screen reader. */
const helped = (f: unknown, id: string): object => (fieldHelp(f) ? { 'aria-describedby': describedIds(id, { help: true }), accessibilityHint: fieldHelp(f) } : {});

export function Input({ m, f, value, set, id, label, err, zone, locale, ctx }: InputProps) {
  const th = useT();
  const a11y = { 'aria-label': label, 'aria-invalid': err ? true : undefined, 'aria-required': m?.required || undefined, nativeID: id, ...helped(f, id) };
  if (m?.options.length && m.rules.multiple)
    return (
      <View role="group" aria-label={label} {...helped(f, id)} testID="ff-multiple">
        {m.options.map((o) => (
          <Check key={o.value} label={o.label} on={Array.isArray(value) && value.map(String).includes(o.value)} onPress={() => set(toggled(m.options.map((x) => x.value), value, o.value, !(Array.isArray(value) && value.map(String).includes(o.value))))} />
        ))}
      </View>
    );
  if (m?.type === 'bool') return <YesNo a11y={a11y} err={err} label={label} value={value} nullable={m.nullable} set={set} s={(k, d) => ctx?.s(k, d) ?? d} />;
  // a decimal (x-decimal-ui): typed in the reader's locale, held as `decimalInput` reads it (the canonical value, null
  // when cleared, else the text, which the server refuses for that field), marked invalid while it is not a value
  if (m?.type === 'decimal' && decimalScale(m.rules) !== null) return <NativeDecimal th={th} err={err} a11y={a11y} value={value} set={set} locale={locale} scale={decimalScale(m.rules)!} />;
  if (m?.type === 'int') {
    const scale = scaleOf(m.rules.min, m.rules.max);
    if (scale)
      return (
        <View role="radiogroup" aria-label={label} {...helped(f, id)} testID="ff-scale" style={{ flexDirection: 'row', flexWrap: 'wrap', gap: th.space(1) }}>
          {scale.map((n) => (
            <Btn key={n} role="radio" label={String(n)} pressed={value !== null && value !== '' && Number(value) === n} onPress={() => set(n)} />
          ))}
        </View>
      );
    return <Box th={th} err={err} {...a11y} inputMode="numeric" keyboardType="number-pad" value={value === null || value === undefined ? '' : String(value)} onChangeText={(t: string) => set(intOf(t))} />;
  }
  if (f?.widget === SEGMENTED_WIDGET && segmentedFits(m?.options)) return <NativeSegmented label={label} described={helped(f, id)} options={m!.options} value={value} nullable={m!.nullable} onChange={set} />;
  if (m?.options.length)
    return (
      <View role="radiogroup" aria-label={label} {...helped(f, id)} testID="ff-options">
        {m.options.map((o) => (
          <Check key={o.value} role="radio" label={o.label} on={value === o.value} onPress={() => set(m.nullable && value === o.value ? '' : o.value)} />
        ))}
      </View>
    );
  if (m?.type === 'date') return <Box th={th} err={err} {...a11y} placeholder="YYYY-MM-DD" inputMode="numeric" value={value ?? ''} onChangeText={set} />;
  if (m?.type === 'timestamp') return <WallTime th={th} err={err} a11y={a11y} value={value} zone={zone} set={set} />;
  if (typeof f === 'object' && f.widget === 'textarea') return <Box th={th} err={err} {...a11y} multiline numberOfLines={3} value={value ?? ''} onChangeText={set} />;
  if (isZoneField(m)) return <NativeZone th={th} err={err} a11y={a11y} value={value} set={set} />;
  const email = m?.rules.format === 'email';
  return <Box th={th} err={err} {...a11y} value={value ?? ''} onChangeText={set} {...(email ? { inputMode: 'email', keyboardType: 'email-address', autoCapitalize: 'none' } : {})} />;
}

/** A time zone name (k-reader-time-zone, `format: time_zone`), typed; an edit form whose record holds none starts
 *  with the device's zone (`withDeviceZone`). The server checks the name. */
function NativeZone({ th, err, a11y, value, set }: { th: any; err?: string; a11y: object; value: unknown; set: (v: string | null) => void }) {
  return <Box th={th} err={err} {...a11y} autoCapitalize="none" autoCorrect={false} placeholder="Area/City" value={typeof value === 'string' ? value : ''} onChangeText={(t: string) => set(t.trim() === '' ? null : t.trim())} />;
}

/** A yes/no box (G-PCW-20), the web form's: `mixed` and said in words while nothing is chosen; an optional one is
 *  emptied again with its own button. */
export function YesNo({ a11y, err, label, value, nullable, set, s }: { a11y: any; err?: string; label: string; value: unknown; nullable: boolean; set: (v: boolean | null) => void; s: (key: string, text: string) => string }) {
  const th = useT();
  const on = yesNoOf(value);
  const toggle = () => set(on !== true);
  return (
    <View role="group" aria-label={label} style={{ flexDirection: 'row', alignItems: 'center', gap: th.space(2) }}>
      <Pressable {...a11y} role="checkbox" aria-checked={on === null ? 'mixed' : on} testID="ff-yes-no" onPress={toggle} {...onSpace(toggle)} style={{ minWidth: 44, minHeight: 44, justifyContent: 'center' }}>
        <View aria-hidden style={{ width: 22, height: 22, borderWidth: 2, borderColor: err ? th.c('status.danger') : th.c('text.muted'), borderRadius: 4, backgroundColor: on ? th.c('brand.primary') : 'transparent' }} />
      </Pressable>
      {on === null ? <Text style={{ fontSize: th.small, fontFamily: th.family, color: th.c('text.muted') }}>{s('form.yes_no.unset', 'Not set')}</Text> : nullable ? <Btn label={s('form.yes_no.clear', 'Clear')} name={`${s('form.yes_no.clear', 'Clear')} ${label}`} onPress={() => set(null)} /> : null}
    </View>
  );
}

/** A wall time typed as `YYYY-MM-DDTHH:mm`: the text is kept while typed, the value sent once it is a whole time. */
function WallTime({ th, err, a11y, value, zone, set }: { th: any; err?: string; a11y: object; value: unknown; zone?: string; set: (v: string) => void }) {
  const [text, setText] = useState(localInput(value, zone));
  useEffect(() => {
    if (fromLocalInput(text, zone) !== value) setText(localInput(value, zone));
  }, [value, zone]);
  return (
    <Box
      th={th}
      err={err}
      {...a11y}
      placeholder="YYYY-MM-DDTHH:mm"
      value={text}
      onChangeText={(t: string) => {
        setText(t);
        const utc = fromLocalInput(t, zone);
        if (utc || t === '') set(utc);
      }}
    />
  );
}

/**
 * The generic ref-picker: a search box over the picker query (a records list of the target, so the server applies the
 * caller's view to the search), each record shown by the target's display; the value is the chosen id. A people
 * picker (`send`) searches a directory query and sends the person's link field, never offering one without it.
 */
/** `every`: a bulk action's picked rows (G-PCW-57): it offers what fits each of them, and adds nothing to the list. */
export function RefPicker({ m, f, value, values = {}, every, filling = false, other = false, meta, label, shown, set, id, err, ctx, form }: { m: FieldMeta | undefined; f: any; value: any; values?: Record<string, any>; every?: readonly Record<string, unknown>[]; filling?: boolean; other?: boolean; meta?: EntityMeta | null; label: string; shown?: string; set: (v: any, label?: string, filled?: Record<string, unknown>, auto?: boolean) => void; id: string; err?: string; ctx: RenderCtx; form?: string }) {
  const th = useT();
  const [q, setQ] = useState('');
  const [open, setOpen] = useState(false);
  const send: string | undefined = f.picker.send;
  const target = useMeta(ctx, send ? undefined : f.picker.query);
  const [dq, setDq] = useState('');
  useEffect(() => {
    const t = setTimeout(() => setDq(q), 300);
    return () => clearTimeout(t);
  }, [q]);
  // A declared source (ADR 035): only what fits the form's values, once its parents are set.
  // What the other rows of a repeat hold is not offered, nor chosen for the person when it is all that is left.
  const taken = useTaken(ctx, form, f);
  const args = withRoom(pickerArgs(sourceOf(m), values, target, dq, every), taken.length, ctx, f.picker.query, target?.paging);
  const read = useRecords({}, ctx, args ?? {}, open && args ? f.picker.query : undefined);
  const rows = (read.res.rows).filter((r: any) => !taken.includes(String(r.id)));
  const show = (r: any) => optionText(sourceOf(m), target, r, ctx.locale);
  const hint = pickerHint(m, meta, values, q, ctx, every);
  useOnlyOption({ m, query: f.picker.query, target, values, ctx, filling: filling && !f.picker.distinct_in_repeat }, value, (r) => set(String(r.id), show(r), filledBy(sourceOf(m), target, r), true));
  const added = useAdded({ m, query: f.picker.query, target, values, ctx, filling }, dq === q && !read.loading && !every ? f.picker.create : undefined, q, rows.map(show), (r, text) => (set(String(r.id), text, filledBy(sourceOf(m), target, r)), setOpen(false), setQ('')));
  const placeholder = f.picker.placeholder ?? (m?.label ? interpolate(ctx.s('picker.search', 'Search: {label}'), { label: m.label }) : ctx.s('picker.search_plain', 'Search…'));
  return (
    <View style={{ gap: th.space(1) }}>
      <Box
        th={th}
        err={err}
        nativeID={id}
        role="combobox"
        aria-label={label}
        aria-expanded={open}
        aria-invalid={err ? true : undefined}
        aria-required={m?.required || undefined}
        {...helped(f, id)}
        placeholder={placeholder}
        editable={!hint?.waiting}
        aria-disabled={hint?.waiting || undefined}
        value={open ? q : (shown ?? (value ? String(value) : ''))}
        onFocus={() => setOpen(true)}
        onChangeText={(t: string) => (setOpen(true), setQ(t))}
      />
      {/* G-PCC-PICKER-CLEAR: an optional reference that is set, or set to "Other", can be emptied; clearing sends null. */}
      {clearable(m, value, shown) && !hint?.waiting ? (
        <Pressable
          role="button"
          testID="ref-clear"
          aria-label={interpolate(ctx.s('picker.clear', 'Clear: {label}'), { label: m?.label ?? label ?? '' })}
          hitSlop={8}
          style={{ alignSelf: 'flex-start', minHeight: 44, minWidth: 44, alignItems: 'center', justifyContent: 'center' }}
          onPress={() => (set(null, ''), setQ(''), setOpen(false))}
        >
          {/* native blocks draw no icon yet (registry Icon): a glyph, its name on the button */}
          <Text aria-hidden style={{ fontSize: th.font * 1.25, fontFamily: th.family, color: th.c('text.muted') }}>
            ×
          </Text>
        </Pressable>
      ) : null}
      {open ? (
        <View role={"listbox" as any} aria-label={label}>
          {rows.flatMap((r: Row) => {
            const sent = send ? r[send] : r.id;
            if (send && (typeof sent !== 'string' || sent === '')) return [];
            const text = send ? String(r.display_name ?? '') : show(r);
            return [
              <Pressable key={String(r.id)} role="option" aria-selected={String(sent) === String(value)} onPress={() => (set(String(sent), text, filledBy(sourceOf(m), target, r as any)), setOpen(false), setQ(''))} style={{ minHeight: 44, justifyContent: 'center', paddingHorizontal: th.space(2) }}>
                <Text style={{ fontSize: th.font, fontFamily: th.family, color: th.c('text.default') }}>{text}</Text>
              </Pressable>,
            ];
          })}
          {added.offer ? (
            <Pressable role="option" aria-selected={false} onPress={() => void added.add()} style={{ minHeight: 44, justifyContent: 'center', paddingHorizontal: th.space(2) }}>
              <Text style={{ fontSize: th.font, fontFamily: th.family, color: th.c('text.default') }}>{interpolate(ctx.s('picker.add', 'Add “{label}”'), { label: added.text })}</Text>
            </Pressable>
          ) : null}
          {other ? (
            <Pressable role="option" aria-selected={false} onPress={() => (set(null, ctx.s('picker.other', 'Other')), setOpen(false), setQ(''))} style={{ minHeight: 44, justifyContent: 'center', paddingHorizontal: th.space(2) }}>
              <Text style={{ fontSize: th.font, fontFamily: th.family, color: th.c('text.default') }}>{ctx.s('picker.other', 'Other')}</Text>
            </Pressable>
          ) : null}
        </View>
      ) : null}
      {open && added.note ? <Text role={'status' as any} style={{ fontSize: th.small, fontFamily: th.family, color: th.c('text.muted') }}>{added.note}</Text> : null}
      {hint && (hint.waiting || open) ? <Text style={{ fontSize: th.small, fontFamily: th.family, color: th.c('text.muted') }}>{hint.text}</Text> : null}
    </View>
  );
}
