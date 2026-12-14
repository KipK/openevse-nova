<script lang="ts">
  import { t } from './lib/i18n.svelte';
</script>

<main>
  <h1>{t('app.name')}</h1>
</main>

<style>
  main {
    padding: var(--gap);
    background: var(--paper);
    color: var(--ink);
  }
</style>
