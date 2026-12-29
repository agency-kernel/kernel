// Before the router starts. On a device the session has no address bar (boot.web.ts); crashes are reported from here
// on, so one while the app reads its session or clients file is kept and sent once the app has its API (k-client-diagnostics).
import { catchCrashes } from './crashes';

catchCrashes();
