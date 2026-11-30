// The app's page runs under a content security policy without `unsafe-eval` (crates/server/src/ui.rs). zod compiles
// its checks with `Function` when it may, and probes for that once, which such a page logs as a refused script.
// Jitless mode checks values without compiling code. Imported first by main.tsx: the probe runs as schemas are
// defined, so the setting must come before any module that defines one.
import { z } from 'zod';

z.config({ jitless: true });
