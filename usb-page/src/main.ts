import { mount } from 'svelte';
import '../../web-ui/src/tokens.css';
import App from './App.svelte';
import { pick, setLang } from './i18n.svelte';

// The tokens of Nova take the theme from data-theme: here it follows the system, and nothing is stored.
const dark = matchMedia('(prefers-color-scheme: dark)');
const theme = () => (document.documentElement.dataset.theme = dark.matches ? 'dark' : 'light');
dark.addEventListener('change', theme);
theme();

setLang(pick(navigator.languages));
mount(App, { target: document.getElementById('app')! });
