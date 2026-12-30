<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { amount, energies, kwh } from './Amount.svelte';
  import Help from './Help.svelte';
  import InstallerForm, { numberField, optionSwitch, resourceEnd, resourceLoading } from './InstallerForm.svelte';
  import type { createConnection } from './lib/connection.svelte';
  import { t } from './lib/i18n.svelte';
  import {
    clockText, createSchedule, dayName, dayOf, emptySchedule, type ScheduleDocument, type Slot,
  } from './lib/schedule.svelte';
  import { browserZone, zoneNames, zoneRule } from './lib/zone';

  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const schedule = createSchedule(untrack(() => connection));
  const MAX_SLOTS = 6;
  const night: Slot = { days: 127, start_minute: 22 * 60, end_minute: 6 * 60 };
  const week = [1, 2, 3, 4, 5, 6, 7];

  // The document being edited, and the one it was filled from: a new one never overwrites an edit.
  let form = $state.raw<ScheduleDocument>();
  let base = $state.raw<ScheduleDocument>();
  let picked = $state<string>();
  let asked = $state<'clear' | 'mode'>();
  /** What the last save sent. Read back, it was applied, also when the answer was lost. */
  let sent = $state.raw<ScheduleDocument>();
  const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
  const dirty = $derived(!same(form, base) || picked !== undefined);
  const stale = $derived(dirty && !same(base, schedule.stored));

  function take() {
    form = base = schedule.stored;
    picked = undefined;
  }
  $effect(() => {
    if (schedule.stored && untrack(() => !dirty || same(form, schedule.stored) || same(sent, schedule.stored))) take();
  });

  const snapshot = $derived(connection.latest);
  const disabled = $derived(!connection.health.installerActions || schedule.saving);
  const scheduled = $derived(snapshot?.mode === 'scheduled');
  const name = $derived(picked ?? form?.time_zone?.name ?? browserZone());
  const names = $derived(zoneNames(name));
  /** Null for a stored zone that this browser does not know: the stored rule then stays. */
  const rule = $derived.by(() => {
    try {
      return zoneRule(name);
    } catch {
      return null;
    }
  });
  const now = $derived(snapshot?.schedule?.now_minute);
  const badStart = $derived.by(() => {
    const minutes = form?.random_start_min;
    return !(Number.isInteger(minutes) && minutes! >= 0 && minutes! <= 60);
  });
  const incomplete = $derived(!!form?.enabled && (!form.slots.length || form.slots.some(slot => !slot.days) || badStart));

  function edit(change: Partial<ScheduleDocument>) {
    form = { ...form!, ...change };
    asked = undefined;
    touched();
  }

  function touched() {
    sent = undefined;
    schedule.edited();
  }

  /** A button that goes away takes the focus with it: it moves to a neighbour. */
  async function focus(selector: string) {
    await tick();
    document.querySelector<HTMLElement>(selector)?.focus();
  }

  function addSlot() {
    edit({ slots: [...form!.slots, night] });
    if (form!.slots.length === MAX_SLOTS) void focus('fieldset:last-of-type button');
  }

  function removeSlot(index: number) {
    edit({ slots: form!.slots.filter((_, at) => at !== index) });
    void focus('#schedule-add');
  }

  function ask() {
    asked = scheduled ? 'mode' : 'clear';
    if (asked === 'clear') void focus('#schedule-cancel');
  }

  function cancel() {
    asked = undefined;
    void focus('#schedule-clear');
  }

  function editSlot(index: number, change: Partial<Slot>) {
    edit({ slots: form!.slots.map((slot, at) => at === index ? { ...slot, ...change } : slot) });
  }

  function editTime(index: number, field: 'start_minute' | 'end_minute', value: string) {
    const [hours, minutes] = value.split(':').map(Number) as [number, number];
    // An emptied field keeps the time it had.
    if (value) editSlot(index, { [field]: hours * 60 + minutes });
  }

  function turn(on: boolean) {
    if (!on && scheduled && schedule.stored?.enabled) {
      asked = 'mode';
      // The box was unticked by the click.
      document.querySelector<HTMLInputElement>('#schedule-enabled')!.checked = true;
      return;
    }
    edit({ enabled: on, slots: on && !form!.slots.length ? [night] : form!.slots });
  }

  async function save(document: ScheduleDocument) {
    sent = document;
    if (await schedule.save(document)) take();
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (disabled || incomplete) return;
    // Turned off, the hidden settings keep their stored value.
    void save(form!.enabled ? { ...form!, time_zone: rule?.zone ?? form!.time_zone } : { ...base!, enabled: false });
  }

  async function clear() {
    asked = undefined;
    await save(emptySchedule);
    void focus('#schedule-enabled');
  }

  // Once another mode is chosen, there is nothing left to say about mode Scheduled.
  $effect(() => {
    if (!scheduled) {
      untrack(() => {
        if (asked === 'mode') asked = undefined;
        if (schedule.saveError?.code === 'schedule_mode_active') schedule.edited();
      });
    }
  });
</script>

{#if form && schedule.stored}
  <InstallerForm novalidate onsubmit={submit}>
    {@render optionSwitch('schedule-enabled', 'schedule', t('schedule.enabled'), t('schedule.enabled_hint'), form.enabled,
      disabled, false, turn)}
    <!-- Mode Scheduled refuses any schedule that is off, also one that is off already. -->
    {#if asked === 'mode' || schedule.saveError?.code === 'schedule_mode_active' || (scheduled && !schedule.stored.enabled && !form.enabled)}
      <p data-notice role="status">{t('command.error.schedule_mode_active')}</p>
    {/if}
    {#if form.enabled}
      {#each form.slots as slot, index (index)}
        <fieldset {disabled}>
          <legend>{t('schedule.slot', { number: index + 1 })}</legend>
          <div class="days" role="group" aria-label={t('schedule.days')}>
            {#each week as day (day)}
              <button type="button" aria-label={dayName(day)} aria-pressed={!!(slot.days & 1 << day - 1)}
                onclick={() => editSlot(index, { days: slot.days ^ 1 << day - 1 })}>{dayName(day, 'short')}</button>
            {/each}
          </div>
          <div class="times">
            <label>{t('schedule.start')}<input type="time" value={clockText(slot.start_minute)}
              onchange={event => editTime(index, 'start_minute', event.currentTarget.value)} /></label>
            <label>{t('schedule.end')}<input type="time" value={clockText(slot.end_minute)}
              onchange={event => editTime(index, 'end_minute', event.currentTarget.value)} /></label>
          </div>
          {#if slot.end_minute <= slot.start_minute}<small>{t('schedule.next_day')}</small>{/if}
          {#if !slot.days}<p data-error role="status">{t('schedule.no_day')}</p>{/if}
          {#if form.slots.length > 1}
            <button type="button" aria-label={t('schedule.remove', { number: index + 1 })}
              onclick={() => removeSlot(index)}>{t('schedule.remove_short')}</button>
          {/if}
        </fieldset>
      {/each}
      {#if form.slots.length < MAX_SLOTS}
        <button id="schedule-add" type="button" {disabled} onclick={addSlot}>{t('schedule.add')}</button>
      {/if}

      {@render numberField('schedule-random', undefined, t('schedule.random_start'), t('schedule.random_start_hint'),
        form.random_start_min, disabled, badStart, minutes => edit({ random_start_min: minutes }))}
      {#if badStart}
        <p id="schedule-random-error" data-error role="status">{t('ctl.err_range', { min: '0', max: '60' })}</p>
      {/if}

      <div class="with-help">
        <label class="check"><input type="checkbox" {disabled} checked={form.goal_wh !== null}
          onchange={event => edit({ goal_wh: event.currentTarget.checked ? 15_000 : null })} />{t('schedule.goal')}</label>
        <Help topic="goal" label={t('schedule.goal')} />
      </div>
      {#if form.goal_wh !== null}
        {@render amount(t('limit.energy'), energies, 1000, form.goal_wh, kwh, wh => edit({ goal_wh: wh }), disabled)}
      {/if}

      {#if snapshot?.solar?.enabled}
        <label class="check"><input type="checkbox" {disabled} checked={form.sun_outside}
          onchange={event => edit({ sun_outside: event.currentTarget.checked })} />{t('schedule.sun_outside')}</label>
      {/if}

      <div class="with-help">
        <label for="schedule-zone">{t('schedule.zone')}</label>
        <Help topic="time_zone" label={t('schedule.zone')} />
      </div>
      <select id="schedule-zone" {disabled} value={name} onchange={event => { picked = event.currentTarget.value; touched(); }}>
        {#each names as zone (zone)}<option value={zone}>{zone}</option>{/each}
      </select>
      {#if rule?.irregular}<p data-notice role="status">{t('schedule.irregular')}</p>{/if}
      {#if snapshot?.clock.state === 'unset'}
        <p data-notice role="status">{t('schedule.time_unknown')}</p>
      {:else if now != null}
        <p>{t('schedule.charger_time', { day: dayName(dayOf(now)), time: clockText(now) })}</p>
      {/if}
    {/if}

    {#if stale}
      <p role="status">{t('schedule.changed')}</p>
      <button type="button" {disabled} onclick={take}>{t('system.take_unit_value')}</button>
    {/if}
    {#if form.enabled || dirty || schedule.saveError || schedule.saved}
      {@render resourceEnd(schedule, false, disabled || incomplete || schedule.reading)}
    {/if}
    {#if !same(schedule.stored, emptySchedule)}
      {#if asked === 'clear'}
        <p data-notice role="status">{t('schedule.clear_question')}</p>
        <button id="schedule-cancel" type="button" onclick={cancel}>{t('installer.cancel')}</button>
        <button type="button" {disabled} onclick={clear}>{t('schedule.clear_confirm')}</button>
      {:else}
        <button id="schedule-clear" type="button" {disabled} onclick={ask}>{t('schedule.clear')}</button>
      {/if}
    {/if}
  </InstallerForm>
{:else}
  {@render resourceLoading(!!schedule.readError, connection.health.installerActions, () => schedule.reread())}
{/if}

<style>
  fieldset { display: grid; gap: 8px; margin: 0; padding: 4px; min-width: 0; border: 1px solid var(--line); border-radius: var(--radius); background: var(--paper); }
  legend { padding-inline: 4px; font-weight: 700; }
  .days { display: grid; grid-template-columns: repeat(7, minmax(0, 1fr)); gap: 1px; }
  .days button { padding: 0; min-width: 0; width: 100%; font-size: .8rem; }
  .days button[aria-pressed='true'] { background: var(--ink); color: var(--paper); }
  .times { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .times label { display: grid; gap: 2px; font-size: .85rem; }
  fieldset > button { justify-self: start; }
</style>
