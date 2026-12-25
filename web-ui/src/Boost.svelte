<script lang="ts">
  import { amount, times } from './Amount.svelte';
  import Help from './Help.svelte';
  import { hoursMinutes } from './lib/charge';
  import type { createCommandRunner } from './lib/commands.svelte';
  import { t } from './lib/i18n.svelte';

  let { runner, reached, draft = $bindable(), close }: {
    runner: ReturnType<typeof createCommandRunner>;
    /** A session limit is reached: a Boost ends it. */
    reached: boolean;
    draft: { timed: boolean; duration: number };
    close: () => void;
  } = $props();

  // A Boost lasts at least 15 min.
  const stops = times.filter(seconds => seconds >= 900);
  const command = $derived({ kind: 'boost' as const, durationS: draft.timed ? draft.duration : null });

  function start() {
    void runner.run(command);
    close();
  }
</script>

<div class="panel">
  <div class="with-help">
    <p>{t(reached ? 'boost.line_reached' : 'boost.line')}</p>
    <Help topic="boost" label={t('boost.name')} />
  </div>
  <div class="choices" role="group" aria-label={t('limit.duration')}>
    <button type="button" aria-pressed={draft.timed} onclick={() => draft.timed = true}>{t('boost.timed')}</button>
    <button type="button" aria-pressed={!draft.timed} onclick={() => draft.timed = false}>{t('boost.unplug')}</button>
  </div>
  {#if draft.timed}
    {@render amount(t('limit.duration'), stops, 300, draft.duration, hoursMinutes, value => draft.duration = value, false)}
  {/if}
  <button class="apply" type="button" disabled={!runner.enabled(command)} onclick={start}>{t('boost.start')}</button>
</div>

<style>
  p { margin: 0; }
</style>
