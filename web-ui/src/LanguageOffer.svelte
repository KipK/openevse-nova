<script lang="ts">
  import LanguageStatus from './LanguageStatus.svelte';
  import type { createConnection } from './lib/connection.svelte';
  import { getChoice, getLang, languageName } from './lib/i18n.svelte';
  import { addLanguage, chooseLanguage, downloading, languageRequest } from './lib/languages.svelte';
  import type { Lang } from './lib/prefs';

  // The bar that offers the language of this browser, and the kept language brought to the version of Nova (D5, D6).
  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const info = $derived(connection.info);
  const wanted = $derived(getChoice());
  // Once Nova is on the home network only: before, the setup is in English and memory is short.
  const offered = $derived(!!info?.languages && !!info.network?.station && !info.network.access_point
    && wanted !== getLang() && !info.languages.some(kept => kept.code === wanted));

  // The offer says what becomes of what it asked for; Settings says it for its own.
  let pressed = $state(false);

  function pick(code: Lang) {
    pressed = true;
    void chooseLanguage(code, false);
  }

  // The bar may take the focus with it: the page heading has it then, as after a lock.
  let drawn = false;
  $effect(() => {
    if (offered) drawn = true;
    else if (drawn && pressed && document.activeElement === document.body) {
      document.querySelector<HTMLElement>('h1')?.focus({ preventScroll: true });
    }
  });

  /** Whether the kept pack of `code` is to be downloaded again now: of a former version, with no charge and no update. */
  function due(code: Lang): boolean {
    const state = connection.latest;
    const kept = connection.info?.languages?.find(language => language.code === code);
    return !!kept && kept.version !== connection.info!.build && !!state && state.status.kind !== 'charging'
      && !connection.firmware.active && !state.firmware_update;
  }

  // Once per load. Each new try looks again: all of it may have changed meanwhile.
  let asked = false;
  $effect(() => {
    const code = getLang();
    if (asked || !due(code)) return;
    asked = true;
    void addLanguage(code, () => getLang() === code && due(code));
  });
</script>

{#if offered}
  <div>
    <button type="button" lang={wanted} disabled={downloading()} onclick={() => pick(wanted)}>{languageName(wanted)}</button>
    <button type="button" lang="en" onclick={() => pick('en')}>{languageName('en')}</button>
    <LanguageStatus silent={!pressed || languageRequest()?.code !== wanted} />
  </div>
{/if}

<style>
  div { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; margin-top: 8px; }
  button { min-height: var(--target); padding: 4px 16px; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); font: inherit; font-weight: 740; cursor: pointer; }
  button:first-child { background: var(--lime); color: var(--limeink); }
  button:disabled { cursor: default; }
</style>
