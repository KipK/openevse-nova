<script lang="ts">
  import Installer from './Installer.svelte';
  import WifiEditor from './WifiEditor.svelte';
  import { t, getLang } from './lib/i18n.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const info = $derived(connection.info);
  const station = $derived(info?.network?.station);
  const ap = $derived(info?.network?.access_point);
  const offline = $derived(connection.health.layer === 'browser');
  const inactive = $derived(info ? t('status.inactive') : t('charge.missing'));
  const number = $derived(new Intl.NumberFormat(getLang()));
</script>

<dl class:old={offline}>
  <div><dt>{t('status.ssid')}</dt><dd>{station?.ssid ?? inactive}</dd></div>
  {#if station}
    <div><dt>{t('status.ip')}</dt><dd>{station.ipv4}</dd></div>
    <div><dt>{t('status.signal')}</dt><dd>{t('status.dbm', { value: number.format(station.rssi_dbm) })}</dd></div>
  {/if}
  <div><dt>{t('status.ap')}</dt><dd>{ap?.ssid ?? inactive}</dd></div>
  {#if ap}
    <div><dt>{t('status.clients')}</dt><dd>{number.format(ap.clients)}</dd></div>
  {/if}
</dl>

{#if connection.installer.unlocked}
  <WifiEditor {connection} {now} />
{:else}
  <Installer {connection} {now} />
{/if}

<style>
  dl { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(150px, 100%), 1fr)); gap: 12px; margin: 0 0 14px; padding: 14px 16px; border: 1px solid var(--line); background: var(--paper); border-radius: var(--radius); }
  dt, .old { color: var(--muted); }
  dt { font-size: .85rem; }
  dd { margin: 0; font-weight: 720; overflow-wrap: anywhere; }
</style>
