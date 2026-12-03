// The usager app's entry: the boot step first (src/shell/boot: on the web, the session leaves the address bar before
// Expo Router reads it), then Expo Router, which renders native/app/**.
import './src/shell/boot';
import 'expo-router/entry';
