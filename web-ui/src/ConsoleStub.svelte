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

<pre>{text || t('charge.missing')}</pre>
{#if !unlocked}
  <p>{t('developer.locked')}</p>
{/if}

<style>
  pre { flex: 1; overflow: auto; margin: 0; padding: 16px; font: 1rem/1.5 var(--font-mono); white-space: pre-wrap; overflow-wrap: anywhere; }
  p { margin: 0; padding: 12px 16px max(12px, env(safe-area-inset-bottom)); border-top: 1px solid var(--line); color: var(--muted); font-size: .9rem; }
</style>
