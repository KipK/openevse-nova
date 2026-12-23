<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Help from './Help.svelte';
  import InstallerForm from './InstallerForm.svelte';
  import PageLink from './PageLink.svelte';
  import SheddingStatus from './SheddingStatus.svelte';
  import type { Topic } from './lib/help';
  import { getLang, t } from './lib/i18n.svelte';
  import type { MeasurementsDocument } from './lib/mqtt';
  import { neededInputs, toForm, type SheddingForm } from './lib/shedding';
  import { createLimits, createShedding, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const settings = createShedding(untrack(() => connection));
  // Only the phase count and the configured meter values are read from the two other documents.
  const limits = createLimits(untrack(() => connection));
  let meter = $state.raw<MeasurementsDocument>();
  let meterAsked = false;

  $effect(() => {
    if (meterAsked || !connection.health.installerActions || !connection.installer.unlocked) return;
    meterAsked = true;
    untrack(() => connection.api.installer<MeasurementsDocument>('GET', '/api/v1/installer/measurements'))
      .then(document => { meter = document; })
      // Without it only the notices about measurements are missing.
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
  // From the typed limits, so that a missing value is named before the save.
  const missing = $derived(meter
    ? neededInputs(enabled, powerSet, currentSet, limits.stored?.phases).filter(name => !meter![`${name}_topic`])
    : []);
  const needsCurrent = $derived(missing.some(name => name !== 'grid_power'));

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

{#snippet numeric(field: Numeric, topic: Topic, hint = `shedding.${field}_hint`)}
  {@const id = 'shedding-' + field}
  <div class="with-help">
    <label for={id}>{t('shedding.' + field)}</label>
    <Help {topic} label={t('shedding.' + field)} />
  </div>
  <input {id} type="number" step={field === 'current_limit_a' ? 0.001 : 1} min="0" inputmode="decimal" {disabled}
    value={settings.value(field) ?? ''} aria-invalid={invalid === field}
    aria-describedby={invalid === field ? `${id}-hint ${id}-error` : id + '-hint'}
    oninput={event => edit(field, Number.isNaN(event.currentTarget.valueAsNumber) ? null : event.currentTarget.valueAsNumber)} />
  <small id={id + '-hint'}>{t(hint)}</small>
  {@render extra(field)}
{/snippet}

{#snippet notice(text: string, to: 'mqtt' | 'measurements' | 'installer', unsaved?: string)}
  <p data-notice role="status">{t(text)} <PageLink {to} dirty={to !== 'installer' && settings.dirty} {unsaved} />{#if to !== 'installer' && settings.dirty}{' ' + t('shedding.until_values')}{/if}</p>
{/snippet}

<SheddingStatus {connection} {now} {singlePhase} />
{#if settings.stored}
  <InstallerForm novalidate onsubmit={submit}>
    <div class="with-help">
      <label class="check"><input type="checkbox" checked={enabled} {disabled} aria-invalid={invalid === 'enabled'}
        aria-describedby={invalid === 'enabled' ? 'shedding-enabled-hint shedding-enabled-error' : 'shedding-enabled-hint'}
        onchange={event => turn(event.currentTarget.checked)} />{t('shedding.enabled')}</label>
      <Help topic="shedding" label={t('shedding.enabled')} />
    </div>
    <small id="shedding-enabled-hint">{t('shedding.enabled_hint')}</small>
    {@render extra('enabled')}
    {#if enabled}
      <small>{t('shedding.limits_hint')}</small>
      {#if meter?.mqtt_state === 'disabled'}{@render notice('shedding.mqtt_off', 'mqtt', 'link.save_first_mqtt')}{/if}
      {@render numeric('power_limit_w', 'power_limit')}
      {#if missing.includes('grid_power')}{@render notice('shedding.needs_power', 'measurements')}{/if}
      {@render numeric('current_limit_a', 'current_limit', singlePhase ? 'shedding.current_limit_a_hint_single' : undefined)}
      {#if needsCurrent}
        {@render notice(singlePhase ? 'shedding.needs_current' : 'shedding.needs_currents', 'measurements')}
      {/if}
      {@render numeric('refresh_delay_s', 'refresh_delay')}
      <div class="with-help">
        <label for="shedding-fallback">{t('shedding.fallback')}</label>
        <Help topic="fallback" label={t('shedding.fallback')} />
      </div>
      <select id="shedding-fallback" value={settings.value('fallback')} {disabled} aria-invalid={invalid === 'fallback'}
        aria-describedby={invalid === 'fallback' ? 'shedding-fallback-hint shedding-fallback-error' : 'shedding-fallback-hint'}
        onchange={event => edit('fallback', event.currentTarget.value as 'stop' | 'min')}>
        <option value="stop">{t('shedding.fallback_stop')}</option>
        <option value="min">{t('shedding.fallback_min')}</option>
      </select>
      <small id="shedding-fallback-hint">{t('shedding.fallback_hint')}</small>
      {@render extra('fallback')}
      {@render numeric('rise_filter_s', 'rise_filter')}
    {/if}
    {#if (enabled && limits.stored?.phases_defaulted) || settings.saveError?.code === 'limits_not_set'}
      {@render notice('shedding.limits_not_set', 'installer')}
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
