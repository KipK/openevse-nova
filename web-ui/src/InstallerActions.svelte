<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerForm from './InstallerForm.svelte';
  import { t } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import { installerError, installerWriteError, uncertain } from './lib/system.svelte';
  import type { ApiError } from './lib/api';
  import type { createConnection } from './lib/connection.svelte';

  type Action = 'ap-password' | 'restart' | 'factory-reset';
  // `advance`: the access point step of the setup, which can be skipped.
  let { connection, now, actions, advance }: {
    connection: ReturnType<typeof createConnection>;
    now: number;
    actions: Action[];
    advance?: () => void;
  } = $props();
  const phrase = 'factory-reset';
  // Alone, the password change asks no first click.
  let action = $state<Action | undefined>(untrack(() => actions.length === 1 && actions[0] === 'ap-password' ? actions[0] : undefined));
  let error = $state<ApiError>();
  let notice = $state('');
  let busy = $state(false);
  let stopUntilReconnect = $state<number>();
  let blockedUntil = $state(0);
  let hasSecret = $state(false);
  let confirmation = $state('');
  let secret = $state<HTMLInputElement>();
  const remaining = $derived(Math.max(0, Math.ceil((blockedUntil - Math.max(now, Date.now())) / 1000)));
  const disabled = $derived(!connection.health.installerActions || busy || stopUntilReconnect === connection.streamGeneration);
  const open = $derived(connection.info?.open_pages?.includes('firmware') ?? false);
  const resetBlocked = $derived(action === 'factory-reset' && (!!remaining || connection.installer.resetReadRequired || connection.installer.factoryResetBusy));
  let checkingReset = $state(false);
  const invalid = $derived(error?.code === 'invalid_field' && error.details.field === 'ap_psk');

  async function checkResetState() {
    if (!connection.installer.resetReadRequired) return;
    checkingReset = true;
    try {
      await connection.installer.checkResetState();
    } catch {
      // Keep the interlock. Opening the confirmation again attempts another read.
    } finally {
      checkingReset = false;
    }
  }

  function choose(next?: Action) {
    action = next;
    confirmation = '';
    hasSecret = false;
    error = undefined;
    notice = '';
    if (next === 'factory-reset') void checkResetState();
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!action || disabled || (action === 'factory-reset' && (resetBlocked || confirmInvalid())) ||
        (action !== 'restart' && !secret?.value)) return;
    const selected = action;
    const value = secret?.value ?? '';
    if (secret) secret.value = '';
    hasSecret = false;
    const generation = connection.streamGeneration;
    busy = true;
    error = undefined;
    try {
      if (selected === 'factory-reset') await factoryReset(value);
      else if (selected === 'ap-password') await connection.api.installer('PUT', '/api/v1/installer/ap-password', { ap_psk: value });
      else await connection.api.installer('POST', '/api/v1/installer/restart');
      choose();
      if (selected === 'ap-password') {
        notice = 'system.saved_restart';
        advance?.();
      }
      else {
        stopUntilReconnect = generation;
        notice = 'installer.restarting';
      }
    } catch (reason) {
      error = installerError(reason);
      if (selected === 'factory-reset') await checkResetState();
      if (selected === 'factory-reset' && error.status === 429 && typeof error.details.retry_after_s === 'number') {
        blockedUntil = Date.now() + error.details.retry_after_s * 1000;
      }
    } finally {
      busy = false;
    }
  }

  async function factoryReset(password: string) {
    const installer = connection.installer;
    const created = !installer.unlocked;
    // On an open Firmware page the one password field also logs in: the tab may keep a session that ended.
    if (created || open) await installer.login(password);
    try {
      await installer.factoryReset(password);
    } catch (error) {
      // The password was typed to erase, not to unlock the tab.
      if (created) await installer.lock();
      throw error;
    }
  }

  function confirmInvalid() { return confirmation !== phrase; }

  function errorKey(error: ApiError) {
    if (invalid) return 'installer.invalid_ap_password';
    if (error.code === 'wrong_pin') return 'auth.wrong';
    if (error.code === 'pause_not_confirmed') return 'installer.pause_not_confirmed';
    if (action === 'factory-reset' && error.status === 504) return 'installer.reset_stalled';
    return uncertain(error) && action !== 'ap-password' ? 'installer.action_unknown' : installerWriteError(error);
  }
</script>

<InstallerForm onsubmit={submit}>
  {#if !action}
    {#each actions as item (item)}
      <button type="button" {disabled} onclick={() => choose(item)}>{t('installer.' + item)}</button>
    {/each}
  {:else}
    <p data-warning>{t('installer.confirm_' + action)}</p>
    {#if action === 'factory-reset'}
      <label for="reset-confirm">{t('installer.type_reset', { phrase })}</label>
      <input id="reset-confirm" autocomplete="off" autocapitalize="none" spellcheck="false" bind:value={confirmation}
        required disabled={disabled || resetBlocked} />
    {/if}
    {#if action !== 'restart'}
      <label for="action-secret">{t(action === 'factory-reset' ? 'auth.pin' : 'installer.ap_password')}</label>
      <input id="action-secret" type="password" bind:this={secret} required disabled={disabled || resetBlocked}
        oninput={event => hasSecret = !!event.currentTarget.value}
        autocomplete={action === 'factory-reset' ? 'current-password' : 'new-password'}
        aria-invalid={invalid} aria-describedby={invalid ? 'action-error' : undefined} />
    {/if}
    {#if remaining && action === 'factory-reset'}
      <p role="timer">{t('auth.wait', { duration: formatDuration(remaining) })}</p>
    {:else if connection.installer.resetReadRequired && action === 'factory-reset'}
      <p role="status">{t(checkingReset ? 'installer.reset_checking' : 'installer.reset_check_failed')}</p>
    {:else if error}
      <p id="action-error" role="status">{t(errorKey(error))}</p>
    {/if}
    <div class="buttons">
      <button class="primary" type="submit" disabled={disabled || action !== 'restart' && !hasSecret ||
        action === 'factory-reset' && (resetBlocked || confirmInvalid())}>
        {t(busy ? 'auth.busy' : 'installer.do_' + action)}
      </button>
      <button type="button" disabled={busy} onclick={() => advance ? advance() : choose()}>{t(advance ? 'setup.skip' : 'installer.cancel')}</button>
    </div>
  {/if}
  {#if notice}<p role="status">{t(notice)}</p>{/if}
</InstallerForm>

<style>
  .buttons { display: flex; flex-wrap: wrap; gap: 8px; }
</style>
