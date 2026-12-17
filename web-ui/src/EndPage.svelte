<script lang="ts">
  import Address from './Address.svelte';
  import BrowserOffer from './BrowserOffer.svelte';
  import Installer from './Installer.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import { t } from './lib/i18n.svelte';
  import { isPortal, navigation } from './lib/portal';
  import type { createConnection } from './lib/connection.svelte';

  const FIRST_CHECK_MS = 3000;
  const CHECK_MS = 2000;
  /** An answer counts after a failed check (the unit went down) or this long after the restart. */
  const ANSWER_ANYWAY_MS = 20_000;
  const GIVE_UP_MS = 60_000;
  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const info = $derived(connection.info);
  const station = $derived(info?.network?.station);
  const hostname = $derived(info?.hostname);
  const local = $derived(hostname ? `http://${hostname}.local` : '');
  const stationUrl = $derived(station ? `http://${station.ipv4}/` : '');
  let asking = $state(false);
  // The address and name are kept at the restart: the station is gone from `info` while Nova reboots.
  let target = $state<{ url: string; local: string; ssid: string; hostname: string }>();
  let late = $state(false);

  function restarted() {
    if (station && hostname) target = { url: stationUrl, local, ssid: station.ssid, hostname };
  }

  // I12: navigate only after a request to that address was answered. `no-cors` gives an opaque answer for any HTTP
  // reply and rejects on a network error; a phone still on the access point just gets errors and timeouts.
  $effect(() => {
    if (!target) return;
    const { url } = target;
    let live = true;
    let failed = false;
    const since = Date.now();
    let timer: ReturnType<typeof setTimeout>;
    const check = async () => {
      const abort = new AbortController();
      const cut = setTimeout(() => abort.abort(), CHECK_MS - 500);
      try {
        await fetch(url, { mode: 'no-cors', cache: 'no-store', signal: abort.signal });
        // Before the unit went down, an answer may come from the unit that is still about to restart.
        if (failed || Date.now() - since >= ANSWER_ANYWAY_MS) {
          if (live) navigation.go(url);
          return;
        }
      } catch {
        failed = true;
      } finally {
        clearTimeout(cut);
      }
      if (live) timer = setTimeout(check, CHECK_MS);
    };
    timer = setTimeout(check, FIRST_CHECK_MS);
    const hint = setTimeout(() => { late = true; }, GIVE_UP_MS);
    return () => { live = false; clearTimeout(timer); clearTimeout(hint); };
  });
</script>

<section>
  <p>{t('setup.joined', { ssid: station?.ssid ?? '' })}</p>
  {#if station}
    <Address value={stationUrl} label={t('setup.address_station')} />
  {/if}
  {#if local}
    <Address value={local} label={t('setup.address_local')} />
  {/if}
  {#if isPortal()}
    <BrowserOffer {hostname} />
  {/if}
</section>
<section>
  {#if target}
    <p role="status">{t('installer.restarting')}</p>
    <p>{t('setup.following', { address: target.url })}</p>
    {#if late}
      <p role="status" data-warning>{t('setup.follow_late', { address: target.url, local: target.local, ssid: target.ssid, hostname: target.hostname })}</p>
    {/if}
  {:else if !asking}
    <p>{t('setup.new_address')}</p>
    <button class="primary" type="button" disabled={!station} onclick={() => { asking = true; }}>{t('setup.open_network')}</button>
  {:else if !connection.installer.unlocked}
    <p>{t('setup.pin_for_restart')}</p>
    <Installer {connection} {now} setup />
  {:else}
    <p data-warning>{t('setup.confirm_open', { address: stationUrl, local, ssid: station?.ssid ?? '' })}</p>
    <InstallerActions {connection} {now} only="restart" {restarted} />
  {/if}
</section>

<style>
  section { display: grid; gap: 12px; padding: clamp(16px, 3vw, 26px); background: var(--paper); border: 1px solid var(--line); border-radius: var(--radius); }
  section + section { margin-top: 12px; }
  p { margin: 0; color: var(--muted); overflow-wrap: anywhere; }
  [data-warning] { color: var(--ink); font-weight: 700; }
  button { justify-self: start; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); min-height: var(--target); padding: 6px 12px; font: inherit; font-weight: 740; cursor: pointer; }
  .primary { background: var(--lime); color: var(--limeink); }
  button:disabled { background: var(--bg); color: var(--muted); cursor: default; }
</style>
