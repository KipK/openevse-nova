<script lang="ts">
  import { untrack } from 'svelte';
  import { amount } from './Amount.svelte';
  import ControllerRows from './ControllerRows.svelte';
  import { selectField, unitValue } from './InstallerForm.svelte';
  import ResourceForm from './ResourceForm.svelte';
  import { hoursMinutes } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import { formatNumber, getLang, languageName, t } from './lib/i18n.svelte';
  import { languages } from './lib/prefs';
  import { createSystem } from './lib/system.svelte';

  // The page `display` of the API: the status LEDs of the Wi-Fi board, who writes on the two-line screen, and its type.
  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const light = createSystem(untrack(() => connection), undefined, 'led');
  const screen = createSystem(untrack(() => connection), undefined, 'display-text');
  // The screen has no Chinese, Japanese or Korean characters. Its other languages: the page's own is proposed, first.
  const onScreen = languages.filter(code => !['zh', 'ja', 'ko'].includes(code));
  const proposed = $derived(onScreen.find(code => code === getLang()) ?? 'en');
  const writers = $derived(['controller', proposed, ...onScreen.filter(code => code !== proposed)]);
  // A value of a newer image shows no choice, and is never sent back.
  const writer = $derived(writers.find(known => known === screen.value('display_text')));
  function writerName(value: string) {
    const code = onScreen.find(known => known === value);
    if (code) return languageName(code);
    return value === 'controller' ? t('installer.screen_controller') : value;
  }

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
</script>

<ResourceForm {connection} settings={light} name={t('installer.brightness_pct')}>
  {#snippet children(stored, disabled)}
    {#each rows as { field, stops, fine, shown, format } (field)}
      {@const label = t('installer.' + field)}
      {@render amount(label, stops, fine, shown(light.value(field)!), format, value => light.edit(field, value), disabled)}
      {@render unitValue(field, label, light.changed(field) ? format(shown(stored[field])) : undefined, disabled,
        () => light.useStored(field), undefined)}
    {/each}
    <p>{t('installer.light_hint')}</p>
  {/snippet}
</ResourceForm>

<section class="card">
  <ResourceForm {connection} settings={screen} name={t('installer.display_text')} ready={!!writer}>
    {#snippet children(stored, disabled)}
      {@render selectField('display-text', undefined, t('installer.display_text'), t('installer.display_text_hint'), writer ?? '',
        writers.map(value => [value, writerName(value)]), disabled, false,
        value => screen.edit('display_text', value))}
      {@render unitValue('display-text', t('installer.display_text'),
        screen.changed('display_text') ? writerName(stored.display_text) : undefined,
        disabled, () => screen.useStored('display_text'), undefined)}
      <!-- The charger lights its own text. -->
      {#if writer && writer !== 'controller'}
        {#if !onScreen.includes(getLang())}<p>{t('installer.screen_no_cjk')}</p>{/if}
        <label class="check"><input type="checkbox" checked={screen.value('off_at_rest')} {disabled}
          onchange={event => screen.edit('off_at_rest', event.currentTarget.checked)} />{t('installer.off_at_rest')}</label>
        {@render unitValue('off-at-rest', t('installer.off_at_rest'),
          screen.changed('off_at_rest') ? t(stored.off_at_rest ? 'shedding.on' : 'shedding.off') : undefined,
          disabled, () => screen.useStored('off_at_rest'), undefined)}
      {/if}
    {/snippet}
  </ResourceForm>
</section>

<ControllerRows {connection} part="/display" rows={['display_type']} />
