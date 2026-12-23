<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerForm, { numberField, optionSwitch, resourceEnd, resourceLoading, selectField, unitValue }
    from './InstallerForm.svelte';
  import PageLink from './PageLink.svelte';
  import type { Topic } from './lib/help';
  import { t, formatNumber } from './lib/i18n.svelte';
  import type { Quantity } from './lib/mqtt';
  import { createOptionForm } from './lib/option-form.svelte';
  import { solarInputs, type SolarForm } from './lib/solar';
  import { createLimits, createMeter, createSolar } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const settings = createSolar(untrack(() => connection));
  const limits = createLimits(untrack(() => connection));
  const meterRead = createMeter(untrack(() => connection));
  const meter = $derived(meterRead.document);

  // Power that 6 A needs on one phase at 230 V.
  const MIN_PHASE_W = 1380;
  const names = { enabled: 'solar.enabled', reference: 'solar.reference', battery: 'solar.battery',
    accepted_grid_power_w: 'solar.accepted_grid_power_w', hold_s: 'solar.hold_s',
    refresh_delay_s: 'shedding.refresh_delay_s' } as const;
  type Numeric = 'accepted_grid_power_w' | 'hold_s' | 'refresh_delay_s';

  const disabled = $derived(!connection.health.installerActions || settings.saving || !settings.stored);
  const form = createOptionForm<SolarForm>(settings, () => disabled,
    ['enabled', 'reference', 'battery', 'accepted_grid_power_w', 'hold_s', 'refresh_delay_s'],
    { accepted_grid_power_w: 'required', hold_s: 'required', refresh_delay_s: 'required' });
  const invalid = $derived(form.invalid);
  const enabled = $derived(settings.value('enabled') === true);
  const reference = $derived(settings.value('reference'));
  const battery = $derived(settings.value('battery'));
  const grid = $derived(reference === 'grid');
  // Battery first keeps an export instead of accepting an import.
  const accepts = $derived(!grid || battery !== 'battery_first');
  const phases = $derived(limits.stored?.phases);
  const chargesWithoutSun = $derived(accepts
    && (settings.value('accepted_grid_power_w') ?? 0) >= MIN_PHASE_W * (phases ?? 1));
  // From the typed settings, so that a missing value is named before the save.
  const inputs = $derived(solarInputs(reference && battery ? { enabled, reference, battery } : undefined));
  const stored = $derived(settings.stored?.enabled);

  /** A hidden setting keeps its stored value: a draft of it must not block the save or be refused unseen. */
  function submit(event: Parameters<typeof form.submit>[0]) {
    if (!accepts) settings.useStored('accepted_grid_power_w');
    if (!grid) settings.useStored('battery');
    return form.submit(event);
  }

  function shown(field: keyof SolarForm) {
    const value = settings.stored?.[field];
    if (typeof value === 'boolean') return t(value ? 'shedding.on' : 'shedding.off');
    return typeof value === 'number' ? formatNumber(value) : t(`solar.${field}_${value}`);
  }

  // The sentence of a live reading, when it is positive and when it is negative.
  const sentences = {
    grid_power: ['solar.from_grid', 'solar.to_grid'],
    battery_power: ['solar.supplying', 'solar.charging'],
    solar_power: ['solar.for_car', 'solar.for_car'],
  } as const;

  /** The live reading of one input in words. Grid and battery power have a direction and never a minus sign. */
  function live(quantity: keyof typeof sentences) {
    const watts = connection.latest?.solar?.[`${quantity}_w`];
    if (watts == null) return null;
    const value = t('unit.watts', { value: formatNumber(quantity === 'solar_power' ? watts : Math.abs(watts)) });
    const key = sentences[quantity][watts < 0 ? 1 : 0];
    return t('solar.now', { what: t(key, { value }) });
  }
</script>

{#snippet extra(field: keyof SolarForm)}
  {@render unitValue('solar-' + field, t(names[field]), settings.changed(field) ? shown(field) : undefined,
    disabled, () => form.useStored(field), invalid === field ? form.reason() : undefined)}
{/snippet}

{#snippet numeric(field: Numeric, topic: Topic)}
  {@render numberField('solar-' + field, topic, t(names[field]), t(`solar.${field}_hint`), settings.value(field),
    disabled, invalid === field, value => form.edit(field, value))}
  {@render extra(field)}
{/snippet}

{#snippet measurements(text: string)}
  <p data-notice role="status">{text} <PageLink to="measurements" dirty={settings.dirty} /></p>
{/snippet}

<!-- What one input reads, or what is missing for it. -->
{#snippet input(quantity: 'grid_power' | 'battery_power' | 'solar_power')}
  {@const name = t('mqtt.' + quantity)}
  {#if meter && !meter[`${quantity}_topic`]}
    {#if inputs.used.includes(quantity)}{@render measurements(t('solar.needs', { name }))}{/if}
  {:else if stored && connection.health.layer === 'charger'}
    {@const sentence = live(quantity)}
    {#if sentence}<p>{sentence}</p>{:else}{@render measurements(t('solar.no_value', { name }))}{/if}
  {/if}
{/snippet}

{#if settings.stored}
  <InstallerForm novalidate onsubmit={submit}>
    {@render optionSwitch('solar-enabled', 'solar', t('solar.enabled'), t('solar.enabled_hint'), enabled, disabled,
      invalid === 'enabled', form.turn)}
    {@render extra('enabled')}
    {#if (!enabled && stored && connection.latest?.mode === 'solar') || settings.saveError?.code === 'solar_mode_active'}
      <p data-notice role="status">{t('solar.mode_active')}</p>
    {/if}
    {#if enabled}
      {#if meter?.mqtt_state === 'disabled'}
        <p data-notice role="status">{t('shedding.mqtt_off')} <PageLink to="mqtt" dirty={settings.dirty} unsaved="link.save_first_mqtt" /></p>
      {/if}
      {@render selectField('solar-reference', 'solar_reference', t(names.reference), t(`solar.reference_${reference}_hint`),
        reference, [['grid', t('solar.reference_grid')], ['solar_power', t('solar.reference_solar_power')]], disabled,
        invalid === 'reference', value => form.edit('reference', value as SolarForm['reference']))}
      {@render extra('reference')}
      {#if phases === 3}<p data-notice role="status">{t('solar.three_phases')}</p>{/if}
      {@render input(grid ? 'grid_power' : 'solar_power')}
      {#if grid}
        {#if stored}<small>{t('solar.compare')}</small>{/if}
        {@render selectField('solar-battery', 'home_battery', t(names.battery),
          battery === 'none' ? undefined : t(`solar.battery_${battery}_hint`), battery,
          [['none', t('solar.battery_none')], ['battery_first', t('solar.battery_battery_first')],
            ['car_first', t('solar.battery_car_first')]], disabled, invalid === 'battery',
          value => form.edit('battery', value as SolarForm['battery']))}
        {@render extra('battery')}
        {#if battery !== 'none'}{@render input('battery_power')}{/if}
      {/if}
      {#if accepts}
        {@render numeric('accepted_grid_power_w', 'accepted_grid_power')}
        {#if chargesWithoutSun}<p data-notice role="status">{t('solar.no_sun_needed')}</p>{/if}
      {/if}
      {@render numeric('hold_s', 'solar_hold')}
      {@render numeric('refresh_delay_s', 'refresh_delay')}
    {/if}
    {#if (enabled && limits.stored?.phases_defaulted) || settings.saveError?.code === 'limits_not_set'}
      <p data-notice role="status">{t('shedding.limits_not_set')} <PageLink to="installer" dirty={false} /></p>
    {/if}
    {@render resourceEnd(settings, form.placed, disabled || settings.reading)}
  </InstallerForm>
{:else}
  {@render resourceLoading(!!settings.readError, connection.health.installerActions, () => settings.reread())}
{/if}
