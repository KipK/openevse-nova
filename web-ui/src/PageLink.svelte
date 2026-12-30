<script lang="ts">
  import { t } from './lib/i18n.svelte';

  // Leaving a page drops its form, so an unsaved edit replaces the link.
  let { to, dirty, unsaved = 'link.save_first' }: {
    to: 'mqtt' | 'measurements' | 'electrical' | 'access'; dirty: boolean; unsaved?: string;
  } = $props();
  const page = $derived(t('nav.' + to));
</script>

{#if dirty}{t(unsaved, { page })}{:else}<a href={'#' + to}>{t('link.open', { page })}</a>{/if}
