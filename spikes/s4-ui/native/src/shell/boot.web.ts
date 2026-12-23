// Before the router starts, in a browser. The page's content security policy allows no eval, so zod checks without
// compiling code (the web app's own setting, imported first); and the session takes the selection and a sign-in
// link out of the address, so Expo Router's first location is an app route. The browser sign-in runs after, before
// the shell renders (session.web.ts sessionReady).
import '../../../web/src/no-eval.ts';
import './reset.css';
import { prepareSession, sessionReady } from './session.web.ts';

prepareSession();
void sessionReady();
