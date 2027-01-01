// The tests of the pages in French have its texts from the start, as a page that has read its pack.
import { addPack } from '../src/lib/i18n.svelte';
import fr from '../src/locales/fr.json';

addPack('fr', fr);
