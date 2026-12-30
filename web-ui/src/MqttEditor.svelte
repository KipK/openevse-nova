<script lang="ts">
  import { sunDecides } from './lib/solar';
  import { untrack } from 'svelte';
  import Help from './Help.svelte';
  import InstallerForm, { saveButton } from './InstallerForm.svelte';
  import MqttStatus from './MqttStatus.svelte';
  import PageLink from './PageLink.svelte';
  import { pageAccess } from './lib/access';
  import { createEditor } from './lib/editor.svelte';
  import { t } from './lib/i18n.svelte';
  import { hasNoSource, toForm, toUpdate, type MeasurementsDocument, type MqttDocument } from './lib/mqtt';
  import { installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const editor = createEditor<MqttDocument, ReturnType<typeof toForm>>(untrack(() => connection), '/api/v1/installer/mqtt',
    toForm, toUpdate, () => connection.confirmSave('connection'));
  const allowed = pageAccess(untrack(() => connection));
  const doc = $derived(editor.view.doc);
  const form = $derived(editor.view.form);
  const disabled = $derived(editor.disabled);
  const saveError = $derived(editor.view.saveError);
  const sheddingOn = $derived(!!connection.latest?.shedding && connection.latest.shedding.state !== 'off');
  const solarMode = $derived(!!connection.latest && sunDecides(connection.latest));
  const entitiesStay = $derived(!!doc?.enabled && !!doc.home_assistant && !form?.enabled);
  const warnings = $derived([entitiesStay && 'mqtt-entities-warning', sheddingOn && 'mqtt-shedding-warning', solarMode && 'mqtt-solar-warning']
    .filter(Boolean).join(' ') || undefined);
  const shown = ['host', 'port', 'protocol', 'client_id', 'user', 'password', 'base_topic'];
  const invalid = $derived(saveError?.code === 'invalid_field' ? String(saveError.details.field) : undefined);

  // Read once, only to say when no measurement is set up. A failed read says nothing.
  let noTopic = $state(false);
  let asked = false;
  $effect(() => {
    if (asked || !editor.online || !allowed()) return;
    asked = true;
    untrack(() => connection.api.installer<MeasurementsDocument>('GET', '/api/v1/installer/measurements'))
      .then(document => { noTopic = hasNoSource(document); })
      .catch(() => {});
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    void editor.submit();
  }

  // Nova sends a stored password to no other address: it has to be typed again.
  const moved = $derived(!!doc?.password_set && !!form?.user && (form.host !== doc.host || form.port !== doc.port));

  function reason(field: string) {
    if (field === 'host') return 'mqtt.invalid_host';
    if (field === 'password') return moved && !form?.password ? 'mqtt.new_address' : 'mqtt.invalid_password';
    return field === 'base_topic' ? 'mqtt.invalid_base_topic' : 'mqtt.invalid_field';
  }
</script>

{#snippet fault(field: string)}
  {#if invalid === field}<p id={'mqtt-' + field + '-error'} data-error role="status">{t(reason(field))}</p>{/if}
{/snippet}

{#snippet text(field: 'host' | 'client_id' | 'user' | 'base_topic', hint = '')}
  {@const id = 'mqtt-' + field}
  <label for={id}>{t('mqtt.' + field)}</label>
  <input {id} bind:value={form![field]} {disabled} autocapitalize="none" autocomplete="off" spellcheck="false"
    aria-invalid={invalid === field} aria-describedby={[hint && id + '-hint', invalid === field && id + '-error'].filter(Boolean).join(' ') || undefined} />
  {#if hint}<small id={id + '-hint'}>{t(hint)}</small>{/if}
  {@render fault(field)}
{/snippet}

{#if form && doc}
  <InstallerForm onsubmit={submit}>
    {#if connection.lost.connection}<p data-notice role="status">{t('lost.connection')}</p>{/if}
    {#if editor.view.readError}<p role="status">{t('system.read_failed')}</p>{/if}
    <p data-notice={noTopic || undefined}>{noTopic ? t('mqtt.no_measurement') : ''} <PageLink to="measurements" dirty={editor.dirty} /></p>
    <div class="with-help">
      <label class="check"><input type="checkbox" bind:checked={form.enabled} {disabled} />{t('mqtt.enabled')}</label>
      <Help topic="mqtt" label={t('mqtt.enabled')} />
    </div>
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
      aria-describedby={['mqtt-password-state', moved && 'mqtt-password-moved', invalid === 'password' && 'mqtt-password-error'].filter(Boolean).join(' ')} />
    <small id="mqtt-password-state">{t(!form.user ? 'mqtt.password_needs_user' : doc.password_set ? 'mqtt.password_set' : 'mqtt.password_unset')}</small>
    {#if doc.password_set && form.user}
      <label class="check"><input type="checkbox" bind:checked={form.clear_password} disabled={disabled || !!form.password} />{t('mqtt.password_clear')}</label>
    {/if}
    {#if moved && invalid !== 'password'}<p id="mqtt-password-moved" data-notice role="status">{t('mqtt.new_address')}</p>{/if}
    {@render fault('password')}
    {@render text('base_topic', 'mqtt.base_topic_hint')}
    <div class="with-help">
      <label class="check"><input type="checkbox" bind:checked={form.home_assistant} {disabled} />{t('mqtt.home_assistant')}</label>
      <Help topic="home_assistant" label={t('mqtt.home_assistant')} />
    </div>
    <label class="check"><input type="checkbox" bind:checked={form.accept_commands} {disabled} aria-describedby="mqtt-commands-hint" />{t('mqtt.accept_commands')}</label>
    <small id="mqtt-commands-hint">{t('mqtt.commands_hint')}</small>
    {#if saveError && !shown.includes(invalid ?? '')}<p role="status">{t(installerWriteError(saveError), { count: Number(saveError.details.over_bytes) })}</p>{/if}
    {#if editor.view.saved}<p role="status">{t(doc.enabled ? 'mqtt.saved' : 'shedding.saved')}</p>{/if}
    {#if !connection.lost.connection && connection.lost.measurements}
      <p data-notice role="status">{t('lost.measurements_too')} <PageLink to="measurements" dirty={editor.dirty} /></p>
    {/if}
    {#if entitiesStay}<p id="mqtt-entities-warning" data-notice>{t('mqtt.entities_stay')}</p>{/if}
    {#if sheddingOn}<p id="mqtt-shedding-warning" data-notice>{t('mqtt.shedding_save_warning')}</p>{/if}
    {#if solarMode}<p id="mqtt-solar-warning" data-notice>{t('mqtt.solar_save_warning')}</p>{/if}
    {@render saveButton(disabled, editor.view.saving, warnings)}
  </InstallerForm>
  <MqttStatus status={doc.status} protocol={doc.protocol} elapsedMs={connection.elapsed(now, editor.view.docAtMs)} />
{:else}
  <p role="status">{t(editor.view.readError ? 'system.read_failed' : 'app.loading')}</p>
  {#if editor.view.readError}<button type="button" disabled={!editor.online} onclick={() => { editor.view.readError = false; }}>{t('setup.try_again')}</button>{/if}
{/if}
