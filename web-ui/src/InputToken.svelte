<script lang="ts">
  import { untrack } from 'svelte';
  import Address from './Address.svelte';
  import Help from './Help.svelte';
  import InstallerForm, { resourceLoading } from './InstallerForm.svelte';
  import { ApiError, sendCredential } from './lib/api';
  import { formatDuration } from './lib/charge';
  import { t } from './lib/i18n.svelte';
  import { installerError, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  // The token of the senders of HTTP values: its status, and a new one shown once. It lives in this component
  // only, which goes with the page and with the session.
  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const path = '/api/v1/installer/input-token';
  let configured = $state<boolean>();
  let action = $state<'issue' | 'revoke'>();
  let token = $state('');
  let saving = $state(false);
  let failed = $state('');
  let readFailed = $state(false);
  let blockedUntil = $state(0);
  const remaining = $derived(Math.max(0, Math.ceil((blockedUntil - Math.max(now, Date.now())) / 1000)));
  const online = $derived(connection.health.installerActions);
  const disabled = $derived(!online || saving);
  let password = $state<HTMLInputElement>();

  // The field to fill, then the token to copy: each is announced as it appears.
  const focus = (node: HTMLElement) => node.focus();

  async function read() {
    try {
      ({ configured } = await connection.api.installer<{ configured: boolean }>('GET', path, undefined, true));
    } catch (reason) {
      if (installerError(reason).code !== 'not_sent') readFailed = true;
    }
  }
  $effect(() => {
    if (configured === undefined && online && !readFailed) untrack(() => void read());
  });

  function ask(next?: 'issue' | 'revoke') {
    action = next;
    token = '';
    failed = '';
  }

  function failure(error: ApiError, revoking: boolean) {
    if (error.code === 'wrong_pin') return 'auth.wrong';
    return revoking && error.code === 'storage_error' ? 'token.revoke_failed' : installerWriteError(error);
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (disabled || remaining || !password?.value) return;
    const revoking = action === 'revoke';
    saving = true;
    failed = '';
    try {
      const answer = await sendCredential(password, current_pin => connection.api.request<{ token?: string }>({
        method: 'POST', path, kind: 'installer', bearer: true, stepUp: true, body: { action, current_pin },
      }));
      token = answer.token ?? '';
      configured = !!token;
      action = undefined;
    } catch (reason) {
      const error = installerError(reason);
      failed = failure(error, revoking);
      const wait = error.details.retry_after_s;
      if (error.status === 429 && typeof wait === 'number') blockedUntil = Date.now() + wait * 1000;
      else if (error.code !== 'wrong_pin') {
        // The status may have changed: read it again before another choice.
        action = undefined;
        configured = undefined;
      }
    } finally {
      saving = false;
    }
  }
</script>

<section class="card">
  <InstallerForm onsubmit={submit}>
    <div class="with-help">
      <h2>{t('token.title')}</h2>
      <Help topic="input_token" label={t('token.title')} />
    </div>
    <p>{t('token.intro')}</p>
    {#if configured === undefined}
      {@render resourceLoading(readFailed, online, () => readFailed = false)}
    {:else}
      <p role="status">{t(configured ? 'token.on' : 'token.off')}</p>
    {/if}
    {#if token}
      <div role="group" tabindex="-1" aria-labelledby="token-new" {@attach focus}>
        <div id="token-new"><Address value={token} label={t('token.once')} /></div>
      </div>
      <button type="button" onclick={() => ask()}>{t('token.done')}</button>
    {:else if action}
      {#if action === 'revoke'}
        <p data-notice>{t('token.revoke_warning')}</p>
      {:else}
        <p data-notice>{t('token.plain')}</p>
        <p data-notice>{t('token.trust')}</p>
        {#if configured}<p data-notice>{t('token.replace_warning')}</p>{/if}
      {/if}
      <label for="token-pin">{t('auth.pin')}</label>
      <input id="token-pin" type="password" autocomplete="current-password" autocapitalize="none" spellcheck="false" required
        bind:this={password} {@attach focus} disabled={disabled || !!remaining} />
      <div class="buttons">
        <button class="primary" type="submit" disabled={disabled || !!remaining}>
          {t(saving ? 'auth.busy' : action === 'revoke' ? 'token.revoke' : configured ? 'token.replace' : 'token.create')}
        </button>
        <button type="button" disabled={saving} onclick={() => ask()}>{t('installer.cancel')}</button>
      </div>
    {:else if configured !== undefined}
      <div class="buttons">
        <button type="button" {disabled} onclick={() => ask('issue')}>{t(configured ? 'token.replace' : 'token.create')}</button>
        {#if configured}<button type="button" {disabled} onclick={() => ask('revoke')}>{t('token.revoke')}</button>{/if}
      </div>
    {/if}
    {#if remaining}
      <p role="timer">{t('auth.wait', { duration: formatDuration(remaining) })}</p>
    {:else if failed}
      <p data-error role="status">{t(failed)}</p>
    {/if}
  </InstallerForm>
</section>
