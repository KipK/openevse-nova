<script lang="ts">
  import { onMount } from 'svelte';
  import { t } from './lib/i18n.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { consoleStream, unlocked }: {
    consoleStream: Pick<ReturnType<typeof createConnection>, 'subscribe' | 'unsubscribe' | 'onConsole'>;
    unlocked: boolean;
  } = $props();
  let text = $state('');

  onMount(() => {
    const removeListener = consoleStream.onConsole(message => { text = message.text; });
    consoleStream.subscribe(null);
    return () => {
      removeListener();
      consoleStream.unsubscribe();
    };
  });
</script>

<div>
  <h3>{t('developer.console')}</h3>
  <pre>{text || t('charge.missing')}</pre>
  {#if !unlocked}
    <p>{t('developer.locked')}</p>
  {/if}
</div>

<style>
  div { padding: 16px; }
  h3, p { margin: 0; font-size: .9rem; }
  pre { margin: 8px 0; padding: 8px; border: 1px solid var(--line); white-space: pre-wrap; overflow-wrap: anywhere; }
  p { color: var(--muted); }
</style>
