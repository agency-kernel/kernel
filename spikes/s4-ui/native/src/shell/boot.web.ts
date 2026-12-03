// Before the router starts, in a browser. The page's content security policy allows no eval, so zod checks without
// compiling code (the web app's own setting, imported first); and the session takes the token and the selection out
// of the address, so Expo Router's first location is an app route.
import '../../../web/src/no-eval.ts';
import { startSession } from './session';

startSession();
