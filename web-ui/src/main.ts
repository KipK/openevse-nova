import { mount } from 'svelte';
import './tokens.css';
import App from './App.svelte';
import { startLang } from './lib/i18n.svelte';
import { startTheme } from './lib/theme';
import { listenForInstall } from './lib/install.svelte';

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
// The loading screen of index.html stays while the language is read, and for good if the start fails.
void startLang().then(() => {
  mount(App, { target: document.getElementById('app')! });
  document.getElementById('boot')?.remove();
});
