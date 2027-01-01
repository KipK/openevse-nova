<script lang="ts">
  import { t } from './lib/i18n.svelte';
  import { languageRequest } from './lib/languages.svelte';

  // What becomes of the language the user picked, in the offer and in Settings. Always there, even with nothing to
  // say: a screen reader announces a change of text, not a status that comes filled.
  // Each says its own requests only: the offer is above Settings too.
  let { offer = false }: { offer?: boolean } = $props();
  const request = $derived(languageRequest()?.offer === offer ? languageRequest() : null);
</script>

<p role="status">{request ? t(request.error ?? 'lang.downloading') : ''}</p>

<style>
  p { margin: 0; padding: 0 16px; color: var(--muted); }
  p:not(:empty) { padding-block: 6px; }
</style>
