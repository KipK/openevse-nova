<script lang="ts">
  import LanguageStatus from './LanguageStatus.svelte';
  import type { createConnection } from './lib/connection.svelte';
  import { getChoice, getLang, languageName, loadPack } from './lib/i18n.svelte';
  import { addLanguage, chooseLanguage, downloading, forgetRequest, languageRequest, readKept } from './lib/languages.svelte';
  import type { Lang } from './lib/prefs';

  // The bar that offers the language of this browser, and the kept language brought to the version of Nova (D5, D6).
  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const info = $derived(connection.info);
  const wanted = $derived(getChoice());
  const kept = (code: Lang) => info?.languages?.find(language => language.code === code);
  // Once Nova is on the home network only: before, the setup is in English and memory is short. What was asked there
  // keeps the bar until it ends: Nova says that it keeps the language before the page has read it.
  const offered = $derived(!!languageRequest()?.offer && languageRequest()!.code === wanted
    || !!info?.languages && !!info.network?.station && !info.network.access_point && wanted !== getLang() && !kept(wanted));

  let pressed = false;

  function pick(code: Lang) {
    // English stops a download that is waited for.
    if (code !== 'en' && downloading()) return;
    pressed = true;
    void chooseLanguage(code, false, true);
  }

  // Kept, wanted and not shown: its read at the start failed, or the one after its download. Three more tries per load.
  const unread = $derived(wanted !== getLang() && !downloading() && kept(wanted) ? wanted : undefined);
  let reads = 0;
  $effect(() => {
    const code = unread;
    if (!code) return;
    let timer: ReturnType<typeof setTimeout>;
    let live = true;
    const read = async () => {
      reads++;
      if (!await readKept(code, () => live) && live && reads < 3) timer = setTimeout(read, 5000);
    };
    if (reads < 3) timer = setTimeout(read);
    return () => { live = false; clearTimeout(timer); };
  });

  // A language that could not be added, then kept through another page: nothing left to say.
  let missing: Lang | undefined;
  $effect(() => {
    const request = languageRequest();
    if (!request?.error) missing = undefined;
    else if (!kept(request.code)) missing = request.code;
    else if (missing === request.code && request.code !== wanted) forgetRequest();
  });

  // The pack of the language shown was brought to the version of Nova, by this page or another: read it.
  let former: Lang | undefined;
  $effect(() => {
    const code = getLang();
    const version = kept(code)?.version;
    if (version && version !== info!.build) former = code;
    else if (version && former === code) {
      former = undefined;
      void loadPack(code);
    }
  });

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
    const pack = kept(code);
    return !!pack && pack.version !== info!.build && !!state && state.status.kind !== 'charging'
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
    <button type="button" lang={wanted} aria-disabled={downloading()} onclick={() => pick(wanted)}>{languageName(wanted)}</button>
    <button type="button" lang="en" onclick={() => pick('en')}>{languageName('en')}</button>
    <LanguageStatus offer />
  </div>
{/if}

<style>
  div { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; margin-top: 8px; }
  button { min-height: var(--target); padding: 4px 16px; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); font: inherit; font-weight: 740; cursor: pointer; }
  button:first-child { background: var(--lime); color: var(--limeink); }
  button[aria-disabled='true'] { cursor: default; }
</style>
