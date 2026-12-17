<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerActions from './InstallerActions.svelte';
  import { t, getLang } from './lib/i18n.svelte';
  import { createSystem, installerError, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  type Network = { ssid: string; rssi_dbm: number; open: boolean };
  let { connection, now, resource, advance }: {
    connection: ReturnType<typeof createConnection>;
    now?: number;
    resource?: ReturnType<typeof createSystem>;
    advance?: (hostname: string) => void;
  } = $props();
  const system = untrack(() => resource ?? createSystem(connection));
  const number = $derived(new Intl.NumberFormat(getLang()));
  const disabled = $derived(!connection.health.installerActions || system.saving);
  const invalid = $derived(system.saveError?.details.field);
  let scanning = $state(false);
  let networks = $state.raw<Network[]>();
  let scanNotice = $state('');
  let password: HTMLInputElement;

  async function scan() {
    scanning = true;
    networks = undefined;
    scanNotice = '';
    try {
      const result = await connection.api.installer<{ networks: Network[] }>('POST', '/api/v1/installer/wifi-scan');
      networks = result.networks.slice().sort((a, b) => b.rssi_dbm - a.rssi_dbm);
    } catch (error) {
      const { code } = installerError(error);
      scanNotice = code === 'busy' || code === 'scan_failed' ? 'wifi.' + code :
        code === 'not_sent' ? 'auth.not_sent' : 'wifi.scan_failed';
    } finally {
      scanning = false;
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (disabled || system.reading || !system.stored || (advance && !system.value('wifi_ssid'))) return;
    const value = password.value;
    password.value = '';
    await system.save(value || undefined);
    if (system.saved && system.stored?.wifi_ssid) advance?.(system.stored.hostname);
  }

  function takeStored() {
    system.useStored('wifi_ssid');
    password.value = '';
  }
</script>

<div class="editor">
  <section>
    <h2>{t('wifi.networks')}</h2>
    <button type="button" disabled={disabled || scanning} onclick={scan}>
      {t(scanning ? 'wifi.scanning' : scanNotice ? 'wifi.scan_again' : 'wifi.scan')}
    </button>
    {#if scanNotice || networks?.length === 0}
      <p role="status">{t(scanNotice || 'wifi.empty')}</p>
    {/if}
    {#if networks?.length}
      <ul>
        {#each networks as network}
          <li><button class="network" type="button" disabled={disabled || !system.stored}
            onclick={() => {
              system.edit('wifi_ssid', network.ssid);
              password.value = '';
            }}>
            <strong>{network.ssid}</strong>
            <small>{t(network.open ? 'wifi.open' : 'wifi.secured')} · {t('status.dbm', { value: number.format(network.rssi_dbm) })}</small>
          </button></li>
        {/each}
      </ul>
    {/if}
  </section>
  <form method="post" onsubmit={submit}>
    <h2>{t('wifi.configuration')}</h2>
    <label for="wifi-ssid">{t('wifi.manual')}</label>
    <input required={!!advance} id="wifi-ssid" value={system.value('wifi_ssid') ?? ''} disabled={disabled || !system.stored}
      autocapitalize="none" spellcheck="false" aria-invalid={invalid === 'wifi_ssid'}
      aria-describedby={invalid === 'wifi_ssid' ? 'wifi-save-error' : undefined}
      oninput={event => system.edit('wifi_ssid', event.currentTarget.value)} />
    {#if system.changed('wifi_ssid')}
      <p role="status">{t('system.changed_on_unit', { value: system.stored?.wifi_ssid || t('charge.missing') })}</p>
      <button type="button" {disabled} onclick={takeStored}>{t('system.take_unit_value')}</button>
    {/if}
    <label for="wifi-password">{t('wifi.password')}</label>
    <input id="wifi-password" type="password" autocomplete="new-password" bind:this={password}
      disabled={disabled || !system.stored} aria-invalid={invalid === 'wifi_psk'}
      aria-describedby={invalid === 'wifi_psk' ? 'wifi-password-hint wifi-save-error' : 'wifi-password-hint'}
      oninput={() => system.edit('wifi_ssid', system.value('wifi_ssid') ?? '')} />
    <small id="wifi-password-hint">{t('wifi.keep_password')}</small>
    {#if system.readError}
      <p role="status">{t('system.read_failed')}</p>
    {/if}
    {#if system.saveError}
      <p id="wifi-save-error" role="status">{t(
        invalid === 'wifi_ssid' ? 'wifi.invalid_ssid' : invalid === 'wifi_psk' ? 'wifi.invalid_password' :
        installerWriteError(system.saveError)
      )}</p>
    {/if}
    <p role="status">{t(system.saved ? 'system.saved_restart' : 'system.applies_restart')}</p>
    <button class="primary" type="submit" disabled={disabled || system.reading || !system.stored || !!advance && !system.value('wifi_ssid')}>
      {t(system.saving ? 'auth.busy' : 'system.save')}
    </button>
  </form>
  {#if system.saved && now !== undefined}
    <section><InstallerActions {connection} {now} only="restart" /></section>
  {/if}
</div>

<style>
  .editor { display: grid; gap: 14px; }
  section, form { min-width: 0; padding: 14px 16px; background: var(--paper); border: 1px solid var(--line); border-radius: var(--radius); align-self: start; }
  form { display: grid; gap: 8px; }
  h2 { font-size: 1.15rem; margin: 0 0 8px; }
  p, small { color: var(--muted); margin: 0; }
  section p { margin-top: 8px; }
  ul { list-style: none; padding: 0; margin: 10px 0 0; }
  li + li { margin-top: 4px; }
  label { font-weight: 700; }
  input, button { box-sizing: border-box; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); min-height: var(--target); padding: 6px 12px; font: inherit; }
  input { width: 100%; font-size: 16px; }
  button { font-weight: 740; cursor: pointer; }
  .network { width: 100%; display: grid; text-align: start; overflow-wrap: anywhere; }
  .primary { background: var(--lime); color: var(--limeink); }
  button:disabled, input:disabled { background: var(--bg); color: var(--muted); cursor: default; }
  @media (min-width: 700px) { .editor { grid-template-columns: 1fr 1fr; } }
</style>
