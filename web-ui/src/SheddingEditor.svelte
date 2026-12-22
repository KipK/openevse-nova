<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerForm from './InstallerForm.svelte';
  import SheddingStatus from './SheddingStatus.svelte';
  import { getLang, t } from './lib/i18n.svelte';
  import type { MqttDocument } from './lib/mqtt';
  import type { SheddingForm } from './lib/shedding';
  import { createLimits, createShedding, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const settings = createShedding(untrack(() => connection));
  // Only the phase count and the configured meter values are read from the two other documents.
  const limits = createLimits(untrack(() => connection));
  let mqtt = $state.raw<MqttDocument>();
  let mqttAsked = false;

  $effect(() => {
    if (mqttAsked || !connection.health.installerActions || !connection.installer.unlocked) return;
    mqttAsked = true;
    untrack(() => connection.api.installer<MqttDocument>('GET', '/api/v1/installer/mqtt'))
      .then(document => { mqtt = document; })
      // Without it only the two notices are missing.
      .catch(() => {});
  });

  type Numeric = 'power_limit_w' | 'current_limit_a' | 'refresh_delay_s' | 'rise_filter_s';
  const fields = ['enabled', 'power_limit_w', 'current_limit_a', 'refresh_delay_s', 'fallback', 'rise_filter_s'] as const;
  const disabled = $derived(!connection.health.installerActions || settings.saving || !settings.stored);
  const number = $derived(new Intl.NumberFormat(getLang(), { maximumFractionDigits: 3 }));
  const invalid = $derived.by(() => {
    const error = settings.saveError;
    if (error?.code !== 'invalid_field') return undefined;
    return error.details.field === 'current_limit_ma' ? 'current_limit_a' : String(error.details.field);
  });
  const enabled = $derived(settings.value('enabled') === true);
  const powerSet = $derived(settings.value('power_limit_w') != null);
  const currentSet = $derived(settings.value('current_limit_a') != null);
  const needsPower = $derived(!!mqtt && powerSet && !mqtt.grid_power_topic);
  const needsCurrent = $derived(!!mqtt && currentSet && (limits.stored?.phases === 3
    ? !(mqtt.grid_current_l1_topic && mqtt.grid_current_l2_topic && mqtt.grid_current_l3_topic)
    : !mqtt.grid_current_l1_topic));

  function reason(field: string) {
    if (field === 'power_limit_w' && enabled && !powerSet && !currentSet) return t('shedding.no_limit');
    const { min, max } = settings.saveError!.details;
    if (typeof min !== 'number' || typeof max !== 'number') return t('shedding.invalid');
    const scale = field === 'current_limit_a' ? 1000 : 1;
    return t('shedding.range', { min: number.format(min / scale), max: number.format(max / scale) });
  }

  function shown(field: keyof SheddingForm) {
    const value = settings.value(field);
    if (value == null) return t('shedding.none');
    if (field === 'enabled') return t(value ? 'shedding.on' : 'shedding.off');
    if (field === 'fallback') return t('shedding.fallback_' + value);
    return number.format(value as number);
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!disabled && !settings.reading) void settings.save();
  }
</script>

{#snippet extra(field: keyof SheddingForm)}
  {#if settings.changed(field)}
    <p role="status">{t('system.changed_on_unit', { value: shown(field) })}</p>
    <button type="button" {disabled} onclick={() => settings.useStored(field)}>{t('system.take_unit_value')}</button>
  {/if}
  {#if invalid === field}<p id={'shedding-' + field + '-error'} role="status">{reason(field)}</p>{/if}
{/snippet}

{#snippet numeric(field: Numeric, required = false)}
  {@const id = 'shedding-' + field}
  <label for={id}>{t('shedding.' + field)}</label>
  <input {id} type="number" step={field === 'current_limit_a' ? 0.001 : 1} inputmode="decimal" {required} {disabled}
    value={settings.value(field) ?? ''} aria-invalid={invalid === field}
    aria-describedby={[id + '-hint', invalid === field && id + '-error'].filter(Boolean).join(' ')}
    oninput={event => settings.edit(field, Number.isNaN(event.currentTarget.valueAsNumber) ? null : event.currentTarget.valueAsNumber)} />
  <small id={id + '-hint'}>{t('shedding.' + field + '_hint')}</small>
  {@render extra(field)}
{/snippet}

{#snippet notice(text: string, href: string, link: string)}
  <p data-warning role="status">{t(text)} <a {href}>{t(link)}</a></p>
{/snippet}

{#if settings.stored}
  <InstallerForm onsubmit={submit}>
    <label class="check"><input type="checkbox" checked={enabled} {disabled} aria-describedby="shedding-enabled-hint"
      onchange={event => settings.edit('enabled', event.currentTarget.checked)} />{t('shedding.enabled')}</label>
    <small id="shedding-enabled-hint">{t('shedding.enabled_hint')}</small>
    {@render extra('enabled')}
    <small>{t('shedding.limits_hint')}</small>
    {#if mqtt && !mqtt.enabled}{@render notice('shedding.mqtt_off', '#mqtt', 'shedding.open_mqtt')}{/if}
    {@render numeric('power_limit_w')}
    {#if needsPower}{@render notice('shedding.needs_power', '#mqtt', 'shedding.open_mqtt')}{/if}
    {@render numeric('current_limit_a')}
    {#if needsCurrent}
      {@render notice(limits.stored?.phases === 3 ? 'shedding.needs_currents' : 'shedding.needs_current', '#mqtt', 'shedding.open_mqtt')}
    {/if}
    {@render numeric('refresh_delay_s', true)}
    <label for="shedding-fallback">{t('shedding.fallback')}</label>
    <select id="shedding-fallback" value={settings.value('fallback')} {disabled} aria-invalid={invalid === 'fallback'}
      aria-describedby="shedding-fallback-hint" onchange={event => settings.edit('fallback', event.currentTarget.value as 'stop' | 'min')}>
      <option value="stop">{t('shedding.fallback_stop')}</option>
      <option value="min">{t('shedding.fallback_min')}</option>
    </select>
    <small id="shedding-fallback-hint">{t('shedding.fallback_hint')}</small>
    {@render extra('fallback')}
    {@render numeric('rise_filter_s', true)}
    {#if settings.readError}<p role="status">{t('system.read_failed')}</p>{/if}
    {#if settings.saveError?.code === 'limits_not_set'}
      {@render notice('shedding.limits_not_set', '#installer', 'shedding.open_installer')}
    {:else if settings.saveError?.code === 'image_not_confirmed'}
      <p role="status">{t('shedding.not_confirmed')}</p>
    {:else if settings.saveError && !(fields as readonly string[]).includes(invalid ?? '')}
      <p role="status">{t(installerWriteError(settings.saveError))}</p>
    {/if}
    {#if settings.saved}<p role="status">{t('shedding.saved')}</p>{/if}
    <button class="primary" type="submit" disabled={disabled || settings.reading}>{t(settings.saving ? 'auth.busy' : 'system.save')}</button>
  </InstallerForm>
{:else if settings.readError}
  <p role="status">{t('system.read_failed')}</p>
  <button type="button" disabled={!connection.health.installerActions} onclick={() => settings.reread()}>{t('setup.try_again')}</button>
{:else}
  <p role="status">{t('app.loading')}</p>
{/if}
<SheddingStatus {connection} {now} />

<style>
  .check { display: flex; align-items: center; gap: 10px; min-height: var(--target); }
  .check input { width: 22px; height: 22px; }
  select { box-sizing: border-box; width: 100%; min-height: var(--target); padding: 6px 12px; font: inherit; font-size: 16px; color: var(--ink); background: var(--paper); border: 1px solid var(--linestrong); border-radius: var(--radius); }
</style>
