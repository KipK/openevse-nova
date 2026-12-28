<script lang="ts">
  import { untrack } from 'svelte';
  import { amount } from './Amount.svelte';
  import InstallerForm, { resourceEnd, resourceLoading } from './InstallerForm.svelte';
  import { hoursMinutes } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import { formatNumber, t } from './lib/i18n.svelte';
  import { createSystem } from './lib/system.svelte';

  // The status LEDs of the Wi-Fi board (page `display` of the API).
  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const light = createSystem(untrack(() => connection), undefined, 'led');
  const disabled = $derived(!connection.health.installerActions || light.saving);

  const percents = Array.from({ length: 21 }, (_, index) => index * 5);
  // Seconds, in whole minutes only: closer stops for the short times.
  const delays = [1, 2, 3, 4, 5, 6, 8, 10, 12, 15, 20, 25, 30, 40, 50, 60].map(minutes => minutes * 60);
  const percent = (value: number) => t('unit.percent', { value: formatNumber(value) });
  /** A delay set elsewhere may hold part of a minute: it shows as the nearest one, and is sent back as it is. */
  const minutes = (seconds: number) => Math.max(1, Math.round(seconds / 60)) * 60;

  const rows = [
    { field: 'brightness_pct', stops: percents, fine: 1, shown: Number, format: percent },
    { field: 'rest_brightness_pct', stops: percents, fine: 1, shown: Number, format: percent },
    { field: 'rest_delay_s', stops: delays, fine: 60, shown: minutes, format: hoursMinutes },
  ] as const;

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!disabled && !light.reading) void light.save();
  }
</script>

{#if light.stored}
  <InstallerForm onsubmit={submit}>
    {#each rows as { field, stops, fine, shown, format } (field)}
      {@const label = t('installer.' + field)}
      {@render amount(label, stops, fine, shown(light.value(field)!), format, value => light.edit(field, value), disabled)}
      {#if light.changed(field)}
        <p role="status">{t('system.changed_on_unit', { value: format(shown(light.stored![field])) })}</p>
        <button type="button" {disabled} aria-label={t('shedding.take_unit_value', { field: label })}
          onclick={() => light.useStored(field)}>{t('system.take_unit_value')}</button>
      {/if}
    {/each}
    <p>{t('installer.light_hint')}</p>
    {@render resourceEnd(light, false, disabled || light.reading)}
  </InstallerForm>
{:else}
  {@render resourceLoading(!!light.readError, connection.health.installerActions, () => light.reread())}
{/if}
