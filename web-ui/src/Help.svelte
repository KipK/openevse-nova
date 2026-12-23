<script module lang="ts">
  import { createContext } from 'svelte';
  // The firmware's build, from the last `info` message: App provides it once for every "?".
  export const [getBuild, setBuild] = createContext<() => string | undefined>();
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import ChargeDialog from './ChargeDialog.svelte';
  import { guideUrl, helpRef, readHelp, type Topic } from './lib/help';
  import { getLang, t } from './lib/i18n.svelte';

  // `label` is the name of the setting.
  let { topic, label }: { topic: Topic; label: string } = $props();
  const build = getBuild();
  const id = $props.id();
  let dialog = $state<ReturnType<typeof ChargeDialog>>();
  // The window exists from the first click only.
  let used = $state(false);
  let help = $state.raw<Awaited<ReturnType<typeof readHelp>>>();
  let guide = $state('');
  let failed = $state(false);

  async function open(event: MouseEvent & { currentTarget: HTMLButtonElement }) {
    const from = event.currentTarget;
    used = true;
    await tick();
    dialog!.show(from);
  }

  // Runs when the window's content appears, and stops the reading when it goes.
  function read() {
    const abort = new AbortController();
    untrack(() => {
      help = undefined;
      failed = false;
      const ref = helpRef(build());
      readHelp(topic, getLang(), ref, abort).then(
        text => { help = text; guide = guideUrl(ref, text.link.path); },
        () => { failed = true; });
    });
    return () => abort.abort();
  }
</script>

<button type="button" class="help" aria-haspopup="dialog" aria-label={t('help.button', { name: label })} onclick={open}>?</button>
{#if used}
  <ChargeDialog bind:this={dialog} title={label} {id}>
    <div class="text" {@attach read}>
      <div aria-live="polite">
        {#if help}
          <div lang={help.lang}>
            {#each help.blocks as block, i (i)}
              {#if block.list}
                <ul>{#each block.items as parts, j (j)}<li>{@render bold(parts)}</li>{/each}</ul>
              {:else}
                <p>{@render bold(block.items[0]!)}</p>
              {/if}
            {/each}
            <a href={guide} target="_blank" rel="noopener">{help.link.text}</a>
          </div>
        {:else}
          <p>{t(failed ? 'help.failed' : 'app.loading')}</p>
        {/if}
      </div>
      <p class="source">{t('help.source')}</p>
    </div>
  </ChargeDialog>
{/if}

{#snippet bold(parts: string[])}
  {#each parts as part, i (i)}{#if i % 2}<strong>{part}</strong>{:else}{part}{/if}{/each}
{/snippet}

<style>
  /* A 44 px target around a small circle: the negative margins keep it from making its row taller. */
  .help {
    position: relative;
    flex: none;
    width: var(--target);
    min-height: var(--target);
    margin: -11px -9px -11px 0;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: none;
    color: var(--muted);
    font: inherit;
    font-size: .85rem;
    font-weight: 700;
    cursor: pointer;
  }
  .help::before { content: ''; position: absolute; inset: 9px; border: 1px solid; border-radius: 50%; }
  /* The window may stand inside an installer form, whose paragraphs are muted and without margin. */
  .text { overflow-wrap: anywhere; }
  .text p, .text ul { margin: 0 0 12px; color: var(--ink); }
  .text ul { padding-inline-start: 1.3em; }
  .text a { display: inline-flex; align-items: center; min-height: var(--target); margin-bottom: 8px; color: var(--ink); }
  .text .source { margin: 0; color: var(--muted); font-size: .85rem; }
</style>
