// Node resolve hook for the native block tests: `react-native` resolves to react-native-web, as the native harness
// and the Expo web export bundle it, so React Native components render to markup under node:test.
export async function resolve(spec, ctx, next) {
  return next(spec === 'react-native' ? 'react-native-web' : spec, ctx);
}
