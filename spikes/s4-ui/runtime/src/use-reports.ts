// k-client-diagnostics part 2: the app's reports go through its records API once it has one (runtime `diagnostics`).
import { useEffect, useRef } from 'react';
import { setReportPage, setReportSink, type AppInfo, type DiagnosticReport } from './diagnostics.ts';

type ReportsApi = { diagnostic?: (r: DiagnosticReport) => Promise<unknown> };

/** Sends the app's reports through `api`, naming `page`, the page shown. The last API stays while a page loads (a
 * crash then is reported too); the mock API has no server, so nothing is sent with it. */
export function useReports(api: ReportsApi | undefined, app: AppInfo, page: string | undefined) {
  const shown = useRef(page);
  shown.current = page;
  // known while the page is drawn, before the sink's effect: a block that breaks on the first page names it
  setReportPage(() => shown.current);
  useEffect(() => {
    if (!api?.diagnostic) return;
    setReportSink({ send: (r) => api.diagnostic!(r), app, page: () => shown.current });
  }, [api, app.client, app.app_version, app.platform]);
}
