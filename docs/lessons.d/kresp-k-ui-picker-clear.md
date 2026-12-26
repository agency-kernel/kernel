# Lessons of kresp/k-ui-picker-clear

| id | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-ui-picker-clear-1 | The single reference picker of an optional field could be set but never emptied again (G-PCC-PICKER-CLEAR, found by PC-C on attendance forms) | Once set, the picker of an optional reference shows a clear button (named "Clear: {label}", a full target, reached by the keyboard) on web and native; clearing empties it and sends `null`; a required field shows none | e2e `picker-clear.spec.ts` (web and native, 375 and 1440 px); mutations `kresp-pc-web-clear`, `kresp-pc-web-null`, `kresp-pc-required`, `kresp-pc-native-clear` |
