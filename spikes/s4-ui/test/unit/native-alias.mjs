// Node resolve hook for the native block tests: `react-native` resolves to react-native-web, as the native harness
// and the Expo web export bundle it, so React Native components render to markup under node:test. The files I/O
// and the icons' SVG take their browser build, as the web export does: the device build's expo modules do not load under Node.
export async function resolve(spec, ctx, next) {
  if (/\/files-io(\.ts)?$/.test(spec)) return next(spec.replace(/(\.ts)?$/, '.web.ts'), ctx);
  if (spec === 'react-native-svg') return next('react-native-svg/lib/commonjs/ReactNativeSVG.web.js', ctx);
  return next(spec === 'react-native' ? 'react-native-web' : spec, ctx);
}
