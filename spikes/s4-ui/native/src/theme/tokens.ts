// The native token set: every system and component token of one (scheme, density) as a React Native value. Both
// native themes (NativeWind variables and the react-native-paper theme) are built from this one map, so a token
// change shows in both; a token the map cannot place or convert fails the build (`TokenError`).
import { NotPortable, portable, type NativeValue, type PortableOptions } from './portable.ts';

/** A resolved token as `resolveTokens` (compiler/src/tokens.ts) returns it. */
export type ResolvedToken = { $type: string; $value: unknown };

export type NativeTokens = {
  scheme: string;
  density: string;
  /** Token name → native value. */
  values: Record<string, NativeValue>;
  /** Token name → its DTCG type. */
  types: Record<string, string>;
};

export class TokenError extends Error {
  constructor(readonly problems: string[]) {
    super(`native theme: ${problems.length} token problem(s):\n  ${problems.join('\n  ')}`);
  }
}

/** Converts every resolved token; collects every problem before failing, so one run lists them all. */
export function nativeTokens(resolved: Record<string, ResolvedToken>, scheme: string, density: string, o: PortableOptions): NativeTokens {
  const values: Record<string, NativeValue> = {};
  const types: Record<string, string> = {};
  const problems: string[] = [];
  for (const [name, t] of Object.entries(resolved)) {
    try {
      values[name] = portable(t.$type, t.$value, o);
      types[name] = t.$type;
    } catch (e) {
      if (!(e instanceof NotPortable)) throw e;
      problems.push(`${name}: ${e.message} is not platform-neutral`);
    }
  }
  if (problems.length) throw new TokenError(problems);
  return { scheme, density, values, types };
}

/** The value of a token the native theme reads; an unknown name fails (the token file and the theme disagree). */
export function tokenValue(t: NativeTokens, name: string): NativeValue {
  if (!Object.hasOwn(t.values, name)) throw new TokenError([`${name}: unknown token (not in the token file)`]);
  return t.values[name];
}

export function tokenColor(t: NativeTokens, name: string): string {
  const v = tokenValue(t, name);
  if (typeof v !== 'string') throw new TokenError([`${name}: not a colour`]);
  return v;
}

export function tokenNumber(t: NativeTokens, name: string): number {
  const v = tokenValue(t, name);
  if (typeof v !== 'number') throw new TokenError([`${name}: not a number or a pixel dimension`]);
  return v;
}
