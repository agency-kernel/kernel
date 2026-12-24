# Lessons from boui/console-fixture-shapes

| # | Rule | Check | Status |
|---|---|---|---|
| boui-34 | A fixture that stands for a live endpoint is held against that endpoint's real answer in the live suite: same fields, same kinds, keyed data compared key by key against the real item. What it holds that the server does not send is listed with its reason, and the list fails once the server sends it. A fixture that drifts tests a page against an answer that never comes. | `test/console/live/fixtures.spec.ts`; five drifts (an invented field, a renamed one, an invented setting, an overlay value of another kind, a dropped exemption) each fail it | new |
