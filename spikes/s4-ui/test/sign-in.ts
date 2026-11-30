// The bearer token of a browser test, handed over as a sign-in does it: in the tab's sessionStorage, never in the
// URL (GA25). Set before the page's scripts run, on every navigation of the page (the last call wins).
import type { Page } from '@playwright/test';

export const signIn = (page: Page, token: string) => page.addInitScript((t) => sessionStorage.setItem('s4.token', t), token);
