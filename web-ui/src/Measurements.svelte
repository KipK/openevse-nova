<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Help from './Help.svelte';
  import InstallerForm from './InstallerForm.svelte';
  import PageLink from './PageLink.svelte';
  import { formatDuration } from './lib/charge';
  import { createEditor } from './lib/editor.svelte';
  import { getLang, t } from './lib/i18n.svelte';
  import { placeRows, toTopics, unitKey, type MeasurementsDocument, type Quantity } from './lib/mqtt';
  import { neededInputs, type SheddingInput } from './lib/shedding';
  import { createLimits, createShedding, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const editor = createEditor<MeasurementsDocument, ReturnType<typeof toTopics>>(untrack(() => connection),
    '/api/v1/installer/measurements', toTopics, form => form, () => connection.confirmSave('measurements'));
  // The stored load shedding limits and phase count place the rows.
  const shedding = createShedding(untrack(() => connection));
  const limits = createLimits(untrack(() => connection));
  const doc = $derived(editor.view.doc);
  const form = $derived(editor.view.form);
  const disabled = $derived(editor.disabled);
  const saveError = $derived(editor.view.saveError);
  // Rows are not shown before all three answered, so that none moves under the installer's finger.
  const ready = $derived((!!shedding.stored || !!shedding.readError) && (!!limits.stored || !!limits.readError));
  const singlePhase = $derived(limits.stored?.phases === 1);
  const needed: readonly Quantity[] = $derived(shedding.stored ? neededInputs(shedding.stored.enabled,
    shedding.stored.power_limit_w !== null, shedding.stored.current_limit_ma !== null, limits.stored?.phases) : []);
  // Without the settings that place them, or after their loss, every row is shown. Rows unfolded for a failed read stay
  // so while the page is open: folding them after a later success could move a field being typed in.
  let readFailed = $state(false);
  $effect(() => { if (ready && (!shedding.stored || !limits.stored)) readFailed = true; });
  const rows = $derived(doc && placeRows(doc, needed, singlePhase, connection.lost.measurements || readFailed));
  const sheddingOn = $derived(!!connection.latest?.shedding && connection.latest.shedding.state !== 'off');
  const invalid = $derived(saveError?.code === 'invalid_field' ? String(saveError.details.field) : undefined);
  // A refusal that no row carries is said beside the save button.
  const unplaced = $derived(!!saveError && ![...rows?.shown ?? [], ...rows?.folded ?? []].some(quantity => invalid === quantity + '_topic'));
  let open = $state(false);

  const name = (quantity: Quantity) =>
    t(quantity === 'grid_current_l1' && singlePhase ? 'shedding.phase_current' : 'mqtt.' + quantity);
  function value(quantity: Quantity, milli: number) {
    // Grid power is said with its direction and never with a minus sign. A tiny value keeps a decimal: a meter in kW.
    const power = quantity === 'grid_power';
    const shown = power ? Math.abs(milli) / 1000 : milli / 1000;
    const digits = !power ? 3 : shown < 10 ? 1 : 0;
    const text = t(unitKey[quantity], { value: new Intl.NumberFormat(getLang(), { maximumFractionDigits: digits }).format(shown) });
    return power && milli ? t(milli > 0 ? 'measurements.takes' : 'measurements.sends', { value: text }) : text;
  }

  function latest(quantity: Quantity) {
    if (!doc![`${quantity}_topic`]) return t('shedding.input.missing');
    const reading = doc!.readings[quantity];
    if (!reading) return t('measurements.nothing') + (doc!.mqtt_state === 'connected' ? ' ' + t('measurements.ignored') : '');
    const what = reading.value_milli === undefined ? t('mqtt.reading.' + reading.error) : value(quantity, reading.value_milli);
    return `${what} · ${t('mqtt.age', { duration: formatDuration((reading.age_ms + connection.elapsed(now, editor.view.docAtMs)) / 1000) })}`;
  }

  // Only load shedding knows when a value is too old or impossible, for example 12,000 A from a meter in mA.
  function problem(quantity: Quantity) {
    if (doc!.readings[quantity]?.value_milli === undefined) return undefined;
    const inputs: Partial<Record<Quantity, SheddingInput>> | undefined = connection.latest?.shedding?.inputs;
    const status = inputs?.[quantity]?.status;
    return status === 'stale' || status === 'error' ? status : undefined;
  }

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

{#snippet row(quantity: Quantity)}
  {@const id = 'measurement-' + quantity}
  {@const field = `${quantity}_topic` as const}
  {@const fault = problem(quantity)}
  <!-- The three current rows share one text. -->
  {@const topic = quantity.replace(/_l\d/, '') as 'grid_power' | 'grid_voltage' | 'grid_current' | 'grid_power_limit'}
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
    {#if needed.includes(quantity)}<strong>{t('measurements.used')}</strong>{/if}
    <small id={id + '-hint'}>{t('measurements.hint.' + topic)}</small>
    <label id={id + '-label'} for={id + '-topic'}>{t('measurements.topic')}</label>
    <input id={id + '-topic'} bind:value={form![field]} {disabled} autocapitalize="none" autocomplete="off" spellcheck="false"
      aria-labelledby="{id} {id}-label" aria-invalid={invalid === field}
      aria-describedby="{id}-hint {id}-error" />
    {#if invalid === field}<p id={id + '-error'} data-error role="status">{t('mqtt.invalid_topic')}</p>{/if}
  </div>
{/snippet}

{#if form && doc && rows && ready}
  <InstallerForm onsubmit={submit}>
    {#if connection.lost.measurements}<p data-notice role="status">{t('lost.measurements')}</p>{/if}
    {#if doc.mqtt_state !== 'connected'}
      <p data-notice role="status">{t(doc.mqtt_state === 'disabled' ? 'measurements.mqtt_off' : 'measurements.not_connected')}
        <PageLink to="mqtt" dirty={editor.dirty} unsaved={doc.mqtt_state === 'disabled' ? 'link.save_first_mqtt' : undefined} /></p>
    {/if}
    {#if editor.view.readError}<p role="status">{t('system.read_failed')}</p>{/if}
    <p>{t('measurements.intro')}</p>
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
    {#if unplaced}<p role="status">{t(installerWriteError(saveError!))}</p>{/if}
    {#if editor.view.saved}<p role="status">{t(doc.mqtt_state === 'disabled' ? 'shedding.saved' : 'mqtt.saved')}</p>{/if}
    {#if !connection.lost.measurements && connection.lost.connection}
      <p data-notice role="status">{t('lost.connection_too')} <PageLink to="mqtt" dirty={editor.dirty} /></p>
    {/if}
    {#if sheddingOn}<p id="measurement-warning" data-notice>{t('mqtt.shedding_save_warning')}</p>{/if}
    <button class="primary" type="submit" {disabled} aria-describedby={sheddingOn ? 'measurement-warning' : undefined}>{t(editor.view.saving ? 'auth.busy' : 'system.save')}</button>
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
