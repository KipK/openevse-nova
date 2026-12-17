<script lang="ts">
  import { untrack } from 'svelte';
  import { t, getLang } from './lib/i18n.svelte';
  import { createJoin } from './lib/join.svelte';
  import { createSystem, installerError } from './lib/system.svelte';
  import { onAccessPoint } from './lib/portal';
  import type { createConnection } from './lib/connection.svelte';

  type Network = { ssid: string; rssi_dbm: number; open: boolean };
  let { connection, resource, advance }: {
    connection: ReturnType<typeof createConnection>;
    now?: number;
    resource?: ReturnType<typeof createSystem>;
    advance?: () => void;
  } = $props();
  const system = untrack(() => resource ?? createSystem(connection));
  const join = createJoin(untrack(() => connection));
  const number = $derived(new Intl.NumberFormat(getLang()));
  const info = $derived(connection.info);
  const station = $derived(info?.network?.station);
  const viaStation = $derived(!onAccessPoint(info));
  const stored = $derived(system.stored?.wifi_ssid ?? '');
  const disabled = $derived(!connection.health.installerActions || join.working);
  let typed = $state<string>();
  const ssid = $derived(typed ?? stored);
  const invalid = $derived(join.field);
  let scanning = $state(false);
  let networks = $state.raw<Network[]>();
  let scanNotice = $state('');
  let askPassword = $state(false);
  let guessedOpen = $state(false);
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

  /** R3: absent only for the stored network with an empty field, `""` for an open network, else what was typed. */
  function submit(event: SubmitEvent) {
    event.preventDefault();
    const name = ssid;
    if (disabled || !system.stored || !name) return;
    const secret = password.value;
    const scanned = networks?.find(network => network.ssid === name);
    if (!secret && name !== stored && scanned && !scanned.open) {
      askPassword = true;
      password.focus();
      return;
    }
    askPassword = false;
    guessedOpen = !secret && name !== stored && !scanned;
    password.value = '';
    join.start(name, secret || (name === stored ? undefined : ''));
  }

  const status = $derived.by(() => {
    if (askPassword) return t('wifi.password_needed');
    if (join.phase === 'busy') return t('wifi.join_busy');
    if (join.phase === 'connecting' && join.message) return t(join.message);
    if (join.phase === 'sending' || join.phase === 'connecting') return t('wifi.connecting');
    if (join.phase === 'joined' && !advance) return t('wifi.joined', { ssid: station?.ssid ?? '', address: station?.ipv4 ?? '' });
    return join.message ? t(join.message) : '';
  });

  // The setup goes on to the end page as soon as its own join succeeded.
  $effect(() => {
    if (join.phase === 'joined') untrack(() => advance?.());
  });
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
        {#each networks as network (network.ssid)}
          <li><button class="network" type="button" disabled={disabled || !system.stored}
            onclick={() => {
              typed = network.ssid;
              askPassword = false;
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
    <input required={!!advance} id="wifi-ssid" value={ssid} disabled={disabled || !system.stored}
      autocapitalize="none" spellcheck="false" aria-invalid={invalid === 'wifi_ssid'}
      aria-describedby={invalid === 'wifi_ssid' ? 'wifi-join-error' : undefined}
      oninput={event => { typed = event.currentTarget.value; }} />
    <label for="wifi-password">{t('wifi.password')}</label>
    <input id="wifi-password" type="password" autocomplete="new-password" bind:this={password}
      disabled={disabled || !system.stored} aria-invalid={invalid === 'wifi_psk' || askPassword}
      aria-describedby={invalid === 'wifi_psk' || askPassword ? 'wifi-password-hint wifi-join-error' : 'wifi-password-hint'} />
    <small id="wifi-password-hint">{t('wifi.keep_password')}</small>
    {#if system.readError}
      <p role="status">{t('system.read_failed')}</p>
    {/if}
    {#if viaStation && !join.working}
      <p>{t('wifi.leaves_network', { local: info?.hostname ? `http://${info.hostname}.local` : '' })}</p>
    {/if}
    <p id="wifi-join-error" role="status">{status}</p>
    {#if join.phase === 'failed' && guessedOpen}
      <p role="status">{t('wifi.join_open_hint')}</p>
    {/if}
    {#if join.gone}
      <p role="status">{t('wifi.gone', { ssid, local: info?.hostname ? `http://${info.hostname}.local` : '' })}</p>
    {/if}
    <button class="primary" type="submit" disabled={disabled || !system.stored || !ssid}>
      {t(join.working ? 'auth.busy' : join.phase === 'idle' || join.phase === 'joined' ? 'wifi.join' : 'setup.try_again')}
    </button>
  </form>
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
