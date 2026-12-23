import { mount } from 'svelte';
import tokens from './tokens.css?inline';
import App from './App.svelte';
import { startLang } from './lib/i18n.svelte';
import { startTheme } from './lib/theme';
import { listenForInstall } from './lib/install.svelte';

// D1: tokens are injected once as a <style> element, so the build writes no CSS file (A9 sets no style-src).
const style = document.createElement('style');
style.textContent = tokens;
document.head.append(style);

// Over http no browser installs the page, so the manifest would only cost a request. The cookies let it pass a proxy's login.
if (location.protocol === 'https:') {
  const manifest = document.createElement('link');
  manifest.rel = 'manifest';
  manifest.crossOrigin = 'use-credentials';
  manifest.href = '/manifest.webmanifest';
  document.head.append(manifest);
}

listenForInstall();
startTheme();
startLang();
mount(App, { target: document.getElementById('app')! });
// The loading screen of index.html. After mount(): if the start fails, it stays.
document.getElementById('boot')?.remove();
