<script lang="ts">
  import { sunDecides } from './lib/solar';
  import { tick, untrack } from 'svelte';
  import { amount } from './Amount.svelte';
  import Help from './Help.svelte';
  import InstallerForm, { saveButton } from './InstallerForm.svelte';
  import PageLink from './PageLink.svelte';
  import Source from './Source.svelte';
  import { formatDuration } from './lib/charge';
  import { createEditor } from './lib/editor.svelte';
  import { formatNumber, t } from './lib/i18n.svelte';
  import { hasSource, hasTopic, placeRows, quantities, savedKey, toTopics, unitKey, type MeasurementsDocument, type Quantity } from './lib/mqtt';
  import { neededInputs, type SheddingInput } from './lib/shedding';
  import { solarInputs } from './lib/solar';
  import { createShedding, createSolar, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const editor = createEditor<MeasurementsDocument, ReturnType<typeof toTopics>>(untrack(() => connection),
    '/api/v1/installer/measurements', toTopics, form => form, () => connection.confirmSave('measurements'));
  // The stored load shedding limits, solar settings and phase count (from `info`) place the rows.
  const shedding = createShedding(untrack(() => connection));
  const solar = createSolar(untrack(() => connection));
  const phases = $derived(connection.info?.phases ?? 1);
  const doc = $derived(editor.view.doc);
  const form = $derived(editor.view.form);
  const disabled = $derived(editor.disabled);
  const saveError = $derived(editor.view.saveError);
  // Rows are not shown before all of them answered, so that none moves under the installer's finger.
  const ready = $derived([shedding, solar].every(read => !!read.stored || !!read.readError));
  const singlePhase = $derived(phases === 1);
  const needed: readonly Quantity[] = $derived(shedding.stored ? neededInputs(shedding.stored.enabled,
    shedding.stored.power_limit_w !== null, shedding.stored.current_limit_ma !== null, phases) : []);
  const sun = $derived(solarInputs(solar.stored));
  // Without the settings that place them, or after their loss, every row is shown. Rows unfolded for a failed read stay
  // so while the page is open: folding them after a later success could move a field being typed in.
  let readFailed = $state(false);
  $effect(() => { if (ready && (!shedding.stored || !solar.stored)) readFailed = true; });
  const rows = $derived(doc && placeRows(doc, [...needed, ...sun.shown], singlePhase, connection.lost.measurements || readFailed));
  const sheddingOn = $derived(!!connection.latest?.shedding && connection.latest.shedding.state !== 'off');
  const solarMode = $derived(!!connection.latest && sunDecides(connection.latest));
  const warnings = $derived([sheddingOn && 'measurement-warning', solarMode && 'measurement-solar-warning']
    .filter(Boolean).join(' ') || undefined);
  const invalid = $derived(saveError?.code === 'invalid_field' ? String(saveError.details.field) : undefined);
  // A refusal that no row carries is said beside the save button.
  const unplaced = $derived(!!saveError && ![...rows?.shown ?? [], ...rows?.folded ?? []].some(quantity => invalid === quantity + '_topic'));
  let open = $state(false);

  const name = (quantity: Quantity) =>
    t(quantity === 'grid_current_l1' && singlePhase ? 'shedding.phase_current' : 'mqtt.' + quantity);
  // Grid and battery power are said with their direction and never with a minus sign.
  const directions: Partial<Record<Quantity, [string, string]>> = {
    grid_power: ['measurements.takes', 'measurements.sends'], battery_power: ['measurements.supplies', 'measurements.charging'],
  };
  function value(quantity: Quantity, milli: number) {
    // A small power keeps its decimal: a meter in kW.
    const power = !!directions[quantity];
    const shown = power ? Math.abs(milli) / 1000 : milli / 1000;
    const text = t(unitKey[quantity], { value: formatNumber(power && shown >= 10 ? Math.round(shown) : shown) });
    return power && milli ? t(directions[quantity]![milli > 0 ? 0 : 1], { value: text }) : text;
  }

  const delays = Array.from({ length: 51 }, (_, index) => index + 10);

  function latest(quantity: Quantity) {
    if (!hasSource(doc!, quantity)) return t('shedding.input.missing');
    const reading = doc!.readings[quantity];
    const http = doc!.http_inputs.includes(quantity);
    if (!reading && http) return t('source.silent');
    if (!reading) return t('measurements.nothing') + (doc!.mqtt_state === 'connected' && !form!.http_inputs.includes(quantity) ? ' ' + t('measurements.ignored') : '');
    const overrun = quantity === 'grid_overrun';
    const what = reading.value_milli === undefined ? t(overrun && reading.error === 'not_a_number' ? 'shedding.input.error' : 'mqtt.reading.' + reading.error)
      : overrun ? t(reading.value_milli ? 'details.yes' : 'details.no') : value(quantity, reading.value_milli);
    return `${what} · ${t('mqtt.age', { duration: formatDuration((reading.age_ms + connection.elapsed(now, editor.view.docAtMs)) / 1000) })}`;
  }

  function usedBy(quantity: Quantity) {
    const shed = needed.includes(quantity);
    if (!sun.used.includes(quantity)) return shed ? 'measurements.used' : null;
    return shed ? 'measurements.used_both' : 'measurements.used_solar';
  }

  // Only load shedding knows when a value is too old or impossible, for example 12,000 A from a meter in mA.
  function problem(quantity: Quantity) {
    if (doc!.readings[quantity]?.value_milli === undefined) return undefined;
    const inputs: Partial<Record<Quantity, SheddingInput>> | undefined = connection.latest?.shedding?.inputs;
    const status = inputs?.[quantity]?.status;
    return status === 'stale' || status === 'error' ? status : undefined;
  }

  const units: Record<string, string> = { 'unit.watts': 'W', 'unit.amps': 'A', 'unit.voltage': 'V' };
  const overHttp = (quantity: Quantity, http: boolean) => {
    form!.http_inputs = quantities.filter(other => other === quantity ? http : form!.http_inputs.includes(other));
  };

  async function submit(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
    event.preventDefault();
    const target = event.currentTarget;
    open = false;
    await editor.submit();
    // A refused row may be in the fold.
    if (rows?.folded.some(quantity => invalid === quantity + '_topic')) open = true;
    await tick();
    target.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
  }
</script>

{#snippet delay()}
      {@render amount(t('measurements.overrun_delay'), delays, 1, form!.grid_overrun_delay_s,
        value => t('unit.seconds', { value }), value => form!.grid_overrun_delay_s = value, disabled)}
      <small>{t('measurements.overrun_delay_hint')}</small>
{/snippet}

{#snippet row(quantity: Quantity)}
  {@const id = 'measurement-' + quantity}
  {@const field = `${quantity}_topic` as const}
  {@const fault = problem(quantity)}
  {@const used = usedBy(quantity)}
  <!-- The three current rows share one text. -->
  {@const topic = quantity.replace(/_l\d/, '') as
    'grid_power' | 'grid_voltage' | 'grid_current' | 'grid_power_limit' | 'battery_power' | 'solar_power' | 'grid_overrun'}
  {@const overrun = quantity === 'grid_overrun'}
  {@const unit = overrun ? 'true/false/null' : units[unitKey[quantity]]!}
  {@const http = form!.http_inputs.includes(quantity)}
  <div class="row">
    <div class="with-help">
      <h3 {id}>{name(quantity)}</h3>
      <Help {topic} label={name(quantity)} />
    </div>
    <div>
      {latest(quantity)}
      {#if fault}<strong>{t(fault === 'stale' ? 'shedding.input.stale' : 'measurements.refused')}</strong>{/if}
      {#if doc!.readings[quantity]?.retained}<br /><small>{t('mqtt.retained_marker')}</small>{/if}
    </div>
    {#if used}<strong>{t(used)}</strong>{/if}
    <small id={id + '-hint'}>{t(quantity === 'grid_power_limit' && http
      ? 'source.hint_limit' : overrun && http ? 'source.hint_overrun' : 'measurements.hint.' + topic)}</small>
    <Source {id} kind="measurements" field={overrun ? quantity : quantity + '_' + unit.toLowerCase()} {unit}
      hint={id + '-hint'} {disabled} saved={editor.view.saved} {http}
      bind:topic={form![field]} invalid={invalid === field} setHttp={on => overHttp(quantity, on)} chosen={overrun ? delay : undefined} />
  </div>
{/snippet}

{#if form && doc && rows && ready}
  <InstallerForm onsubmit={submit}>
    {#if connection.lost.measurements}<p data-notice role="status">{t('lost.measurements')}</p>{/if}
    {#if doc.mqtt_state !== 'connected' && hasTopic(form, quantities)}
      <p data-notice role="status">{t(doc.mqtt_state === 'disabled' ? 'measurements.mqtt_off' : 'measurements.not_connected')}
        <PageLink to="mqtt" dirty={editor.dirty} unsaved={doc.mqtt_state === 'disabled' ? 'link.save_first_mqtt' : undefined} /></p>
    {/if}
    {#if editor.view.readError}<p role="status">{t('system.read_failed')}</p>{/if}
    <p>{t('measurements.intro')}</p>
    {#if form.http_inputs.length}<p>{t('source.token')} <PageLink to="access" dirty={editor.dirty} /></p>{/if}
    <div class="with-help">
      <h2>{t('measurements.group')}</h2>
      <Help topic="measurements" label={t('nav.measurements')} />
    </div>
    {#each rows.shown as quantity (quantity)}{@render row(quantity)}{/each}
    {#if rows.folded.length}
      <details {open}>
        <summary>{t('measurements.others', { names: rows.folded.map(name).join(', ') })}</summary>
        {#each rows.folded as quantity (quantity)}{@render row(quantity)}{/each}
      </details>
    {/if}
    <div class="with-help">
      <label class="check"><input type="checkbox" bind:checked={form.use_retained} {disabled} aria-describedby="measurement-retained-hint" />{t('mqtt.use_retained')}</label>
      <Help topic="use_retained" label={t('mqtt.use_retained')} />
    </div>
    <small id="measurement-retained-hint">{t('mqtt.use_retained_hint')}</small>
    {#if unplaced}<p role="status">{t(installerWriteError(saveError!), { count: Number(saveError!.details.over_bytes) })}</p>{/if}
    {#if editor.view.saved}<p role="status">{t(savedKey(doc, quantities))}</p>{/if}
    {#if !connection.lost.measurements && connection.lost.connection}
      <p data-notice role="status">{t('lost.connection_too')} <PageLink to="mqtt" dirty={editor.dirty} /></p>
    {/if}
    {#if sheddingOn}<p id="measurement-warning" data-notice>{t('mqtt.shedding_save_warning')}</p>{/if}
    {#if solarMode}<p id="measurement-solar-warning" data-notice>{t('mqtt.solar_save_warning')}</p>{/if}
    {@render saveButton(disabled, editor.view.saving, warnings)}
  </InstallerForm>
{:else}
  <p role="status">{t(editor.view.readError ? 'system.read_failed' : 'app.loading')}</p>
  {#if editor.view.readError}<button type="button" disabled={!editor.online} onclick={() => { editor.view.readError = false; }}>{t('setup.try_again')}</button>{/if}
{/if}

<style>
  h2, h3 { margin: 0; font-size: 1.06rem; }
  .with-help { margin-top: 9px; }
  .row { display: grid; gap: 6px; border-top: 1px solid var(--line); }
  summary { cursor: pointer; min-height: var(--target); align-content: center; }
</style>
