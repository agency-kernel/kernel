// Block props by `name@version`, and plugin block declarations.
import { z } from 'zod';
import { Args, Label, map, NodeId } from '../common.ts';
import { BindingRef, CallRef, CommandRef, PluginRef, QueryRef, REF_KINDS, RouteRef, SourceRef } from '../refs.ts';
import { Action } from '../actions.ts';
import { TableProps } from './table.ts';
import { CompareProps } from './compare.ts';
import { QuizProps } from './quiz.ts';
import { BoardProps } from './board.ts';
import { DetailProps } from './detail.ts';
import { FormProps } from './form.ts';
import { TileProps } from './tile.ts';
import { CalendarProps } from './calendar.ts';
import { Notice2Props, NoticeProps } from './notice.ts';
import { MapProps } from './map.ts';
import { FilterBarProps } from './filter-bar.ts';
import { FilterPanelProps } from './filter-panel.ts';
import { TimeframeProps } from './timeframe.ts';
import { SavedViewsProps } from './saved-views.ts';
import { HistoryProps } from './history.ts';
import { InboxProps } from './inbox.ts';
import { OnboardingProps } from './onboarding.ts';
import { ContactProofProps } from './contact-proof.ts';
import { SettingsProps } from './settings.ts';
import { RouteForm2Props, RouteFormProps } from './route-form.ts';
import { DirectoryProps } from './directory.ts';
import { PageHeaderProps } from './page-header.ts';
import { WidgetCardProps } from './widget-card.ts';
import { modeSwitchProps } from './mode-switch.ts';
import { bulkBarProps } from './bulk-bar.ts';
import { importProps } from './import.ts';
import { weeklyGridProps } from './weekly-grid.ts';
import { chooserProps } from './chooser.ts';
import { ChartProps } from './chart.ts';
import { orderProps } from './order.ts';
import { mediaCardProps } from './media-card.ts';
import { mediaProps } from './media.ts';
import { VideoCallProps } from './video-call.ts';

export * from './binding.ts';
export * from './table.ts';
export * from './detail.ts';
export * from './form.ts';
export * from './tile.ts';
export * from './calendar.ts';
export * from './history.ts';
export * from './filter-bar.ts';
export * from './filter-panel.ts';
export * from './timeframe.ts';
export * from './saved-views.ts';
export * from './inbox.ts';
export * from './onboarding.ts';
export * from './contact-proof.ts';
export * from './settings.ts';
export * from './route-form.ts';
export * from './directory.ts';
export * from './page-header.ts';
export * from './widget-card.ts';
export * from './table-limits.ts';
export * from './notice.ts';
export * from './map.ts';
export * from './bulk-bar.ts';
export * from './import.ts';
export * from './weekly-grid.ts';
export * from './chooser.ts';
export * from './segmented.ts';
export * from './chart.ts';
export * from './order.ts';
export * from './minutes.ts';
export * from './scaled.ts';
export * from './compare.ts';
export * from './quiz.ts';
export * from './board.ts';
export * from './media-card.ts';
export * from './video-call.ts';
export * from './media.ts';

/** Commands a table's selected rows take at once, as bulk jobs (block B3): blocks/bulk-bar.ts. */
export const BulkBarProps = bulkBarProps({ Label, NodeId, CommandRef, QueryRef, CallRef, Args });
/** Rows in from a CSV file through one bulk create job (block B5): blocks/import.ts. */
export const ImportProps = importProps({ Label, CommandRef, Args, QueryRef, Map: map });
/** Weekly time windows of a list as a days x times grid (block B4): blocks/weekly-grid.ts. */
export const WeeklyGridProps = weeklyGridProps({ Label, QueryRef, CommandRef, Args });
/** What to create, as a list of options each leading to one ref (block B6): blocks/chooser.ts. */
export const ChooserProps = chooserProps({ Label, NodeId, RouteRef, CommandRef, CallRef, Args });
/** Rows as media cards or a gallery, opening declared hosts only (block B7): blocks/media.ts. */
export const MediaProps = mediaProps({ Label, QueryRef, Args });
/** Modes of a page as explicit routes: blocks/mode-switch.ts. */
export const ModeSwitchProps = modeSwitchProps({ Label, RouteRef, Args });
/** The display order of a list's rows, by drag or keyboard (gap G98): blocks/order.ts. */
export const OrderProps = orderProps({ Label, QueryRef, CommandRef, Args, BindingRef });
/** A list's rows as image and video cards (gap G100): blocks/media-card.ts. */
export const MediaCardProps = mediaCardProps({ Label, QueryRef, Args });

export const BLOCK_PROPS: Record<string, z.ZodTypeAny> = {
  'table@2': TableProps,
  'table@1': TableProps,
  'detail@1': DetailProps,
  'compare@1': CompareProps,
  'quiz@1': QuizProps,
  'board@1': BoardProps,
  'form@2': FormProps,
  'form@1': FormProps,
  'tile@1': TileProps,
  'calendar@1': CalendarProps,
  'notice@2': Notice2Props,
  'notice@1': NoticeProps,
  'map@1': MapProps,
  'filter-bar@1': FilterBarProps,
  'filter-panel@1': FilterPanelProps,
  'timeframe@1': TimeframeProps,
  'bulk-bar@1': BulkBarProps,
  'import@1': ImportProps,
  'weekly-grid@1': WeeklyGridProps,
  'chooser@1': ChooserProps,
  'chart@1': ChartProps,
  'media@1': MediaProps,
  'saved-views@1': SavedViewsProps,
  'history@1': HistoryProps,
  'settings@1': SettingsProps,
  'route-form@2': RouteForm2Props,
  'inbox@1': InboxProps,
  'onboarding@1': OnboardingProps,
  'contact-proof@1': ContactProofProps,
  'route-form@1': RouteFormProps,
  'directory@1': DirectoryProps,
  'page-header@1': PageHeaderProps,
  'widget-card@1': WidgetCardProps,
  'mode-switch@1': ModeSwitchProps,
  'order@1': OrderProps,
  'media-card@1': MediaCardProps,
  'video-call@1': VideoCallProps,
};

/** Plugin block declaration (tenant.yaml `plugin_blocks`): every prop with its type; refs by kind name. */
export const PLUGIN_PROP_TYPES = ['string', 'label', 'number', 'boolean', 'action', ...REF_KINDS] as const;
export const PluginBlockDecl = z.object({ props: z.record(z.string().regex(/^[a-z][a-z0-9_]*$/), z.enum(PLUGIN_PROP_TYPES)) }).strict();
export function pluginBlockSchema(decl: { props: Record<string, string> }): z.ZodTypeAny {
  const ref: Record<string, z.ZodTypeAny> = { command: CommandRef, query: QueryRef, source: SourceRef, route: RouteRef, plugin: PluginRef, call: CallRef };
  const plain: Record<string, z.ZodTypeAny> = { string: z.string().max(500), label: Label, number: z.number(), boolean: z.boolean(), action: z.lazy(() => Action) };
  const shape: Record<string, z.ZodTypeAny> = {};
  for (const [name, type] of Object.entries(decl.props)) {
    const isRef = (REF_KINDS as readonly string[]).includes(type);
    if (isRef !== (REF_KINDS as readonly string[]).includes(name) || (isRef && name !== type))
      throw new Error(`plugin prop "${name}": a ref name must hold that ref kind, and a ref kind must use its ref name`);
    const t = isRef ? ref[type] : plain[type];
    if (!t) throw new Error(`plugin prop "${name}": unknown type ${type}`);
    shape[name] = t.optional();
  }
  return z.object(shape).strict();
}
