// k-dashboard-personal: the test page both the unit tests and the browser tests compile: a grid of four tiles, two only
// a coordinator reads, one only a carer, one both.
export const tile = (id: string, query: string, label: string, value: string) => ({ type: 'block', id, block: 'tile@1', props: { query, label, value, format: 'integer' } });
export const DASH = (personal: any) => ({
  format: 'ui/1',
  id: 'page.dash',
  route: '/dash',
  title: 'Dashboard',
  layout: {
    type: 'grid',
    id: 'tiles',
    personal,
    children: [
      { ...tile('visits', 'q.kpi.today', 'Visits today', 'value'), span: { compact: 6, expanded: 3 } },
      { ...tile('invoices', 'q.invoices.month', 'Invoices', 'amount'), span: { compact: 6, expanded: 3 } },
      { ...tile('left', 'q.kpi.mine', 'Visits left', 'visits_left'), span: { compact: 6, expanded: 3 } },
      { ...tile('hours', 'q.me.profile', 'Hours this week', 'hours_week'), span: { compact: 6, expanded: 3 } },
    ],
  },
});
