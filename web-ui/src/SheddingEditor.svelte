<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerForm, { numberField, optionSwitch, resourceEnd, resourceLoading, selectField, unitValue }
    from './InstallerForm.svelte';
  import PageLink from './PageLink.svelte';
  import SheddingStatus from './SheddingStatus.svelte';
  import type { Topic } from './lib/help';
  import { getLocale, t } from './lib/i18n.svelte';
  import { hasSource, mqttMissing } from './lib/mqtt';
  import { createOptionForm } from './lib/option-form.svelte';
  import { neededInputs, toForm, type SheddingForm } from './lib/shedding';
  import { createMeter, createShedding } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const settings = createShedding(untrack(() => connection));
  // The phase count comes with `info`: only the configured meter values are read from another document.
  const phases = $derived(connection.info?.phases ?? 1);
  const meterRead = createMeter(untrack(() => connection));
  const meter = $derived(meterRead.document);

  type Numeric = 'power_limit_w' | 'current_limit_a' | 'refresh_delay_s' | 'rise_filter_s';
  const disabled = $derived(!connection.health.installerActions || settings.saving || !settings.stored);
  const form = createOptionForm<SheddingForm>(settings, () => disabled,
    ['enabled', 'power_limit_w', 'current_limit_a', 'refresh_delay_s', 'fallback', 'rise_filter_s'],
    { power_limit_w: 'optional', current_limit_a: 'optional', refresh_delay_s: 'required', rise_filter_s: 'required' },
    { current_limit_ma: ['current_limit_a', 1000] });
  const singlePhase = $derived(phases === 1);
  const invalid = $derived(form.invalid);
  const enabled = $derived(settings.value('enabled') === true);
  const powerSet = $derived(settings.value('power_limit_w') != null);
  const currentSet = $derived(settings.value('current_limit_a') != null);
  // From the typed limits, so that a missing value is named before the save.
  const missing = $derived(meter
    ? neededInputs(enabled, powerSet, currentSet, phases).filter(name => !hasSource(meter!, name))
    : []);
  const needsCurrent = $derived(missing.some(name => name !== 'grid_power'));

  function reason(field: string) {
    if (!form.refused && field === 'power_limit_w' && enabled && !powerSet && !currentSet) return t('shedding.no_limit');
    return form.reason();
  }

  function shown(field: keyof SheddingForm) {
    const value = settings.stored && toForm(settings.stored)[field];
    if (value == null) return t('shedding.none');
    if (field === 'enabled') return t(value ? 'shedding.on' : 'shedding.off');
    if (field === 'fallback') return t('shedding.fallback_' + value);
    // A stored value is given whole, not to a tenth.
    return value.toLocaleString(getLocale());
  }
</script>

{#snippet extra(field: keyof SheddingForm)}
  {@render unitValue('shedding-' + field, t('shedding.' + field), settings.changed(field) ? shown(field) : undefined,
    disabled, () => form.useStored(field), invalid === field ? reason(field) : undefined)}
{/snippet}

{#snippet numeric(field: Numeric, topic: Topic, hint = `shedding.${field}_hint`)}
  {@render numberField('shedding-' + field, topic, t('shedding.' + field), t(hint), settings.value(field), disabled,
    invalid === field, value => form.edit(field, value), field === 'current_limit_a' ? 0.001 : 1)}
  {@render extra(field)}
{/snippet}

{#snippet notice(text: string, to: 'mqtt' | 'measurements' | 'electrical', unsaved?: string)}
  <p data-notice role="status">{t(text)} <PageLink {to} dirty={to !== 'electrical' && settings.dirty} {unsaved} />{#if to !== 'electrical' && settings.dirty}{' ' + t('shedding.until_values')}{/if}</p>
{/snippet}

<SheddingStatus {connection} {now} {singlePhase} />
{#if settings.stored}
  <InstallerForm novalidate onsubmit={form.submit}>
    {@render optionSwitch('shedding-enabled', 'shedding', t('shedding.enabled'), t('shedding.enabled_hint'), enabled,
      disabled, invalid === 'enabled', form.turn)}
    {@render extra('enabled')}
    {#if enabled}
      <small>{t('shedding.limits_hint')}</small>
      {#if meter && mqttMissing(meter, neededInputs(enabled, powerSet, currentSet, phases))}{@render notice('shedding.mqtt_off', 'mqtt', 'link.save_first_mqtt')}{/if}
      {@render numeric('power_limit_w', 'power_limit')}
      {#if missing.includes('grid_power')}{@render notice('shedding.needs_power', 'measurements')}{/if}
      {@render numeric('current_limit_a', 'current_limit', singlePhase ? 'shedding.current_limit_a_hint_single' : undefined)}
      {#if needsCurrent}
        {@render notice(singlePhase ? 'shedding.needs_current' : 'shedding.needs_currents', 'measurements')}
      {/if}
      {@render numeric('refresh_delay_s', 'refresh_delay')}
      {@render selectField('shedding-fallback', 'fallback', t('shedding.fallback'), t('shedding.fallback_hint'),
        settings.value('fallback'), [['stop', t('shedding.fallback_stop')], ['min', t('shedding.fallback_min')]],
        disabled, invalid === 'fallback', value => form.edit('fallback', value as 'stop' | 'min'))}
      {@render extra('fallback')}
      {@render numeric('rise_filter_s', 'rise_filter')}
    {/if}
    {#if (enabled && connection.info?.phases === null) || settings.saveError?.code === 'limits_not_set'}
      {@render notice('shedding.limits_not_set', 'electrical')}
    {/if}
    {@render resourceEnd(settings, form.placed, disabled || settings.reading)}
  </InstallerForm>
{:else}
  {@render resourceLoading(!!settings.readError, connection.health.installerActions, () => settings.reread())}
{/if}
