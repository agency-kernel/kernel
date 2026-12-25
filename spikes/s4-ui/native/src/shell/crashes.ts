// k-client-diagnostics: what the phone app does not catch is reported (runtime `diagnostics`) through React Native's
// global handler; the handler that was there before still runs after the report. In a browser: crashes.web.ts.
import { reportCrash } from '@s4/runtime';

type ErrorUtils = { getGlobalHandler(): (e: unknown, fatal?: boolean) => void; setGlobalHandler(h: (e: unknown, fatal?: boolean) => void): void };

/** Starts reporting; the returned function stops it. */
export function catchCrashes(): () => void {
  const eu = (globalThis as { ErrorUtils?: ErrorUtils }).ErrorUtils;
  if (!eu?.getGlobalHandler || !eu.setGlobalHandler) return () => undefined;
  const before = eu.getGlobalHandler();
  eu.setGlobalHandler((e, fatal) => (reportCrash(e), before?.(e, fatal)));
  return () => eu.setGlobalHandler(before);
}
