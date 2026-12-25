# Lessons of kresp/k-tile-icon-size-token

| id | What was missing | Rule | Check |
|---|---|---|---|
| kresp-k-tile-icon-size-token-1 | The list-drawer polish (G-PCL-15) declared `--tile-icon-size` in styles.css itself; theme.test.ts refuses a variable no theme declares, but the CI workflow never ran that file, so main went red unnoticed (orch #123, kform #219) | A size the stylesheet reads is a theme token (`tile.icon.size`, `{space.6}`, so a pack may change it); the stylesheet declares no variable of its own; s4-checks.yml runs `test/unit/theme.test.ts` | unit `theme.test.ts` "the web renderer reads only declared tokens", now in CI; mutation `kresp-ti-size-token` |
