import type { CapacitorConfig } from '@capacitor/cli';

const config: CapacitorConfig = {
  appId: 'com.fazax.nexora.wallet',
  appName: 'NEXORA Wallet',
  webDir: 'frontend/dist',
  server: {
    androidScheme: 'https',
  },
  plugins: {
    SplashScreen: {
      launchShowDuration: 800,
      backgroundColor: '#101318',
    },
    StatusBar: {
      style: 'dark',
      backgroundColor: '#101318',
      overlaysWebView: false,
    },
  },
};

export default config;
