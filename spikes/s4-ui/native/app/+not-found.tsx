// A path that is no route of the app (deeper than a page and a record): back to the role home.
import { Redirect } from 'expo-router';

export default function NotFound() {
  return <Redirect href="/" />;
}
