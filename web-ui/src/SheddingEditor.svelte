<script lang="ts">
  import { tick, untrack } from 'svelte';
  import InstallerForm from './InstallerForm.svelte';
  import SheddingStatus from './SheddingStatus.svelte';
  import { getLang, t } from './lib/i18n.svelte';
  import type { MqttDocument } from './lib/mqtt';
  import { toForm, type SheddingForm } from './lib/shedding';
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
  // A value the API cannot even take (negative, or a delay left empty), refused here.
  let refused = $state<Numeric>();
  const singlePhase = $derived(limits.stored?.phases === 1);
  const invalid = $derived.by(() => {
    if (refused) return refused;
    const error = settings.saveError;
    if (error?.code !== 'invalid_field') return undefined;
    return error.details.field === 'current_limit_ma' ? 'current_limit_a' : String(error.details.field);
  });
  const enabled = $derived(settings.value('enabled') === true);
  const powerSet = $derived(settings.value('power_limit_w') != null);
  const currentSet = $derived(settings.value('current_limit_a') != null);
  const needsPower = $derived(!!mqtt && powerSet && !mqtt.grid_power_topic);
  const needsCurrent = $derived(!!mqtt && !!limits.stored && currentSet && (singlePhase
    ? !mqtt.grid_current_l1_topic
    : !(mqtt.grid_current_l1_topic && mqtt.grid_current_l2_topic && mqtt.grid_current_l3_topic)));
  // Nova does not know the meter's interval. The guide sets the delay to about three times it, so a shorter wait than a
  // third of the delay is likely shorter than the time between two values. A warning only: 0 stays valid.
  const shortRise = $derived.by(() => {
    const wait = settings.value('rise_filter_s');
    const delay = settings.value('refresh_delay_s');
    return wait != null && delay != null && wait >= 0 && wait * 3 < delay
      && invalid !== 'rise_filter_s' && invalid !== 'refresh_delay_s';
  });

  function reason(field: string) {
    if (refused) return t('shedding.need_number');
    if (field === 'power_limit_w' && enabled && !powerSet && !currentSet) return t('shedding.no_limit');
    const { min, max } = settings.saveError!.details;
    if (typeof min !== 'number' || typeof max !== 'number') return t('shedding.invalid');
    const scale = field === 'current_limit_a' ? 1000 : 1;
    return t('shedding.range', { min: number.format(min / scale), max: number.format(max / scale) });
  }

  function shown(field: keyof SheddingForm) {
    const value = settings.stored && toForm(settings.stored)[field];
    if (value == null) return t('shedding.none');
    if (field === 'enabled') return t(value ? 'shedding.on' : 'shedding.off');
    if (field === 'fallback') return t('shedding.fallback_' + value);
    return number.format(value as number);
  }

  async function submit(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
    event.preventDefault();
    if (disabled || settings.reading) return;
    const form = event.currentTarget;
    refused = (['power_limit_w', 'current_limit_a', 'refresh_delay_s', 'rise_filter_s'] as const).find(field => {
      const value = settings.value(field);
      return value == null ? field === 'refresh_delay_s' || field === 'rise_filter_s' : value < 0;
    });
    if (!refused) await settings.save();
    await tick();
    form.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
  }

  function edit<K extends keyof SheddingForm>(field: K, value: SheddingForm[K]) {
    refused = undefined;
    settings.edit(field, value);
  }

  // Load shedding is an option: while it is off its settings are hidden, so an unsaved edit of one
  // must not stay behind. The stored values are kept for the next time.
  function turn(on: boolean) {
    if (!on) for (const field of fields) if (field !== 'enabled') settings.useStored(field);
    edit('enabled', on);
  }
</script>

{#snippet extra(field: keyof SheddingForm)}
  {#if settings.changed(field)}
    <p role="status">{t('system.changed_on_unit', { value: shown(field) })}</p>
    <button type="button" {disabled} onclick={() => { refused = undefined; settings.useStored(field); }}
      aria-label={t('shedding.take_unit_value', { field: t('shedding.' + field) })}>{t('system.take_unit_value')}</button>
  {/if}
  {#if invalid === field}<p id={'shedding-' + field + '-error'} data-error role="status">{reason(field)}</p>{/if}
{/snippet}

{#snippet numeric(field: Numeric)}
  {@const id = 'shedding-' + field}
  {@const short = field === 'rise_filter_s' && shortRise}
  <label for={id}>{t('shedding.' + field)}</label>
  <input {id} type="number" step={field === 'current_limit_a' ? 0.001 : 1} min="0" inputmode="decimal" {disabled}
    value={settings.value(field) ?? ''} aria-invalid={invalid === field}
    aria-describedby={[id + '-hint', short && id + '-short', invalid === field && id + '-error'].filter(Boolean).join(' ')}
    oninput={event => edit(field, Number.isNaN(event.currentTarget.valueAsNumber) ? null : event.currentTarget.valueAsNumber)} />
  <small id={id + '-hint'}>{t('shedding.' + field + '_hint')}</small>
  {#if short}<p id={id + '-short'} data-notice role="status">{t('shedding.rise_filter_s_short')}</p>{/if}
  {@render extra(field)}
{/snippet}

{#snippet notice(text: string, href: string, link: string)}
  <p data-notice role="status">{t(text)} <a {href}>{t(link)}</a></p>
{/snippet}

<SheddingStatus {connection} {now} {singlePhase} />
{#if settings.stored}
  <InstallerForm novalidate onsubmit={submit}>
    <label class="check"><input type="checkbox" checked={enabled} {disabled} aria-invalid={invalid === 'enabled'}
      aria-describedby={invalid === 'enabled' ? 'shedding-enabled-hint shedding-enabled-error' : 'shedding-enabled-hint'}
      onchange={event => turn(event.currentTarget.checked)} />{t('shedding.enabled')}</label>
    <small id="shedding-enabled-hint">{t('shedding.enabled_hint')}</small>
    {@render extra('enabled')}
    {#if enabled}
      <small>{t('shedding.limits_hint')}</small>
      {#if mqtt && !mqtt.enabled}{@render notice('shedding.mqtt_off', '#mqtt', 'shedding.open_mqtt')}{/if}
      {@render numeric('power_limit_w')}
      {#if needsPower}{@render notice('shedding.needs_power', '#mqtt', 'shedding.open_mqtt')}{/if}
      {@render numeric('current_limit_a')}
      {#if needsCurrent}
        {@render notice(singlePhase ? 'shedding.needs_current' : 'shedding.needs_currents', '#mqtt', 'shedding.open_mqtt')}
      {/if}
      {@render numeric('refresh_delay_s')}
      <label for="shedding-fallback">{t('shedding.fallback')}</label>
      <select id="shedding-fallback" value={settings.value('fallback')} {disabled} aria-invalid={invalid === 'fallback'}
        aria-describedby={invalid === 'fallback' ? 'shedding-fallback-hint shedding-fallback-error' : 'shedding-fallback-hint'}
        onchange={event => edit('fallback', event.currentTarget.value as 'stop' | 'min')}>
        <option value="stop">{t('shedding.fallback_stop')}</option>
        <option value="min">{t('shedding.fallback_min')}</option>
      </select>
      <small id="shedding-fallback-hint">{t('shedding.fallback_hint')}</small>
      {@render extra('fallback')}
      {@render numeric('rise_filter_s')}
    {/if}
    {#if (enabled && limits.stored?.phases_defaulted) || settings.saveError?.code === 'limits_not_set'}
      {@render notice('shedding.limits_not_set', '#installer', 'shedding.open_installer')}
    {/if}
    {#if settings.readError}<p role="status">{t('system.read_failed')}</p>{/if}
    {#if settings.saveError?.code === 'image_not_confirmed'}
      <p data-error role="status">{t('shedding.not_confirmed')}</p>
    {:else if settings.saveError && settings.saveError.code !== 'limits_not_set' && !(fields as readonly string[]).includes(invalid ?? '')}
      <p data-error role="status">{t(installerWriteError(settings.saveError))}</p>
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
<style>
  .check { display: flex; align-items: center; gap: 10px; min-height: var(--target); }
  .check input { width: 22px; height: 22px; }
  select { box-sizing: border-box; width: 100%; min-height: var(--target); padding: 6px 12px; font: inherit; font-size: 16px; color: var(--ink); background: var(--paper); border: 1px solid var(--linestrong); border-radius: var(--radius); }
</style>
