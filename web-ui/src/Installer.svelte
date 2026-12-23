<script lang="ts">
  import InstallerResources from './InstallerResources.svelte';
  import Icon from './Icon.svelte';
  import Reload from './Reload.svelte';
  import { t } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now, setup = false, claim = false }: {
    connection: ReturnType<typeof createConnection>; now: number; setup?: boolean; claim?: boolean;
  } = $props();
  const access = $derived(connection.installer);
  const remaining = $derived(access.remaining(now));
  const disabled = $derived(!connection.health.installerActions || !!access.busy);
  let revealed = $state('');
  const host = location.hostname.toLowerCase();
  const name = $derived(connection.info?.hostname?.toLowerCase());
  // An extra host cannot be identified from the installer-only settings before login.
  // Show any name we cannot positively identify as the unit's own.
  const showHost = $derived(host && (!name || (host !== name && host !== name + '.local')) && !/^\d+(\.\d+){3}$/.test(host));

  function submit(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
    event.preventDefault();
    if (disabled || remaining) return;
    const form = event.currentTarget;
    const [pin, next, repeat] = form.querySelectorAll('input');
    const sent = access.submit(pin.value, next?.value, repeat?.value, claim ? 'claim' : setup ? 'login' : undefined);
    if (sent) {
      form.reset();
      revealed = '';
    } else if (access.invalidField) {
      form.querySelector<HTMLInputElement>('#pin-' + access.invalidField)?.focus();
    }
  }
</script>

{#snippet field(key: 'pin' | 'current' | 'new' | 'repeat')}
  {@const id = 'pin-' + key}
  {@const visible = revealed === key && !disabled && !remaining}
  {@const invalid = access.invalidField === key}
  {@const label = t('auth.' + key)}
  {@const action = t(visible ? 'auth.hide' : 'auth.show')}
  <div>
    <label for={id}>{label}</label>
    <div class="entry">
      <input {id} type={visible ? 'text' : 'password'} required disabled={disabled || !!remaining}
        autocomplete={key === 'pin' || key === 'current' ? 'current-password' : 'new-password'}
        autocapitalize="none" autocorrect="off" spellcheck="false"
        aria-invalid={invalid} aria-describedby={invalid ? 'pin-notice' : key === 'new' ? 'pin-format' : undefined} />
      <button type="button" disabled={disabled || !!remaining} aria-controls={id}
        aria-label={t('auth.toggle', { action, label })} onclick={() => revealed = visible ? '' : key}>
        {action}
      </button>
    </div>
  </div>
{/snippet}

{#if !claim && access.status !== 'claimed'}
  <p role="status">{t(access.status ? 'auth.' + access.status : 'app.loading')}</p>
{:else}
  {#if access.unlocked && !setup}
    <InstallerResources {connection} {now} />
    <a class="update" href="#update">{t('nav.update')} <Icon name="next" /></a>
  {/if}
  <section>
    <div class="intro">
      <h2><span><Icon name={access.unlocked ? 'unlocked' : 'lock'} /></span>{t(claim ? 'setup.create_password' : access.unlocked ? 'auth.open' : 'auth.locked')}</h2>
      <p>{t(claim ? 'setup.password_intro' : access.unlocked ? 'auth.hint' : 'auth.intro')}</p>
      {#if access.unlocked}
        <button type="button" {disabled} onclick={() => { revealed = ''; access.lock(); }}>{t('auth.lock')}</button>
      {:else if showHost}
        <p class="host">{t('auth.host')}<strong>{location.host}</strong></p>
      {/if}
    </div>

    <form method="post" novalidate onsubmit={submit}>
      {#key claim || access.unlocked}
        {#if claim}
          {@render field('new')}
          <small id="pin-format">{t('auth.format')}</small>
          {@render field('repeat')}
        {:else}
          {@render field(access.unlocked ? 'current' : 'pin')}
          {#if access.unlocked}
            {@render field('new')}
            <small id="pin-format">{t('auth.format')}</small>
            {@render field('repeat')}
            <small>{t('auth.revoked')}</small>
          {/if}
        {/if}
      {/key}
      {#if remaining}
        <p class="notice" role="timer">{t('auth.wait', { duration: formatDuration(remaining) })}</p>
      {/if}
      {#if access.notice}
        <p id="pin-notice" class="notice" class:success={access.notice === 'changed'} role="status">{t('auth.' + access.notice)}</p>
        {#if access.notice === 'failed'}<Reload />{/if}
      {/if}
      <button class="primary" type="submit" disabled={disabled || !!remaining}>
        {t(access.busy ? 'auth.busy' : claim ? 'setup.create_password' : access.unlocked ? 'auth.change' : 'auth.login')}
      </button>
    </form>
  </section>
{/if}

<style>
  .update { display: flex; align-items: center; justify-content: space-between; gap: 12px; min-height: var(--target); margin-block: 14px; padding-inline: 16px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--paper); color: var(--ink); font-weight: 700; }
  section { display: grid; gap: 1px; background: var(--line); border: 1px solid var(--line); border-radius: var(--radius); overflow: hidden; }
  .intro, form { min-width: 0; padding: clamp(16px, 3vw, 32px); background: var(--paper); }
  h2 { display: flex; align-items: center; gap: 12px; font-size: 1.28rem; letter-spacing: -.04em; margin: 0; }
  h2 span { display: grid; place-items: center; width: 40px; height: 40px; border-radius: var(--radius); color: var(--limeink); background: var(--lime); }
  p { color: var(--muted); margin: 12px 0 0; }
  .host, .notice { padding: 10px 12px; border-radius: var(--radius); font-size: .92rem; }
  .host { background: var(--bg); }
  .host strong { display: block; color: var(--ink); overflow-wrap: anywhere; }
  form { display: grid; grid-template-columns: minmax(0, 1fr); align-content: center; gap: 14px; }
  label { display: block; margin-bottom: 5px; font-weight: 700; font-size: .93rem; min-width: 0; }
  input, button { box-sizing: border-box; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); min-height: var(--target); padding: 6px 12px; font: inherit; }
  .entry { position: relative; }
  .entry button { position: absolute; inset: 0 0 0 auto; border: 0; background: transparent; font-size: .84rem; }
  input { width: 100%; padding-right: 5.5rem; font-size: 16px; }
  button { font-weight: 740; cursor: pointer; }
  .intro button { margin-top: 16px; }
  .primary { background: var(--lime); color: var(--limeink); }
  button:disabled, input:disabled { background: var(--bg); color: var(--muted); cursor: default; }
  small { color: var(--muted); margin-top: -9px; }
  .notice { margin: 0; color: var(--amberink); background: var(--amber); font-variant-numeric: tabular-nums; }
  .success { color: var(--greenink); background: var(--green); }
  @media (min-width: 700px) {
    section { grid-template-columns: 1fr 1.2fr; }
  }
</style>
