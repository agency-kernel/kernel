// Dev endpoints and the seeded test user. A dev build on a simulator reaches the Mac through these URLs;
// set them in .env (EXPO_PUBLIC_*) for a device on the LAN.
export const config = {
  powersyncUrl: process.env.EXPO_PUBLIC_POWERSYNC_URL ?? 'http://127.0.0.1:58080',
  apiUrl: process.env.EXPO_PUBLIC_API_URL ?? 'http://127.0.0.1:56080',
  devSub: process.env.EXPO_PUBLIC_DEV_SUB ?? '',
  devTid: process.env.EXPO_PUBLIC_DEV_TID ?? '',
};
