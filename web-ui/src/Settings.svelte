<script module lang="ts">
  export const planned = ['home'] as const;
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import ChargeDialog from './ChargeDialog.svelte';
  import Console from './Console.svelte';
  import type { createConnection } from './lib/connection.svelte';
  import Icon from './Icon.svelte';
  import { installWay, promptInstall } from './lib/install.svelte';
  import { t, getLang, setLang, formatNumber } from './lib/i18n.svelte';
  import type { Lang, ThemeChoice } from './lib/prefs';
  import { getTheme, setTheme } from './lib/theme';

  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  let dialog: HTMLDialogElement;
  let consoleOpen = $state(false);
  let themeSelect: HTMLSelectElement;
  let apple = $state<ReturnType<typeof ChargeDialog>>();
  const install = $derived(installWay());

  function installPage(button: HTMLElement) {
    if (install === 'apple') return apple?.show(button);
    // The button goes with the offer: keep the focus on the page.
    themeSelect.focus();
    promptInstall();
  }

  function syncConsole() {
    consoleOpen = !!history.state?.novaConsole;
    if (consoleOpen && !dialog.open) dialog.showModal();
    else if (!consoleOpen && dialog.open) dialog.close();
  }

  onMount(syncConsole);

  function openConsole() {
    history.pushState({ novaConsole: true }, '');
    syncConsole();
  }
  const partitions = ['nvs', 'otadata', 'app', 'other'] as const;

  const themes = ['auto', 'light', 'dark'] as const;
  const languages = ['en', 'fr'] as const;
  let theme = $state(getTheme());
</script>

<svelte:window onpopstate={syncConsole} />

<a class="status" href="#status"><Icon name="status" />{t('nav.status')}<Icon name="next" /></a>
<div class="groups">
  <section>
    <h2>{t('nav.preferences')}</h2>
    <div>
      <label>{t('nav.language')}
        <select value={getLang()} onchange={event => setLang(event.currentTarget.value as Lang)}>
          {#each languages as code (code)}
            <option value={code} lang={code}>{t('nav.' + code)}</option>
          {/each}
        </select>
      </label>
      <label>{t('nav.theme')}
        <select bind:this={themeSelect} value={theme} onchange={event => { theme = event.currentTarget.value as ThemeChoice; setTheme(theme); }}>
          {#each themes as choice (choice)}
            <option value={choice}>{t('nav.' + choice)}</option>
          {/each}
        </select>
      </label>
      {#if install}
        <button class="install" type="button" aria-haspopup={install === 'apple' ? 'dialog' : undefined}
          onclick={event => installPage(event.currentTarget)}>{t('install.button')}</button>
      {/if}
    </div>
    <a class="installer" href="#schedule"><Icon name="schedule" />{t('nav.schedule')}<Icon name="next" /></a>
    <a class="installer" href="#wifi"><Icon name="network" />{t('nav.wifi')}<Icon name="next" /></a>
    <a class="installer" href="#installer"><Icon name="lock" />{t('nav.installer')}<Icon name="next" /></a>
    <a class="installer" href="#mqtt"><Icon name="mqtt" />{t('nav.mqtt')}<Icon name="next" /></a>
    <a class="installer" href="#measurements"><Icon name="measurements" />{t('nav.measurements')}<Icon name="next" /></a>
    <a class="installer" href="#vehicle"><Icon name="vehicle" />{t('nav.vehicle')}<Icon name="next" /></a>
    <a class="installer" href="#shedding"><Icon name="shedding" />{t('nav.shedding')}<Icon name="next" /></a>
    <a class="installer" href="#solar"><Icon name="solar" />{t('nav.solar')}<Icon name="next" /></a>
  </section>
  <section>
    <h2>{t('nav.later')}</h2>
    <div>
      {#each planned as item (item)}
        <a href={'#' + item}><Icon name={item} />{t('nav.' + item)}<Icon name="next" /></a>
      {/each}
    </div>
  </section>
</div>

{#if install === 'apple'}
  <ChargeDialog bind:this={apple} title={t('install.button')} id="install-title"><p>{t('install.apple')}</p></ChargeDialog>
{/if}

<details>
  <summary>{t('nav.developer')}</summary>
  <dl>
    <dt>{t('status.build')}</dt><dd>{connection.info?.build ?? t('charge.missing')}</dd>
    <dt>{t('developer.erases')}</dt>
    <dd>
      {#if connection.info?.flash_erases}
        {#each partitions as partition (partition)}
          <span>{t('developer.' + (partition === 'other' ? 'other_sectors' : partition))} {formatNumber(connection.info.flash_erases[partition])}</span>
        {/each}
      {:else}
        {t('charge.missing')}
      {/if}
    </dd>
  </dl>
  <button type="button" aria-haspopup="dialog" onclick={openConsole}>{t('developer.open')}</button>
</details>

<dialog bind:this={dialog} aria-labelledby="console-title" oncancel={event => { event.preventDefault(); history.back(); }}>
  <header>
    <strong id="console-title">{t('developer.console')}</strong>
    <button type="button" onclick={() => history.back()}>{t('charge.close')}</button>
  </header>
  {#if consoleOpen}
    <Console consoleStream={connection} unlocked={connection.installer.unlocked} />
  {/if}
</dialog>

<style>
  button { font: inherit; font-weight: 650; color: var(--ink); background: var(--paper); border: 1px solid var(--linestrong); border-radius: var(--radius); min-height: var(--target); padding: 0 16px; cursor: pointer; }
  details button { margin: 16px; }
  .install { margin: 8px 16px; }
  dialog { box-sizing: border-box; width: 100%; height: 100dvh; max-width: none; max-height: none; margin: 0; border: 0; padding: 0; background: var(--bg); color: var(--ink); }
  dialog[open] { display: flex; flex-direction: column; }
  header { display: flex; align-items: center; justify-content: space-between; padding: 8px 16px; background: var(--paper); border-bottom: 1px solid var(--line); }
  strong { font-size: 1.2rem; }
  .groups { display: grid; gap: 20px; margin-top: 20px; }
  h2 { font-size: .79rem; letter-spacing: .08em; text-transform: uppercase; margin: 0 0 8px; color: var(--muted); }
  .installer { margin-top: 16px; }
  details { margin-top: 20px; }
  summary { cursor: pointer; font-weight: 650; padding: 14px 16px; }
  dl { display: grid; grid-template-columns: fit-content(40%) minmax(0, 1fr); gap: 8px 16px; margin: 0; padding: 0 16px; }
  dt { color: var(--muted); }
  dd { margin: 0; overflow-wrap: anywhere; }
  dd span { display: inline-block; margin-inline-end: 10px; }
  details, .installer, section div { border: 1px solid var(--line); background: var(--paper); border-radius: var(--radius); }
  a, label { display: flex; padding: 3px 16px; align-items: center; gap: 12px; min-height: 46px; font-weight: 650; }
  a { text-decoration: none; color: inherit; }
  a :global(svg:last-child) { margin-left: auto; }
  a + a, label + label { border-top: 1px solid var(--line); }
  a:hover { text-decoration: underline; text-underline-offset: .2em; }
  select { font: inherit; color: var(--ink); background: var(--paper); text-align: right; min-height: var(--target); margin-left: auto; border: 0; font-weight: 500; }
  .status { background: var(--lime); color: var(--limeink); border-radius: var(--radius); min-height: 62px; font-weight: 800; font-size: 1.18rem; letter-spacing: -.025em; }
  .status :global(svg:first-child) { width: 30px; height: 30px; }
  @media (min-width: 700px) {
    .groups { grid-template-columns: repeat(2, 1fr); margin-top: 28px; }
    a, label { min-height: 53px; padding-inline: 20px; }
    .status { min-height: 84px; font-size: 1.5rem; }
  }
</style>
