<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerForm from './InstallerForm.svelte';
  import MqttStatus from './MqttStatus.svelte';
  import { t } from './lib/i18n.svelte';
  import { shownQuantities, toForm, toUpdate, topicFields, type MqttDocument, type MqttForm } from './lib/mqtt';
  import { createLimits, installerError, installerWriteError, uncertain } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  const REFRESH_MS = 5000;
  const path = '/api/v1/installer/mqtt';
  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  let doc = $state.raw<MqttDocument>();
  let form = $state<MqttForm>();
  let visible = $state(document.visibilityState === 'visible');
  let reading = false;
  // Bumped when a save starts: a read begun before it must not overwrite the saved document.
  let epoch = 0;
  let saving = $state(false);
  let saved = $state(false);
  let readError = $state(false);
  let saveError = $state<ReturnType<typeof installerError>>();
  // Read for the phase count only.
  const limits = createLimits(untrack(() => connection));
  const singlePhase = $derived(limits.stored?.phases === 1);
  const quantities = $derived(doc ? shownQuantities(doc, singlePhase) : []);
  const sheddingOn = $derived(!!connection.latest?.shedding && connection.latest.shedding.state !== 'off');
  const loaded = $derived(!!doc);
  // A primitive, so a new snapshot does not restart the refresh timer.
  const online = $derived(connection.health.installerActions);
  const disabled = $derived(!online || saving || !form);
  const hints: Partial<Record<string, string>> = {
    grid_power_topic: 'mqtt.sign_hint',
    grid_current_l1_topic: 'mqtt.current_hint',
    grid_current_l2_topic: 'mqtt.three_phase_hint',
    grid_current_l3_topic: 'mqtt.three_phase_hint',
    grid_voltage_topic: 'mqtt.voltage_hint',
  };
  const shown: string[] = ['host', 'port', 'protocol', 'client_id', 'user', 'password', 'base_topic', ...topicFields, 'grid_power_limit_topic'];
  const invalid = $derived(saveError?.code === 'invalid_field' ? String(saveError.details.field) : undefined);

  async function read(settings: boolean) {
    if (reading || saving) return;
    reading = true;
    const mine = epoch;
    try {
      const document = await connection.api.installer<MqttDocument>('GET', path);
      if (mine !== epoch) return;
      doc = document;
      if (settings || !form) form = toForm(document);
      readError = false;
    } catch (error) {
      if (mine === epoch && installerError(error).code !== 'not_sent') readError = true;
    } finally {
      if (mine === epoch) reading = false;
    }
  }

  // Read when the section opens, then refresh the status while the page stays visible. A refresh keeps the form as typed.
  $effect(() => {
    if (loaded || readError || !connection.installer.unlocked || !online) return;
    untrack(() => { void read(true); });
  });
  $effect(() => {
    if (!loaded || !visible || !online) return;
    const timer = setInterval(() => void read(false), REFRESH_MS);
    return () => clearInterval(timer);
  });

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (disabled || !form) return;
    epoch++;
    reading = false;
    saving = true;
    saved = false;
    saveError = undefined;
    try {
      doc = await connection.api.installer<MqttDocument>('PUT', path, toUpdate(form));
      form = toForm(doc);
      saved = true;
    } catch (error) {
      saveError = installerError(error);
      if (uncertain(saveError)) readError = false;
    } finally {
      saving = false;
    }
    if (saveError && uncertain(saveError)) await read(true);
  }

  function reason(field: string) {
    if (field === 'host') return 'mqtt.invalid_host';
    if (field === 'password') return 'mqtt.invalid_password';
    return field.endsWith('_topic') ? 'mqtt.invalid_topic' : 'mqtt.invalid_field';
  }
</script>

<svelte:document onvisibilitychange={() => {
  visible = document.visibilityState === 'visible';
  if (visible && loaded) void read(false);
}} />

{#snippet fault(field: string)}
  {#if invalid === field}<p id={'mqtt-' + field + '-error'} role="status">{t(reason(field))}</p>{/if}
{/snippet}

{#snippet text(field: 'host' | 'client_id' | 'user' | 'base_topic' | 'grid_power_limit_topic' | typeof topicFields[number], hint = '', label = 'mqtt.' + field)}
  {@const id = 'mqtt-' + field}
  <label for={id}>{t(label)}</label>
  <input {id} bind:value={form![field]} {disabled} autocapitalize="none" autocomplete="off" spellcheck="false"
    aria-invalid={invalid === field} aria-describedby={[hint && id + '-hint', invalid === field && id + '-error'].filter(Boolean).join(' ') || undefined} />
  {#if hint}<small id={id + '-hint'}>{t(hint)}</small>{/if}
  {@render fault(field)}
{/snippet}

{#if form && doc}
  <InstallerForm onsubmit={submit}>
    <p>{t('mqtt.intro')}</p>
    <label class="check"><input type="checkbox" bind:checked={form.enabled} {disabled} />{t('mqtt.enabled')}</label>
    {@render text('host')}
    <label for="mqtt-port">{t('mqtt.port')}</label>
    <input id="mqtt-port" type="number" min="1" max="65535" step="1" inputmode="numeric" bind:value={form.port} {disabled}
      aria-invalid={invalid === 'port'} aria-describedby={invalid === 'port' ? 'mqtt-port-error' : undefined} />
    {#if invalid === 'port'}<p id="mqtt-port-error" role="status">{t('mqtt.invalid_port')}</p>{/if}
    <label for="mqtt-protocol">{t('mqtt.protocol')}</label>
    <select id="mqtt-protocol" bind:value={form.protocol} {disabled} aria-invalid={invalid === 'protocol'}
      aria-describedby={invalid === 'protocol' ? 'mqtt-protocol-error' : undefined}>
      <option value="5">{t('mqtt.protocol_5')}</option>
      <option value="3.1.1">{t('mqtt.protocol_311')}</option>
    </select>
    {@render fault('protocol')}
    {@render text('client_id', 'mqtt.client_id_hint')}
    {@render text('user')}
    <label for="mqtt-password">{t('mqtt.password')}</label>
    <input id="mqtt-password" type="password" bind:value={form.password} disabled={disabled || !form.user} autocomplete="new-password"
      autocapitalize="none" spellcheck="false" aria-invalid={invalid === 'password'}
      aria-describedby={['mqtt-password-state', invalid === 'password' ? 'mqtt-password-error' : ''].filter(Boolean).join(' ')} />
    <small id="mqtt-password-state">{t(!form.user ? 'mqtt.password_needs_user' : doc.password_set ? 'mqtt.password_set' : 'mqtt.password_unset')}</small>
    {#if doc.password_set && form.user}
      <label class="check"><input type="checkbox" bind:checked={form.clear_password} disabled={disabled || !!form.password} />{t('mqtt.password_clear')}</label>
    {/if}
    {@render fault('password')}
    {@render text('base_topic', 'mqtt.base_topic_hint')}
    <h3>{t('mqtt.measurements')}</h3>
    <small>{t('mqtt.measurements_hint')}</small>
    {#each quantities as quantity (quantity)}
      {@const field = `${quantity}_topic` as const}
      {@render text(field, hints[field] ?? '',
        field === 'grid_current_l1_topic' && singlePhase ? 'mqtt.grid_current_l1_topic_single' : 'mqtt.' + field)}
    {/each}
    {#if form.grid_power_limit_topic !== undefined}
      {@render text('grid_power_limit_topic', 'mqtt.grid_power_limit_hint')}
    {/if}
    <label class="check"><input type="checkbox" bind:checked={form.use_retained} {disabled} aria-describedby="mqtt-use_retained-hint" />{t('mqtt.use_retained')}</label>
    <small id="mqtt-use_retained-hint">{t('mqtt.use_retained_hint')}</small>
    <p>{t('mqtt.recipe')}</p>
    {#if invalid && !shown.includes(invalid)}<p role="status">{t('mqtt.invalid_field')}</p>{/if}
    {#if saveError && saveError.code !== 'invalid_field'}<p role="status">{t(installerWriteError(saveError))}</p>{/if}
    {#if saved}<p role="status">{t('mqtt.saved')}</p>{/if}
    {#if sheddingOn}<p id="mqtt-shedding-warning" data-notice>{t('mqtt.shedding_save_warning')}</p>{/if}
    <button class="primary" type="submit" {disabled} aria-describedby={sheddingOn ? 'mqtt-shedding-warning' : undefined}>{t(saving ? 'auth.busy' : 'system.save')}</button>
  </InstallerForm>
  <MqttStatus status={doc.status} protocol={doc.protocol} {quantities} {singlePhase} />
{:else if readError}
  <p role="status">{t('system.read_failed')}</p>
  <button type="button" disabled={!online} onclick={() => { readError = false; }}>{t('setup.try_again')}</button>
{:else}
  <p role="status">{t('app.loading')}</p>
{/if}

<style>
  h3 { margin: 8px 0 0; font-size: 1.06rem; }
  .check { display: flex; align-items: center; gap: 10px; min-height: var(--target); }
  .check input { width: 22px; height: 22px; }
  select { box-sizing: border-box; width: 100%; min-height: var(--target); padding: 6px 12px; font: inherit; font-size: 16px; color: var(--ink); background: var(--paper); border: 1px solid var(--linestrong); border-radius: var(--radius); }
</style>
