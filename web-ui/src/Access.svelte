<script lang="ts">
  import { untrack } from 'svelte';
  import Installer from './Installer.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import InstallerForm, { saveButton } from './InstallerForm.svelte';
  import SystemForm from './SystemForm.svelte';
  import { ApiError, sendCredential } from './lib/api';
  import { formatDuration } from './lib/charge';
  import { t } from './lib/i18n.svelte';
  import { groups, openable, type SettingsPage } from './lib/pages';
  import { createSystem, installerError, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const names = createSystem(untrack(() => connection), undefined, 'host-names');
  /** What pages without the password can do, for those that can do more than the rest. */
  const risks: [string, SettingsPage[]][] = [
    ['access.grid', ['solar', 'shedding', 'mqtt', 'measurements']],
    ['access.network', ['network']],
    ['access.energy', ['energy']], ['access.firmware', ['firmware']],
  ];
  let draft = $state.raw<readonly string[]>();
  // What Nova confirmed, until its next `info`.
  let confirmed = $state.raw<readonly string[]>();
  $effect(() => {
    void connection.info;
    confirmed = undefined;
  });
  const stored = $derived(confirmed ?? connection.info?.open_pages);
  const chosen = $derived(draft ?? stored ?? []);
  const factoryPassword = $derived(connection.latest?.warnings.includes('ap_password_default')
    && [...chosen, ...stored ?? []].some(page => page !== 'schedule'));
  let saving = $state(false);
  let saved = $state(false);
  let error = $state<ApiError>();
  let blockedUntil = $state(0);
  const remaining = $derived(Math.max(0, Math.ceil((blockedUntil - Math.max(now, Date.now())) / 1000)));
  const disabled = $derived(!connection.health.installerActions || saving || !stored);
  let password: HTMLInputElement;

  function described(page: SettingsPage) {
    const risk = chosen.includes(page) && risks.find(([, pages]) => pages.includes(page));
    return risk ? 'access-ticked ' + risk[0] : 'access-ticked';
  }

  function ask(page: string, on: boolean) {
    draft = on ? chosen.filter(open => open !== page) : [...chosen, page];
    saved = false;
    error = undefined;
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (disabled || remaining || !password.value) return;
    const open_pages = openable.filter(page => chosen.includes(page));
    saving = true;
    saved = false;
    error = undefined;
    try {
      await sendCredential(password, current_pin => connection.api.request({
        method: 'PUT', path: '/api/v1/installer/access', kind: 'installer', bearer: true, stepUp: true,
        body: { open_pages, current_pin },
      }));
      confirmed = open_pages;
      draft = undefined;
      saved = true;
    } catch (reason) {
      error = installerError(reason);
      const wait = error.details.retry_after_s;
      if (error.status === 429 && typeof wait === 'number') blockedUntil = Date.now() + wait * 1000;
    } finally {
      saving = false;
    }
  }
</script>

<section class="card">
  <h2>{t('access.pages')}</h2>
  <InstallerForm onsubmit={submit}>
    <p id="access-ticked">{t('access.ticked')}</p>
    <p>{t('access.intro')}</p>
    <!-- Each live region is there before its sentence: a screen reader then says it. -->
    <div role="status">
      {#if factoryPassword}<p data-notice>{t('access.ap_default')}</p>{/if}
    </div>
    <fieldset>
      <legend class="sr-only">{t('access.ask')}</legend>
      {#each Object.entries(groups) as [group, pages] (group)}
        <small>{t('group.' + group)}</small>
        {#each pages.filter(page => openable.includes(page)) as page (page)}
          <label class="check"><input type="checkbox" checked={!chosen.includes(page)} {disabled}
            aria-describedby={described(page)} onchange={event => ask(page, event.currentTarget.checked)} />
            {t('nav.' + page)}</label>
        {/each}
      {/each}
    </fieldset>
    <div class="risks" role="status">
      {#each risks as [risk, pages] (risk)}
        {@const names = pages.filter(page => chosen.includes(page)).map(page => t('nav.' + page))}
        {#if names.length}<p id={risk} data-notice><strong>{names.join(', ')}</strong><br>{t(risk)}</p>{/if}
      {/each}
    </div>
    <p>{t('access.always')}</p>
    <label for="access-pin">{t('auth.pin')}</label>
    <input id="access-pin" type="password" autocomplete="current-password" autocapitalize="none" spellcheck="false" required
      bind:this={password} disabled={disabled || !!remaining} />
    {#if remaining}
      <p role="timer">{t('auth.wait', { duration: formatDuration(remaining) })}</p>
    {:else if error}
      <p data-error role="status">{t(error.code === 'wrong_pin' ? 'auth.wrong' : installerWriteError(error))}</p>
    {/if}
    {#if saved}<p role="status">{t('installer.saved')}</p>{/if}
    {@render saveButton(disabled || !!remaining, saving)}
  </InstallerForm>
</section>
<Installer {connection} {now} title={t('auth.pin')} />
<section class="card">
  <SystemForm {connection} system={names} fields={['extra_host_names']} />
  <InstallerActions {connection} {now} actions={['restart']} />
</section>

<style>
  fieldset { display: grid; margin: 0; padding: 0; border: 0; min-width: 0; }
  small { margin-top: 8px; }
  .risks { display: grid; gap: 10px; }
</style>
