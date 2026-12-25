# Lessons of kresp/k-detail-link-action

| id | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-detail-link-action-1 | The records detail drew each action by its kind but sent a `link` action (an outside address) down the route branch, so on the web it went to `#undefined`; the native detail drew nothing for it (found by rev8, kresp #210) | A block that draws actions itself names every kind it draws; a `link` goes to its `href` (in a new tab on the web), on both renderers | e2e `detail-header.spec.ts` "DETAIL LINK" (web and native); mutations `kresp-la-web-link`, `kresp-la-web-new-tab`, `kresp-la-native-link` |
