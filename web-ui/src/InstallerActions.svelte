<script lang="ts">
  import InstallerForm from './InstallerForm.svelte';
  import { t } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import { installerError, installerWriteError, uncertain } from './lib/system.svelte';
  import type { ApiError } from './lib/api';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const actions = ['ap-password', 'restart', 'factory-reset'] as const;
  type Action = typeof actions[number];
  const phrase = 'factory-reset';
  let action = $state<Action>();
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
  const invalid = $derived(error?.code === 'invalid_field' && error.details.field === 'ap_psk');

  function choose(next?: Action) {
    action = next;
    confirmation = '';
    hasSecret = false;
    error = undefined;
    notice = '';
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!action || disabled || (action === 'factory-reset' && (remaining || confirmInvalid())) ||
        (action !== 'restart' && !secret?.value)) return;
    const selected = action;
    const value = secret?.value ?? '';
    if (secret) secret.value = '';
    hasSecret = false;
    const generation = connection.streamGeneration;
    const body = selected === 'factory-reset' ? { current_pin: value, confirm: phrase } :
      selected === 'ap-password' ? { ap_psk: value } : undefined;
    busy = true;
    error = undefined;
    try {
      await connection.api.installer(selected === 'ap-password' ? 'PUT' : 'POST', '/api/v1/installer/' + selected, body);
      choose();
      if (selected === 'ap-password') notice = 'system.saved_restart';
      else {
        stopUntilReconnect = generation;
        notice = 'installer.restarting';
      }
    } catch (reason) {
      error = installerError(reason);
      if (error.status === 429 && typeof error.details.retry_after_s === 'number') {
        blockedUntil = Date.now() + error.details.retry_after_s * 1000;
      }
    } finally {
      busy = false;
    }
  }

  function confirmInvalid() { return confirmation !== phrase; }

  function errorKey(error: ApiError) {
    if (invalid) return 'installer.invalid_ap_password';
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
        required disabled={disabled || !!remaining} />
    {/if}
    {#if action !== 'restart'}
      <label for="action-secret">{t(action === 'factory-reset' ? 'auth.pin' : 'installer.ap_password')}</label>
      <input id="action-secret" type="password" bind:this={secret} required disabled={disabled || !!remaining}
        oninput={event => hasSecret = !!event.currentTarget.value}
        autocomplete={action === 'factory-reset' ? 'current-password' : 'new-password'}
        aria-invalid={invalid} aria-describedby={invalid ? 'action-error' : undefined} />
    {/if}
    {#if remaining && action === 'factory-reset'}
      <p role="timer">{t('auth.wait', { duration: formatDuration(remaining) })}</p>
    {:else if error}
      <p id="action-error" role="status">{t(errorKey(error))}</p>
    {/if}
    <div class="buttons">
      <button class="primary" type="submit" disabled={disabled || action !== 'restart' && !hasSecret ||
        action === 'factory-reset' && (!!remaining || confirmInvalid())}>
        {t(busy ? 'auth.busy' : 'installer.do_' + action)}
      </button>
      <button type="button" disabled={busy} onclick={() => choose()}>{t('installer.cancel')}</button>
    </div>
  {/if}
  {#if notice}<p role="status">{t(notice)}</p>{/if}
</InstallerForm>

<style>
  .buttons { display: flex; flex-wrap: wrap; gap: 8px; }
</style>
