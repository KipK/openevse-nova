import { mount } from 'svelte';
import tokens from './tokens.css?inline';
import App from './App.svelte';
import { startLang } from './lib/i18n.svelte';
import { startTheme } from './lib/theme';

// D1: tokens are injected once as a <style> element, so the build writes no CSS file (A9 sets no style-src).
const style = document.createElement('style');
style.textContent = tokens;
document.head.append(style);

startTheme();
startLang();
mount(App, { target: document.getElementById('app')! });
// The loading screen of index.html. After mount(): if the start fails, it stays.
document.getElementById('boot')?.remove();
