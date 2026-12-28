<script lang="ts">
  import InstallerForm, { saveButton } from './InstallerForm.svelte';
  import Help from './Help.svelte';
  import { voltageSource } from './lib/health';
  import { formatNumber, getLang, t } from './lib/i18n.svelte';
  import { installerWriteError, type createSystem } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  type Field = 'nominal_voltage_mv' | 'hostname' | 'extra_host_names' | 'sntp_server'
    | 'brightness_pct' | 'rest_brightness_pct' | 'rest_delay_s';
  /** Numbers: what one typed unit is in the document, and the range in the document. */
  const numbers: Partial<Record<Field, [unit: number, min: number, max: number]>> = {
    nominal_voltage_mv: [1000, 100000, 260000],
    brightness_pct: [1, 0, 100], rest_brightness_pct: [1, 0, 100], rest_delay_s: [60, 10, 3600],
  };
  // One document of the system record, with the fields that it holds.
  let { connection, system, fields }: {
    connection: ReturnType<typeof createConnection>; system: ReturnType<typeof createSystem>; fields: Field[];
  } = $props();
  const disabled = $derived(!connection.health.installerActions || system.saving || !system.stored);
  const measuredVolts = $derived(voltageSource(connection.latest?.measurements) === 'measured' && connection.latest?.measurements.voltage_mv
    ? new Intl.NumberFormat(getLang(), { maximumFractionDigits: 0 }).format(connection.latest.measurements.voltage_mv.value / 1000) : null);
  const hostLabel = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
  const timeServerLabel = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i;
  const reserved = ['localhost', 'localhost.localdomain', 'localhost4', 'localhost6', 'ip6-localhost', 'ip6-loopback', 'local'];
  let localError = $state<Field>();
  // The LEDs apply at once, the rest of the record at the next start.
  const live = $derived(fields.includes('brightness_pct'));
  const invalid = $derived(localError ?? system.saveError?.details.field);

  function validExtraName(name: string) {
    const labels = name.split('.');
    return name.length <= 64 && labels.every(part => hostLabel.test(part))
      && !/^\d+$/.test(labels.at(-1) ?? '')
      && !reserved.some(domain => name === domain || name.endsWith('.' + domain));
  }

  function validTimeServer(server: string) {
    if (!server) return true;
    if (server.length > 64) return false;
    const parts = server.split('.');
    if (/^[0-9.]+$/.test(server)) {
      return parts.length === 4 && parts.every(part => /^\d{1,3}$/.test(part) && Number(part) <= 255);
    }
    return parts.every(part => timeServerLabel.test(part));
  }

  function display(field: Field, current = false) {
    const value = current ? system.stored?.[field] : system.value(field);
    if (typeof value === 'number') return Number.isNaN(value) ? '' : String(+(value / numbers[field]![0]).toFixed(3));
    return Array.isArray(value) ? value.join(current ? ', ' : '\n') : value ?? '';
  }

  function edit(field: Field, input: HTMLInputElement | HTMLTextAreaElement) {
    localError = undefined;
    const unit = numbers[field]?.[0];
    if (unit) {
      // The delay is rounded when it is sent: rounding here would rewrite what is being typed.
      const value = (input as HTMLInputElement).valueAsNumber * unit;
      system.edit(field, field === 'nominal_voltage_mv' ? Math.round(value) : value);
    } else if (field === 'extra_host_names') system.edit(field, input.value.split('\n'));
    else system.edit(field, input.value);
  }

  function inRange(field: Field) {
    const [, min, max] = numbers[field]!;
    let value = Number(system.value(field) ?? NaN);
    if (field === 'rest_delay_s') value = Math.round(value);
    else if (field !== 'nominal_voltage_mv' && !Number.isInteger(value)) return false;
    return value >= min && value <= max;
  }

  const valid: Record<Field, () => boolean> = {
    nominal_voltage_mv: () => inRange('nominal_voltage_mv'),
    brightness_pct: () => inRange('brightness_pct'),
    rest_brightness_pct: () => inRange('rest_brightness_pct'),
    rest_delay_s: () => inRange('rest_delay_s'),
    hostname: () => {
      const hostname = system.value('hostname') ?? '';
      return hostname.length <= 32 && hostname !== 'localhost' && hostLabel.test(hostname);
    },
    extra_host_names: () => {
      const names = (system.value('extra_host_names') ?? []).filter(Boolean);
      return names.length <= 4 && names.every(validExtraName);
    },
    sntp_server: () => validTimeServer(system.value('sntp_server') ?? ''),
  };

  function submit(event: SubmitEvent & { currentTarget: HTMLFormElement }) {
    event.preventDefault();
    if (disabled || system.reading) return;
    localError = fields.find(field => !valid[field]());
    if (localError) {
      event.currentTarget.querySelector<HTMLElement>('#system-' + localError)?.focus();
      return;
    }
    const names = system.value('extra_host_names');
    if (names?.includes('')) system.edit('extra_host_names', names.filter(Boolean));
    void system.save();
  }
</script>

<InstallerForm onsubmit={submit}>
  {#each fields as field (field)}
    {@const id = 'system-' + field}
    {@const description = field === 'extra_host_names' ? 'extra-names-help' : field === 'nominal_voltage_mv' ? 'voltage-help' : ''}
    {@const describedBy = [description, invalid === field ? id + '-error' : ''].filter(Boolean).join(' ') || undefined}
    {#if field === 'extra_host_names'}
      <div class="with-help">
        <h2><label for={id}>{t('installer.' + field)}</label></h2>
        <Help topic={field} label={t('installer.' + field)} />
      </div>
      <textarea {id} rows="4" value={display(field)} {disabled} autocapitalize="none" spellcheck="false"
        aria-invalid={invalid === field} aria-describedby={describedBy} oninput={event => edit(field, event.currentTarget)}></textarea>
      <div id="extra-names-help">
        <p>{t('installer.names_hint')}</p>
        <p>{t('installer.names_warning')}</p>
        <p>{t('installer.router_hint')}</p>
        <p>{t('installer.proxy_hint')}</p>
      </div>
    {:else}
      <label for={id}>{t('installer.' + field)}</label>
      <input {id} type={numbers[field] ? 'number' : 'text'} step="0.001" value={display(field)} {disabled}
        autocapitalize="none" spellcheck="false" aria-invalid={invalid === field} aria-describedby={describedBy}
        oninput={event => edit(field, event.currentTarget)} />
      {#if field === 'nominal_voltage_mv'}
        <div id="voltage-help">
          <small>{t('installer.voltage_hint')}</small>
          {#if measuredVolts}<p>{t('installer.voltage_measured', { value: measuredVolts })}</p>{/if}
        </div>
      {/if}
    {/if}
    {#if system.changed(field)}
      <p role="status">{t('system.changed_on_unit', { value: display(field, true) || t('charge.missing') })}</p>
      <button type="button" {disabled} onclick={() => { localError = undefined; system.useStored(field); }}>{t('system.take_unit_value')}</button>
    {/if}
    {#if invalid === field}
      {@const range = numbers[field]}
      <p id={id + '-error'} role="status">{range && field !== 'nominal_voltage_mv'
        ? t('ctl.err_range', { min: formatNumber(+(range[1] / range[0]).toFixed(2)), max: formatNumber(range[2] / range[0]) })
        : t('installer.invalid_' + field)}</p>
    {/if}
  {/each}
  {#if system.readError}<p role="status">{t('system.read_failed')}</p>{/if}
  {#if system.saveError && !fields.some(field => field === invalid)}
    <p role="status">{t(installerWriteError(system.saveError))}</p>
  {/if}
  {#if live}
    <p>{t('installer.light_hint')}</p>
    <p role="status">{system.saved ? t('shedding.saved') : ''}</p>
  {:else}
    <p role="status">{t(system.saved ? 'system.saved_restart' : 'system.applies_restart')}</p>
  {/if}
  <!-- Alone in its form beside others, the field names its Save button. -->
  {@render saveButton(disabled || system.reading, system.saving, undefined,
    fields.length === 1 ? t('system.save') + ' – ' + t('installer.' + fields[0]) : undefined)}
</InstallerForm>

<style>
  #extra-names-help { display: grid; gap: 6px; }
</style>
