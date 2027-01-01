<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Charge from './Charge.svelte';
  import ChargeWarnings from './ChargeWarnings.svelte';
  import Settings from './Settings.svelte';
  import Access from './Access.svelte';
  import Badges from './Badges.svelte';
  import ControllerRows from './ControllerRows.svelte';
  import Electrical from './Electrical.svelte';
  import Firmware from './Firmware.svelte';
  import Gate from './Gate.svelte';
  import History from './History.svelte';
  import LanguageOffer from './LanguageOffer.svelte';
  import Light from './Light.svelte';
  import InstallerEnergy from './InstallerEnergy.svelte';
  import Network from './Network.svelte';
  import NetworkStatus from './NetworkStatus.svelte';
  import Setup, { type SetupStep } from './Setup.svelte';
  import { AP_ADDRESS, clearPortalQuery, isPortal, onAccessPoint as isAccessPoint } from './lib/portal';
  import { createSystem } from './lib/system.svelte';
  import Status from './Status.svelte';
  import FirmwareStatus from './FirmwareStatus.svelte';
  import MqttEditor from './MqttEditor.svelte';
  import Measurements from './Measurements.svelte';
  import VehicleEditor from './VehicleEditor.svelte';
  import SheddingEditor from './SheddingEditor.svelte';
  import SolarEditor from './SolarEditor.svelte';
  import Schedule from './Schedule.svelte';
  import { setBuild } from './Help.svelte';
  import Icon from './Icon.svelte';
  import Reload from './Reload.svelte';
  import { createConnection } from './lib/connection.svelte';
  import { createCommandRunner } from './lib/commands.svelte';
  import { t, formatTime } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import { settingsPages, type SettingsPage } from './lib/pages';

  const tabs = ['charge', 'history', 'settings'] as const;
  const sections: readonly string[] = ['status', ...settingsPages];
  const pages = [...tabs, ...sections];
  // Addresses of earlier versions.
  const moved = new Map([['wifi', 'network'], ['update', 'firmware'], ['installer', 'settings']]);

  // Fragments allow Back and Forward without loading an asset or reopening the stream.
  function route() {
    let id = location.hash.slice(1);
    const to = moved.get(id);
    // Replaced: Back does not return to the old address.
    if (to) history.replaceState(history.state, '', '#' + (id = to));
    return pages.includes(id) ? id : 'charge';
  }

  let page = $state(route());
  const nested = $derived(sections.includes(page));
  let charge = $state<ReturnType<typeof Charge>>();
  let heading = $state<HTMLHeadingElement>();
  let now = $state(Date.now());
  const browserSymbol = '⊘';

  function lock() {
    void access.lock();
    // The button is gone with the session.
    heading?.focus({ preventScroll: true });
  }

  async function navigate() {
    page = route();
    await tick();
    heading?.focus({ preventScroll: true });
    window.scrollTo(0, 0);
  }

  // The captive window is read once: the escape marker makes a page the real browser, and the query is dropped.
  const inPortal = isPortal();
  if (!inPortal) clearPortalQuery();
  // The stream may not deliver `info` in the captive window (L3-1): read it over HTTP on the access point.
  const connection = createConnection({ loadInfo: inPortal || location.hostname === AP_ADDRESS });
  const runner = createCommandRunner(connection);
  setBuild(() => connection.info?.build);
  const health = $derived(connection.health);
  const access = connection.installer;
  // The stored SSID is private. On the AP, offer login before deciding whether setup is incomplete.
  const onAccessPoint = $derived(isAccessPoint(connection.info));
  // After a join through the access point the end page needs no login (the access point stays up for a while).
  const joinedOnAccessPoint = $derived(onAccessPoint && connection.info?.network?.join?.state === 'joined' && !!connection.info.network.station);
  const commissioned = $derived(connection.latest?.installer?.commissioned);
  let started = $state(false);
  let resume = $state(false);
  let apDone = $state(false);
  let limitsOpened = $state(false);
  let limitsDone = $state(false);
  let wifiOpened = $state(false);
  // A charger can stay on its own access point: without this, the Wi-Fi step would hold the page, reloads included.
  let wifiSkipped = $state(false);
  let ended = $state(false);
  let portalOpen = $state(inPortal);
  const system = createSystem(connection, () => !ended && (limitsDone || commissioned === true) &&
    (onAccessPoint || resume || started || limitsOpened || wifiOpened));
  const setupStep = $derived.by<SetupStep | undefined>(() => {
    if (portalOpen) return 'portal';
    if (access.status === 'unclaimed') return started ? 'claim' : 'welcome';
    if (access.status === 'claimed' && started && access.busy === 'claim') return 'claim';
    if (access.status !== 'claimed') return;
    if (ended || joinedOnAccessPoint) return 'finish';
    const needsWifi = !wifiSkipped && (wifiOpened || system.stored?.wifi_ssid === '');
    if (!access.unlocked) {
      if (commissioned === false || resume || needsWifi || access.possibleTakeover) return 'login';
      return;
    }
    if (access.claimedHere && !apDone) return 'ap';
    if (!limitsDone && (commissioned === false || limitsOpened)) return 'limits';
    if (needsWifi) return 'wifi';
    if ((resume || limitsDone || started) && !system.stored) return 'check';
  });
  const offerResume = $derived(!setupStep && onAccessPoint && access.status === 'claimed' && !access.unlocked);

  // Let an open form report the result of a write even if a snapshot or read confirms the new value first.
  $effect(() => {
    if (setupStep === 'limits') limitsOpened = true;
    if (setupStep === 'wifi') wifiOpened = true;
    if (resume && system.stored?.wifi_ssid && !wifiOpened) resume = false;
  });

  onMount(() => {
    const timer = setInterval(() => { now = Date.now(); }, 1000);
    connection.start();
    return () => {
      clearInterval(timer);
      runner.teardown();
      connection.teardown();
    };
  });
</script>

<svelte:window onhashchange={navigate} />

{#snippet brand()}
  <strong class="brand"><span aria-hidden="true">{t('app.mark')}</span>{t('app.name')}</strong>
{/snippet}

{#if !setupStep}
  <nav aria-label={t('nav.main')}>
    {@render brand()}
    {#each tabs as tab (tab)}
      <a href={'#' + tab} aria-current={(nested ? 'settings' : page) === tab ? 'page' : undefined}>
        <span><Icon name={tab} /></span>{t(tab === 'charge' ? 'charge.title' : 'nav.' + tab)}
      </a>
    {/each}
  </nav>
{/if}
<main class:provisioning={!!setupStep}>
  <header>
    {@render brand()}
    {#if access.unlocked && !setupStep && !connection.firmware.active}
      <button class="lock" type="button" title={t('auth.lock')} aria-label={t('auth.lock')} disabled={!!access.busy || access.factoryResetBusy} onclick={lock}><Icon name="unlocked" /></button>
    {/if}
    <span class="connection" class:online={health.layer !== 'browser'}>{t(health.layer === 'browser' ? 'charge.local' : 'charge.online')}</span>
  </header>
  <LanguageOffer {connection} />
  <!-- The Firmware page closes the stream for its own update: no alarm about old figures there. -->
  {#if health.layer === 'browser' && (health.banner || health.greyedAsOfMs !== null && !(page === 'firmware' && connection.firmware.active))}
    <div class="browser-strip" aria-live="polite">
      <strong><span class="browser-symbol" aria-hidden="true">{browserSymbol}</span>{t(health.banner?.key ?? 'charge.status.waiting')}</strong>
      {#if health.greyedAsOfMs !== null}
        <small>{t('charge.as_of', { time: formatTime(health.greyedAsOfMs) })}</small>
      {/if}
      {#if connection.retryAtMs !== null}
        <small aria-live="off">{t('charge.retry_in', { duration: formatDuration(Math.ceil((connection.retryAtMs - now) / 1000)) })}</small>
      {/if}
      {#if health.banner}<Reload />{/if}
    </div>
  {/if}

  {#if setupStep}
    <Setup {connection} {now} step={setupStep} {system}
      start={() => { started = true; }} apDone={() => { apDone = true; }}
      limitsDone={() => { limitsDone = true; }} wifiDone={() => { ended = true; }} wifiSkip={() => { wifiSkipped = true; resume = false; }} portalDone={() => { portalOpen = false; clearPortalQuery(); }} portal={inPortal} />
  {:else}
    {#if offerResume}
      <button class="resume" type="button" onclick={() => { resume = true; wifiSkipped = false; }}>{t('setup.login')}</button>
    {/if}
    <div class="title">
      {#if nested}
        <a href="#settings" aria-label={t('nav.settings')}><Icon name="back" /></a>
      {/if}
      <h1 tabindex="-1" bind:this={heading}>{t(page === 'charge' ? 'charge.title' : 'nav.' + page)}</h1>
      {#if page === 'charge'}
        <button class="panel-trigger" type="button" aria-haspopup="dialog" onclick={event => charge?.showDetails(event.currentTarget)}>{t('charge.details')}</button>
        <ChargeWarnings {connection} {now} />
      {/if}
    </div>
    {#if page === 'charge'}
      <Charge {connection} {runner} {now} bind:this={charge} />
    {:else if page === 'settings'}
      <Settings {connection} />
    {:else if (settingsPages as readonly string[]).includes(page)}
      {#if page === 'network'}
        <NetworkStatus {connection} />
      {:else if page === 'firmware'}
        <FirmwareStatus {connection} {now} />
      {/if}
      {#key page}
        <Gate {connection} {now} page={page as SettingsPage}>
          {#if page === 'schedule'}
            <Schedule {connection} />
          {:else if page === 'solar'}
            <SolarEditor {connection} />
          {:else if page === 'shedding'}
            <SheddingEditor {connection} {now} />
          {:else if page === 'vehicle'}
            <VehicleEditor {connection} {now} />
          {:else if page === 'network'}
            <Network {connection} {now} />
          {:else if page === 'mqtt'}
            <MqttEditor {connection} {now} />
          {:else if page === 'measurements'}
            <Measurements {connection} {now} />
          {:else if page === 'electrical'}
            <Electrical {connection} {now} />
          {:else if page === 'safety'}
            <ControllerRows {connection} rows={['gfi_self_test', 'diode', 'vent', 'ground', 'stuck_relay', 'temperature',
              'over_current', 'boot_lock', 'fault_counters']} />
          {:else if page === 'energy'}
            <InstallerEnergy {connection} />
            <ControllerRows {connection} part="/calibration" rows={['current_calibration']} />
          {:else if page === 'display'}
            <Light {connection} />
          {:else if page === 'firmware'}
            <Firmware {connection} {now} />
          {:else}
            <Badges {connection} />
            <Access {connection} {now} />
          {/if}
        </Gate>
      {/key}
    {:else if page === 'history'}
      <History {connection} />
    {:else}
      <Status {connection} {now} />
    {/if}
  {/if}
</main>

<style>
  /* The page behind an open window stays where it is. */
  :global(html:has(dialog[open])) { overflow: hidden; }
  :global(html) { scroll-padding-bottom: calc(66px + env(safe-area-inset-bottom)); }
  nav, header, .title, a, .brand { display: flex; align-items: center; }
  nav {
    position: fixed; inset: auto 0 0; z-index: 2; background: var(--paper); border-top: 1px solid var(--line);
    padding-bottom: env(safe-area-inset-bottom);
  }
  .brand { gap: 8px; font-size: 1rem; letter-spacing: -.04em; font-weight: 850; }
  .brand span { display: grid; place-items: center; flex: none; width: 30px; height: 30px; border-radius: 7px; background: var(--lime); color: var(--limeink); font-size: 1.25rem; }
  nav .brand { display: none; }
  header .brand { margin-right: auto; }
  a { text-decoration: none; color: var(--muted); justify-content: center; font-weight: 700; }
  nav a { flex: 1; flex-direction: column; font-size: .79rem; gap: 3px; min-height: 60px; }
  nav a:focus-visible { outline-offset: -3px; }
  nav a:hover, a[aria-current] { color: var(--ink); }
  nav a span { display: grid; place-items: center; width: 50px; height: 26px; border-radius: 20px; }
  a[aria-current] span { background: var(--lime); color: var(--limeink); }
  main {
    box-sizing: border-box; max-width: 1200px; margin-inline: auto; padding: 12px clamp(14px, 3.5vw, 42px) calc(74px + env(safe-area-inset-bottom));
  }
  .provisioning { padding-bottom: 18px; }
  .provisioning header { margin-bottom: 18px; }
  .resume { border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--lime); color: var(--limeink); min-height: var(--target); padding: 6px 12px; margin: 8px 0; font: inherit; font-weight: 740; cursor: pointer; }
  header { justify-content: space-between; border-bottom: 1px solid var(--line); padding-bottom: 10px; }
  .lock { display: grid; place-items: center; flex: none; width: var(--target); height: var(--target); margin: -7px -7px -7px -9px; padding: 0; border: 0; background: transparent; color: var(--ink); cursor: pointer; }
  .connection { font-size: .73rem; font-weight: 750; letter-spacing: .075em; text-transform: uppercase; color: var(--muted); }
  .online { color: var(--greenink); background: var(--green); padding: 3px 8px; border-radius: var(--radius); }
  .online::before { content: ''; display: inline-block; width: .43em; height: .43em; margin-inline-end: .48em; border-radius: 50%; background: currentColor; vertical-align: .13em; }
  .browser-strip { display: flex; align-items: baseline; flex-wrap: wrap; gap: 2px 9px; margin-top: 8px; padding: 7px 12px; font-size: .88rem; border-radius: var(--radius); background: var(--red); color: var(--redink); }
  .browser-strip small { margin-inline-start: auto; white-space: nowrap; }
  .browser-symbol { margin-inline-end: .38em; }
  .title { gap: 8px; margin-block: 6px; min-height: var(--target); }
  h1 { margin: 0; font-size: clamp(1.7rem, 3.1vw, 2.7rem); line-height: 1; letter-spacing: -.06em; outline: none; }
  .title a { border-radius: var(--radius); width: var(--target); height: var(--target); background: var(--paper); border: 1px solid var(--line); color: var(--ink); box-sizing: border-box; }
  .panel-trigger { margin-left: auto; min-height: var(--target); min-width: var(--target); font: inherit; background: transparent; border: 0; padding: 0 4px; color: var(--muted); font-weight: 750; text-transform: uppercase; letter-spacing: .06em; font-size: .75rem; cursor: pointer; }
  .panel-trigger:hover { text-decoration: underline; }
  @media (max-width: 699px) and (max-height: 829px) {
    main { padding-block: 6px calc(66px + env(safe-area-inset-bottom)); }
    header { padding-bottom: 5px; }
    .title { margin-block: 2px; }
  }
  @media (min-width: 900px) {
    :global(html) { scroll-padding-bottom: 0; }
    :global(body) { --sidebar: clamp(184px, 17vw, 212px); }
    :global(body:has(> #app > nav)) { padding-left: var(--sidebar); }
    .provisioning header { position: static; border-bottom: 1px solid var(--line); padding-bottom: 10px; }
    .provisioning header .brand { display: flex; }
    nav { inset: 0 auto 0 0; box-sizing: border-box; width: var(--sidebar); flex-direction: column; padding: 34px 15px; border: 0; border-right: 1px solid var(--line); gap: 6px; align-items: stretch; }
    nav .brand { display: flex; margin: 0 6px 30px; font-size: 1.08rem; }
    nav a { flex: none; flex-direction: row; justify-content: flex-start; font-size: .96rem; min-height: 50px; padding-inline: 14px; gap: 12px; border-radius: var(--radius); }
    nav a span { width: auto; }
    nav a[aria-current] { color: var(--limeink); background: var(--lime); }
    main { position: relative; padding: 30px clamp(16px, 3vw, 38px) 18px; }
    header { position: absolute; top: 41px; right: clamp(16px, 3vw, 38px); border: 0; padding: 0; }
    header .brand { display: none; }
    .title { margin: 0 196px 20px 0; gap: 14px; }
    .panel-trigger { margin: 0; }
    .browser-strip { margin: 0 196px 10px 0; }
  }
</style>
