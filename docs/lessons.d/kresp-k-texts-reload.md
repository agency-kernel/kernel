# Findings: kresp/k-texts-reload

| id | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-texts-reload-1 | k-app-texts-once's DONE text asked for the runtime texts in both languages online and after a reload; the browser tests checked French on first open and an offline open only by its layout (the second time: the texts-once pre-review found the offline cache missing texts/). An English text is also the renderers' fallback, so a check of it passes with no file read. | A runtime text that moves to a shared file is checked where it can go missing: in each language, on first open, after a reload, and offline after a reload, by a value only the file can give (a marked value served, or the kept file's own). | `test/e2e/texts-reload.spec.ts` (web 375/768/1440 and native 375, en and fr; offline web 375); mutation `kresp-txr-sw-texts` |
