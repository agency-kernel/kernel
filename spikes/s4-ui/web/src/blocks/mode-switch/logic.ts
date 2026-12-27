// `mode-switch@1` logic shared by web and native: it lives in the runtime (runtime/src/mode.ts), where the host reads
// the shell's current mode into the page scope (`context.mode`, k-query-context-args).
export { currentMode, isCurrent, keepMode, lastMode, optionArgs, shownOptions, type ModeItem, type ModeOption } from '@s4/runtime';
