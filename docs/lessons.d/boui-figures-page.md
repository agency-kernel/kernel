# Lessons of boui/figures-page

| # | Finding | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| boui-65 | The figures page could not list the measures without naming the pack's entities: the server answers one entity at a time. The route was asked for (k-metrics-list, K-RPT) and the page built against its agreed shape | A console page for a route not on main is built against the shape agreed in the owning lane's inbox, marked `live: false` so the product build says not connected and never asks it; its fixture holds that shape, with the owning lane's details (an agency's own figure keeps its goal in `metrics.own`: shown, not edited as a goal) | figures.spec.ts "product build: GET /v1/metrics is not on main yet"; mutations `boui-figures-*` |  | done |
