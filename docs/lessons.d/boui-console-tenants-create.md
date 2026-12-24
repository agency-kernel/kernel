# Lessons from boui/console-tenants-create

| # | Rule | Check | Status |
|---|---|---|---|
| boui-39 | A merged commit's title is not what it holds: read its diff (`git show --stat`, and the md5 of its +/- lines against a branch's delta) before taking a row because a title says an endpoint landed. Twice in one day a landing carried another branch's title: one said platform values, and held agency creation. | `routes.yaml` names the route, or it has not landed | new |
| boui-40 | What the server answers once and keeps no copy of (a new agency's invitation) is shown whole to whoever must hand it on, and kept where the page's going away cannot lose it (`Console`, as the answered rows), until the next one takes its place. Say what the server does not do ("sends no email") and that it is shown only there. The console invents no link around it. | `tenants-create.spec.ts` "the invitation stays until the next agency is added": kept in the form instead, it fails | new |
