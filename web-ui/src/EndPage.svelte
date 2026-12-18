<script lang="ts">
  import Address from './Address.svelte';
  import BrowserOffer from './BrowserOffer.svelte';
  import Installer from './Installer.svelte';
  import { t } from './lib/i18n.svelte';
  import { navigation } from './lib/portal';
  import { installerError, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  const FIRST_CHECK_MS = 3000;
  const CHECK_MS = 2000;
  /** An answer counts after a failed check (the unit went down) or this long after the restart. */
  const ANSWER_ANYWAY_MS = 20_000;
  const GIVE_UP_MS = 60_000;
  let { connection, now, portal = false }: { connection: ReturnType<typeof createConnection>; now: number; portal?: boolean } = $props();
  const info = $derived(connection.info);
  const station = $derived(info?.network?.station);
  const hostname = $derived(info?.hostname);
  const local = $derived(hostname ? `http://${hostname}.local` : '');
  const stationUrl = $derived(station ? `http://${station.ipv4}/` : '');
  let asking = $state(false);
  let busy = $state(false);
  let failure = $state<string>();
  // The address and name are kept at the restart: the station is gone from `info` while Nova reboots.
  let target = $state<{ url: string; local: string; ssid: string; hostname: string }>();
  let late = $state(false);

  // The Wi-Fi change is already live (D6): this only restarts Nova to switch off its setup access point.
  async function finish() {
    if (busy || !station || !hostname) return;
    const goal = { url: stationUrl, local, ssid: station.ssid, hostname };
    busy = true;
    failure = undefined;
    try {
      await connection.api.installer('POST', '/api/v1/installer/restart');
      // The address and name are kept: the station is gone from `info` while Nova reboots.
      target = goal;
    } catch (reason) {
      asking = false;
      failure = installerWriteError(installerError(reason));
    } finally {
      busy = false;
    }
  }

  // Asked for the PIN first: the restart follows the unlock.
  $effect(() => {
    if (asking && connection.installer.unlocked && !target && !busy) void finish();
  });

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
  {#if portal}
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
  {:else if !asking || connection.installer.unlocked}
    <p>{t('setup.finish_explain')}</p>
    {#if failure}<p role="status">{t(failure)}</p>{/if}
    <button class="primary" type="button" disabled={!station || !hostname || busy || !connection.health.installerActions}
      onclick={() => { if (connection.installer.unlocked) void finish(); else asking = true; }}>{t(busy ? 'auth.busy' : 'setup.finish_action')}</button>
  {:else}
    <p>{t('setup.pin_for_restart')}</p>
    <Installer {connection} {now} setup />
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
