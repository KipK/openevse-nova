<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { amount, wholeAmps } from './Amount.svelte';
  import InstallerForm, { resourceLoading } from './InstallerForm.svelte';
  import { createController, selfTest, type Setting } from './lib/controller.svelte';
  import { t, formatNumber } from './lib/i18n.svelte';
  import { installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  type Name = 'max_current_ma' | 'hardware_max_current_ma' | 'service_level' | 'display_type' | 'current_calibration'
    | 'fault_counters' | 'cable_detection' | 'diode' | 'vent' | 'ground' | 'stuck_relay' | 'gfi_self_test' | 'temperature'
    | 'over_current' | 'boot_lock';
  type Pair = { scale: number; offset_ma: number };

  let { connection, rows, part = '', shared }: {
    connection: ReturnType<typeof createConnection>; rows: Name[]; part?: '' | '/calibration' | '/display';
    /** The settings that the page already reads. */
    shared?: ReturnType<typeof createController>;
  } = $props();
  const controller = untrack(() => shared ?? createController(connection, part));
  const live = $derived(connection.latest);
  const off = $derived(live?.mode === 'off');
  const vehicle = $derived(connection.health.layer === 'charger' && live?.vehicle_connected === true);
  const installerMax = $derived(connection.health.currentHidden ? null : live?.limits.installer_max_ma);
  const disabled = $derived(!connection.health.installerActions || !!controller.saving || vehicle);
  // Typed or chosen, not sent yet.
  let draft = $state<Record<string, unknown>>({});
  // The one confirmation: the setting and the value asked.
  let pending = $state.raw<{ name: Name; value: unknown }>();
  let done = $state<Name>();
  // A check turned off here: while a fault stays, the controller may have to be restarted.
  let turnedOff = $state<Name>();
  const faulted = $derived(live?.status.kind === 'fault' || live?.status.kind === 'unknown');
  // The plug may be live (0x08): the breaker comes before the plug.
  const stuck = $derived(live?.status.fault_state === 8);
  const unplug = $derived(stuck ? 'ctl.restart_stuck' : 'ctl.unplug');
  // In 0x08 with the stuck relay check off, a restart is refused: the sentence of that row says what to do.
  const noRestart = $derived(stuck && controller.stored?.stuck_relay?.value === false);
  const counts = ['gfci', 'ground', 'stuck_relay'] as const;

  const checks: readonly Name[] = ['diode', 'vent', 'ground', 'stuck_relay', 'gfi_self_test', 'temperature', 'over_current', 'boot_lock'];
  const label = (name: Name) => t((checks.includes(name) ? 'status.check.' : 'ctl.') + name);
  const amps = (ma: number) => t('unit.amps', { value: formatNumber(ma / 1000) });

  async function send(name: Name, value: unknown, confirm = false) {
    done = undefined;
    const ok = await controller.write(name, value, confirm);
    // The field shows what was read, not what was asked.
    delete draft[name];
    if (confirm) void close(name);
    if (!ok) return;
    if (typeof value !== 'boolean') done = name;
    else if (!value && name !== 'cable_detection' && name !== 'gfi_self_test') turnedOff = name;
    else if (turnedOff === name) turnedOff = undefined;
  }

  /** Ends the confirmation and gives the focus back to its row. */
  async function close(name: Name) {
    pending = undefined;
    await tick();
    const row = document.getElementById('row-' + name);
    (row?.querySelector<HTMLElement>('input:enabled, button:enabled') ?? row)?.focus();
  }

  function enter(event: KeyboardEvent & { currentTarget: HTMLElement }) {
    if (event.key === 'Enter') event.currentTarget.closest('.row')!.querySelector<HTMLButtonElement>('.primary')?.click();
  }

  function toggle(name: Name, event: Event & { currentTarget: HTMLInputElement }) {
    const on = event.currentTarget.checked;
    // The switch moves once the controller read it back.
    event.currentTarget.checked = !on;
    if (on) void send(name, true);
    else pending = { name, value: false };
  }

  function failure(name: Name) {
    const { value, error } = controller.failed!;
    if (error.code === 'controller_state_unknown' || error.code === 'link_not_ready') {
      const lockOff = name === 'boot_lock' && value === false;
      if (name === 'temperature' && value === false && live?.status.fault_state === 10) return t('ctl.err_hot');
      if (lockOff && !off) return t('ctl.off_first');
      if (off && error.code === 'controller_state_unknown' && (lockOff || name === 'service_level')) return t('ctl.err_timer');
      return t(off && name === 'cable_detection' ? 'ctl.err_leave_off' : 'ctl.err_not_ready');
    }
    if (error.code === 'command_refused') {
      // Either flag makes it read off: with the temperature check off, nothing shows that it is on.
      const hidden = name === 'over_current' && value === true && controller.stored?.temperature?.value === false;
      return t(hidden ? 'ctl.err_temperature' : 'ctl.err_refused');
    }
    if (error.code === 'vehicle_connected') return t(unplug);
    if (error.code === 'limits_not_set') return t('ctl.err_limits');
    if (error.code === 'limit_out_of_range') {
      return t('ctl.err_range', { min: amps(Number(error.details.min_ma)), max: amps(Number(error.details.max_ma)) });
    }
    return t(installerWriteError(error));
  }

  const whole = (value: unknown) => typeof value === 'number' && Number.isInteger(value);
  const number = (input: HTMLInputElement) => Number.isNaN(input.valueAsNumber) ? undefined : input.valueAsNumber;
</script>

{#snippet save(name: Name, value: unknown, valid: boolean, confirm: boolean)}
  <button class="primary" type="button" disabled={disabled || !valid} aria-label={t('system.save') + ' – ' + label(name)}
    onclick={() => confirm ? pending = { name, value } : send(name, value)}>
    {t(controller.saving === name ? 'auth.busy' : 'system.save')}</button>
{/snippet}

{#snippet integer(id: string, text: string, value: unknown, edit: (value: number | undefined) => void)}
  <label for={id}>{text}</label>
  <input {id} type="number" step="1" {disabled} value={value ?? ''} onkeydown={enter}
    oninput={event => edit(number(event.currentTarget))} />
{/snippet}

{#snippet row(name: Name, setting: Setting)}
  {@const value = setting.value}
  {@const change = setting.changeable}
  {#if name === 'max_current_ma' || name === 'hardware_max_current_ma'}
    {@const hardware = name === 'hardware_max_current_ma'}
    {#if change && value != null}
      <!-- The bounds of the API. A hardware maximum never set starts at the lowest, and is saved only once moved. -->
      {@const currents = hardware ? wholeAmps(installerMax ?? 6000, 79000)
        : wholeAmps(6000, Math.min(installerMax ?? 80000, controller.highest))}
      {@const highest = currents[currents.length - 1]}
      <!-- The circuit was lowered since: the slider stands at its end, ready to be saved. -->
      {@const above = !hardware && Number(value) > highest}
      {@const chosen = Math.min(Number(draft[name] ?? (hardware ? currents[0] : value)), highest)}
      {@render amount(label(name), currents, 1000, chosen, amps, next => draft[name] = next, disabled)}
      <p>{t(hardware ? 'ctl.hardware_hint' : 'ctl.circuit_hint')}</p>
      {#if above}
        <p data-notice role="status"><strong class="stored">{t('ctl.stored', { current: amps(Number(value)) })}</strong>
          {t('ctl.stored_save', { current: amps(chosen) })}</p>
      {/if}
      {@render save(name, chosen, above || name in draft, hardware)}
    {:else}
      <p>{label(name)} : <strong>{value == null ? t('charge.missing') : amps(Number(value))}</strong></p>
      {#if !hardware && !change}<p>{t('ctl.fixed')}</p>{/if}
    {/if}
    {#if !hardware && value != null}<p>{t('ctl.standalone')}</p>{/if}
    {#if !hardware && value != null && installerMax != null && Number(value) !== installerMax}
      <p>{Number(value) < installerMax ? t('ctl.limits_to', { current: amps(Number(value)) })
        : off ? t('ctl.lower_first') : t('ctl.may_use', { current: amps(Number(value)) })}</p>
    {/if}
  {:else if name === 'service_level' || name === 'display_type'}
    {@const level = name === 'service_level'}
    {@const options = level ? [1, 2] : ['colour', 'monochrome']}
    {@const chosen = name in draft ? draft[name] : value}
    {#if value == null && !change}
      <p>{label(name)} : {t('ctl.unavailable')}</p>
    {:else if change && !(level && !off)}
      <label for={'ctl-' + name}>{label(name)}</label>
      <select id={'ctl-' + name} {disabled} value={String(chosen ?? '')}
        onchange={event => draft[name] = level ? Number(event.currentTarget.value) : event.currentTarget.value}>
        {#each options as option (option)}<option value={String(option)}>{t('ctl.option_' + option)}</option>{/each}
      </select>
      {@render save(name, chosen, chosen != null && chosen !== value, false)}
    {:else}
      <p>{label(name)} : <strong>{value == null ? t('charge.missing') : t('ctl.option_' + value)}</strong></p>
      {#if change}<p>{t('ctl.off_first')}</p>{:else if value != null}<p>{t('ctl.fixed')}</p>{/if}
    {/if}
  {:else if name === 'current_calibration'}
    {@const read = value as Pair | null}
    <h2>{label(name)}</h2>
    <p>{t('ctl.calibration_hint')}</p>
    {#if read}
      {@const typed = { ...read, ...(draft[name] as Partial<Pair>) }}
      {#each ['scale', 'offset_ma'] as const as field (field)}
        {@render integer('ctl-' + field, t('ctl.' + field), typed[field],
          next => draft[name] = { ...(draft[name] as Partial<Pair>), [field]: next })}
      {/each}
      {@render save(name, typed, change && !!draft[name] && whole(typed.scale) && whole(typed.offset_ma), false)}
    {:else}
      <p>{t(controller.waiting ? 'app.loading' : 'ctl.unavailable')}</p>
    {/if}
  {:else if name === 'fault_counters'}
    {@const faults = value as Record<typeof counts[number], number> | null}
    <h2>{label(name)}</h2>
    {#if faults}
      {#each counts as count (count)}<p>{t('status.count.' + count)} : <strong>{formatNumber(faults[count])}</strong></p>{/each}
      {#if change}
        <button type="button" {disabled} onclick={() => pending = { name, value: 0 }}>{t('ctl.reset')}</button>
      {/if}
    {:else}
      <p>{t(controller.waiting ? 'app.loading' : 'ctl.unavailable')}</p>
    {/if}
  {:else}
    {#if change && value != null}
      <label class="check"><input type="checkbox" checked={value === true} {disabled}
        onchange={event => toggle(name, event)} />{label(name)}</label>
    {:else}
      <p>{label(name)} : <strong>{value == null ? t('ctl.unavailable') : t(value ? 'status.on' : 'status.off')}</strong></p>
      {#if value != null}<p>{t('ctl.fixed')}</p>{/if}
    {/if}
    {#if value === false}
      {#if name !== 'cable_detection'}<p>{t(name === 'gfi_self_test' ? 'ctl.self_test_is_off' : 'ctl.without_' + name)}</p>{/if}
      {#if change && (name === 'cable_detection' || name === 'boot_lock')}<p>{t('ctl.before_on_' + name)}</p>{/if}
    {/if}
  {/if}
{/snippet}

<section class="card">
  <InstallerForm onsubmit={event => event.preventDefault()}>
    {#if vehicle}<p data-warning="vehicle">{t(unplug)}</p>{/if}
    {#if controller.stored}
      {#each rows as name (name)}
        <div class="row" id={'row-' + name} tabindex="-1">
          {#if pending?.name === name}
            {@const asked = pending.value}
            <div class="row" role="group" aria-label={label(name)} tabindex="-1" {@attach node => node.focus()}>
              <p><strong>{label(name)}</strong></p>
              {#if asked === false}
                {#if name !== 'stuck_relay'}<p>{t(unplug)}</p>{/if}
                <p data-warning>{t('ctl.without_' + name)}</p>
              {:else if name === 'fault_counters'}
                <p data-warning>{t('ctl.confirm_reset')}</p>
              {:else}
                <p data-warning>{t('ctl.confirm_hardware', { current: amps(Number(asked)) })}</p>
              {/if}
              <div class="buttons">
                <button class="primary" type="button" {disabled} onclick={() => send(name, asked, true)}>
                  {t(controller.saving ? 'auth.busy' : asked === false ? 'ctl.turn_off' : asked === 0 ? 'ctl.reset' : 'system.save')}</button>
                <button type="button" disabled={!!controller.saving} onclick={() => close(name)}>{t('installer.cancel')}</button>
              </div>
            </div>
          {:else}
            {@render row(name, controller.stored[name])}
          {/if}
          {#if controller.saving === name}<p role="status">{t('auth.busy')}</p>{/if}
          {#if controller.failed?.name === name}<p data-error role="status">{failure(name)}</p>{/if}
          {#if done === name}<p role="status">{t('shedding.saved')}</p>{/if}
          {#if !noRestart && (name === 'gfi_self_test' ? selfTest.restart : turnedOff === name && faulted && !selfTest.restart)}
            <p data-notice role="status">{t('ctl.restart_needed')} <a href="#firmware">{t('installer.controller-restart')}</a></p>
          {/if}
        </div>
      {/each}
      {#if controller.readFailed}
        {@render resourceLoading(true, connection.health.installerActions, () => void controller.read())}
      {/if}
    {:else}
      {@render resourceLoading(controller.readFailed, connection.health.installerActions, () => void controller.read())}
    {/if}
  </InstallerForm>
</section>

<style>
  .row { display: grid; gap: 6px; }
  .row + .row { padding-top: 8px; border-top: 1px solid var(--line); }
  a { color: inherit; font-weight: 750; }
  .stored { display: block; font-size: 1.15rem; }
  [tabindex]:focus { outline: none; }
</style>
