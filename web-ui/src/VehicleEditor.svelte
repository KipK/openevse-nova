<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Help from './Help.svelte';
  import InstallerForm, { optionSwitch, saveButton, unitValue } from './InstallerForm.svelte';
  import PageLink from './PageLink.svelte';
  import Source from './Source.svelte';
  import ResourceForm from './ResourceForm.svelte';
  import { formatDuration } from './lib/charge';
  import { createEditor } from './lib/editor.svelte';
  import { formatNumber, t } from './lib/i18n.svelte';
  import { hasTopic, quantities, savedKey } from './lib/mqtt';
  import { createMeter, createSystem, installerWriteError } from './lib/system.svelte';
  import { toVehicleSettings, vehicleInputs, type VehicleDocument, type VehicleInput } from './lib/vehicle';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const wake = createSystem(untrack(() => connection), undefined, 'wake');
  const editor = createEditor<VehicleDocument, ReturnType<typeof toVehicleSettings>>(untrack(() => connection),
    '/api/v1/installer/vehicle', toVehicleSettings, form => form, () => {});
  const doc = $derived(editor.view.doc);
  const form = $derived(editor.view.form);
  const disabled = $derived(editor.disabled);
  const saveError = $derived(editor.view.saveError);
  const invalid = $derived(saveError?.code === 'invalid_field' ? String(saveError.details.field) : undefined);
  // A refusal that no field carries is said beside the save button.
  const unplaced = $derived(!!saveError && !['range_unit', ...vehicleInputs.map(input => `${input}_topic`)].includes(invalid ?? ''));
  const sheddingOn = $derived(!!connection.latest?.shedding && connection.latest.shedding.state !== 'off');
  // A save ends the MQTT session: it delays the meter only if a measurement comes that way. Unknown without a
  // session, which the measurements need when their pages are closed.
  const meterRead = createMeter(untrack(() => connection), () => sheddingOn && connection.installer.unlocked);
  const meter = $derived(meterRead.document);
  const warns = $derived(sheddingOn && doc?.mqtt_state !== 'disabled' && (!meter || hasTopic(meter, quantities)));
  // The highest value Nova uses, by field.
  const highest: Record<VehicleInput, number> = { soc: 100, range: 2000, charge_time_left: 604800, charge_limit: 100 };

  function latest(input: VehicleInput) {
    const http = doc!.http_inputs.includes(input);
    if (!http && !doc![`${input}_topic`]) return t('shedding.input.missing');
    const reading = doc!.readings[input];
    if (!reading) return t(http ? 'source.silent' : 'measurements.nothing');
    const number = reading.value_milli === undefined ? null : reading.value_milli / 1000;
    const unit = input === 'range' ? 'unit.' + doc!.range_unit : input === 'charge_time_left' ? 'unit.seconds' : 'unit.percent';
    const what = number === null ? t('mqtt.reading.' + reading.error)
      : number < 0 || number > highest[input] ? t('mqtt.reading.out_of_range') : t(unit, { value: formatNumber(number) });
    return `${what} · ${t('mqtt.age', { duration: formatDuration((reading.age_ms + connection.elapsed(now, editor.view.docAtMs)) / 1000) })}`;
  }

  // As in the name of the field a sender reports.
  const fieldUnit = (input: VehicleInput) => input === 'range' ? form!.range_unit : input === 'charge_time_left' ? 's' : 'pct';
  const overHttp = (input: VehicleInput, http: boolean) => {
    form!.http_inputs = vehicleInputs.filter(other => other === input ? http : form!.http_inputs.includes(other));
  };

  async function submit(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
    event.preventDefault();
    const target = event.currentTarget;
    await editor.submit();
    await tick();
    target.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
  }
</script>

<section class="card">
  <ResourceForm {connection} settings={wake} name={t('vehicle.wake_vehicle')}>
    {#snippet children(stored, disabled)}
      {#each ['wake_vehicle', 'short_charge', 'manual_start'] as const as field (field)}
        {@const label = t('vehicle.' + field)}
        {@render optionSwitch(field, 'wake', label, t(`vehicle.${field}_hint`), wake.value(field)!, disabled, false,
          on => wake.edit(field, on))}
        {@render unitValue(field, label, wake.changed(field) ? t(stored[field] ? 'shedding.on' : 'shedding.off') : undefined,
          disabled, () => wake.useStored(field), undefined)}
      {/each}
    {/snippet}
  </ResourceForm>
</section>

{#if form && doc}
  <InstallerForm onsubmit={submit}>
    {#if doc.mqtt_state !== 'connected' && hasTopic(form, vehicleInputs)}
      <p data-notice role="status">{t(doc.mqtt_state === 'disabled' ? 'measurements.mqtt_off' : 'measurements.not_connected')}
        <PageLink to="mqtt" dirty={editor.dirty || wake.dirty} unsaved={doc.mqtt_state === 'disabled' ? 'link.save_first_mqtt' : undefined} /></p>
    {/if}
    {#if editor.view.readError}<p role="status">{t('system.read_failed')}</p>{/if}
    <div class="with-help">
      <p>{t('vehicle.intro')}</p>
      <Help topic="vehicle" label={t('nav.vehicle')} />
    </div>
    {#if form.http_inputs.length}<p>{t('source.token')} <PageLink to="access" dirty={editor.dirty || wake.dirty} /></p>{/if}
    {#each vehicleInputs as input (input)}
      {@const id = 'vehicle-' + input}
      {@const unit = fieldUnit(input)}
      {@const http = form.http_inputs.includes(input)}
      {@const field = `${input}_topic` as const}
      <div class="row">
        <h2 {id}>{t(input === 'range' ? 'limit.range' : 'vehicle.' + input)}</h2>
        <div>
          {latest(input)}
          {#if doc.refused.includes(field)}<strong>{t('vehicle.refused')}</strong>{/if}
          {#if doc.readings[input]?.retained}<br /><small>{t('mqtt.retained_marker')}</small>{/if}
        </div>
        <Source {id} kind="vehicle" field="{input}_{unit}" unit={unit === 'pct' ? '%' : unit}
          {disabled} saved={editor.view.saved} {http} bind:topic={form[field]}
          invalid={invalid === field} setHttp={on => overHttp(input, on)} />
        {#if input === 'range' && (form.range_topic || http)}
          <label for="vehicle-unit">{t('vehicle.unit')}</label>
          <select id="vehicle-unit" bind:value={form.range_unit} {disabled} aria-invalid={invalid === 'range_unit'}>
            {#each ['km', 'mi'] as unit (unit)}<option value={unit}>{unit}</option>{/each}
          </select>
        {/if}
      </div>
    {/each}
    {#if unplaced}<p role="status">{t(installerWriteError(saveError!))}</p>{/if}
    {#if editor.view.saved}<p role="status">{t(savedKey(doc, vehicleInputs))}</p>{/if}
    {#if warns}<p id="vehicle-warning" data-notice>{t('vehicle.shedding_save_warning')}</p>{/if}
    {@render saveButton(disabled, editor.view.saving, warns ? 'vehicle-warning' : undefined)}
  </InstallerForm>
{:else}
  <p role="status">{t(editor.view.readError ? 'system.read_failed' : 'app.loading')}</p>
  {#if editor.view.readError}<button type="button" disabled={!editor.online} onclick={() => { editor.view.readError = false; }}>{t('setup.try_again')}</button>{/if}
{/if}

<style>
  h2 { margin: 0; font-size: 1.06rem; }
  .row { display: grid; gap: 6px; border-top: 1px solid var(--line); padding-top: 9px; }
</style>
