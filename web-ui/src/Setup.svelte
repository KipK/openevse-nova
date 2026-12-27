<script module lang="ts">
  export type SetupStep = 'welcome' | 'claim' | 'login' | 'ap' | 'limits' | 'check' | 'wifi' | 'finish' | 'portal';
</script>

<script lang="ts">
  import Address from './Address.svelte';
  import BrowserOffer from './BrowserOffer.svelte';
  import EndPage from './EndPage.svelte';
  import Installer from './Installer.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import InstallerLimits from './InstallerLimits.svelte';
  import WifiEditor from './WifiEditor.svelte';
  import { t } from './lib/i18n.svelte';
  import { AP_ADDRESS } from './lib/portal';
  import type { createConnection } from './lib/connection.svelte';
  import type { createSystem } from './lib/system.svelte';

  let { connection, now, step, system, start, apDone, limitsDone, wifiDone, wifiSkip, portalDone, portal = false }: {
    connection: ReturnType<typeof createConnection>;
    now: number;
    step: SetupStep;
    system: ReturnType<typeof createSystem>;
    start: () => void;
    apDone: () => void;
    limitsDone: () => void;
    wifiDone: () => void;
    wifiSkip: () => void;
    portalDone: () => void;
    /** This page is the captive-portal window (the only place "Open in browser" makes sense). */
    portal?: boolean;
  } = $props();
  const ap = $derived(connection.info?.network?.access_point?.ssid ?? connection.info?.hostname);
  const hostname = $derived(connection.info?.hostname);
  const local = $derived(hostname ? `http://${hostname}.local` : '');
  const apUrl = 'http://' + AP_ADDRESS;

  function focusHeading(heading: HTMLElement) {
    heading.focus({ preventScroll: true });
    window.scrollTo(0, 0);
  }
</script>

<div class="setup">
  {#key step}
    <h1 tabindex="-1" {@attach focusHeading}>{t('setup.' + step)}</h1>
  {/key}
  {#if step === 'portal'}
    <section>
      <p>{t('setup.portal_intro')}</p>
      <BrowserOffer {hostname} />
      <button type="button" onclick={portalDone}>{t('setup.continue_here')}</button>
      <small>{t('setup.portal_continue_note', { address: local || apUrl })}</small>
      <Address value={apUrl} label={t('setup.address_ap')} />
      {#if local}<Address value={local} label={t('setup.address_local')} />{/if}
    </section>
  {:else if step === 'welcome'}
    <section>
      <p>{t('setup.welcome_intro')}</p>
      {#if ap}<p>{t('setup.ap_name')} <strong>{ap}</strong></p>{/if}
      <button class="primary" type="button" disabled={!connection.health.installerActions || !ap} onclick={start}>{t('setup.start')}</button>
    </section>
  {:else if step === 'claim' || step === 'login'}
    {#if connection.installer.possibleTakeover}
      <section class="takeover" role="alert">
        <strong>{t('setup.takeover')}</strong>
        <p>{t('setup.usb_erase')}</p>
      </section>
    {/if}
    <Installer {connection} {now} setup claim={step === 'claim'} />
  {:else if step === 'ap'}
    <section><InstallerActions {connection} {now} actions={['ap-password']} advance={apDone} /></section>
  {:else if step === 'limits'}
    <section><InstallerLimits {connection} advance={limitsDone} /></section>
  {:else if step === 'check'}
    <section>
      <p role="status">{t(system.readError ? 'system.read_failed' : 'app.loading')}</p>
      {#if system.readError}
        <button type="button" disabled={!connection.health.installerActions || system.reading} onclick={system.reread}>{t('setup.try_again')}</button>
      {/if}
    </section>
  {:else if step === 'wifi'}
    <WifiEditor {connection} resource={system} advance={wifiDone} />
    <button type="button" onclick={wifiSkip}>{t('setup.skip')}</button>
  {:else}
    <EndPage {connection} {now} {portal} />
  {/if}
</div>

<style>
  .setup { max-width: 760px; margin-inline: auto; }
  h1 { font-size: clamp(1.7rem, 3.1vw, 2.7rem); line-height: 1.1; letter-spacing: -.06em; margin: 0 0 16px; }
  section { display: grid; gap: 12px; padding: clamp(16px, 3vw, 26px); background: var(--paper); border: 1px solid var(--line); border-radius: var(--radius); }
  small { color: var(--muted); }
  p { margin: 0; color: var(--muted); overflow-wrap: anywhere; }
  .takeover { margin-bottom: 12px; background: var(--amber); color: var(--amberink); }
  .takeover p { color: inherit; }
  button { justify-self: start; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); min-height: var(--target); padding: 6px 12px; font: inherit; font-weight: 740; cursor: pointer; }
  .setup > button { margin-top: 12px; }
  .primary { background: var(--lime); color: var(--limeink); }
  button:disabled { background: var(--bg); color: var(--muted); cursor: default; }
</style>
