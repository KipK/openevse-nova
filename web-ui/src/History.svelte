<script lang="ts">
  import { t, formatNumber, formatDate } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';

  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  type Sessions = { started_at_s: (number | null)[]; charge_time_s: number[]; energy_wh: number[] };
  let sessions = $state.raw<Sessions>();
  let failed = $state(false);
  // What the last state held, and the stream that the list was read on: never a timer.
  let open = false, wh = 0, stream: number | undefined, due = false;

  $effect(() => {
    const energy = connection.latest?.energy;
    if (energy) {
      // The session ended, or the next vehicle came before a state showed it.
      due ||= open && !energy.session_open || energy.session_wh < wh;
      open = energy.session_open;
      wh = energy.session_wh;
    }
    if (connection.health.layer === 'browser' || !due && stream === connection.streamGeneration) return;
    due = false;
    stream = connection.streamGeneration;
    connection.api.get<Sessions>('/api/v1/history', true).then(
      read => { sessions = read; failed = false; },
      // A request that was dropped is read after the reconnection.
      error => { failed = error.code !== 'not_sent'; });
  });
</script>

<p>{t('history.note')}</p>
{#if failed}
  <p role="status">{t('auth.failed')}</p>
{:else if !sessions}
  <p role="status">{t('app.loading')}</p>
{:else if !sessions.energy_wh.length}
  <p role="status">{t('history.empty')}</p>
{/if}
{#if sessions?.energy_wh.length}
  <ul class="card">
    {#each sessions.started_at_s as start, i}
      <li>
        <span>{start === null ? t('history.no_date') : formatDate(start * 1000)}</span>
        <b>{t('unit.energy', { value: formatNumber(sessions.energy_wh[i]! / 1000) })}</b>
        <span class="sr-only">{t('charge.time')}</span>
        <span>{formatDuration(sessions.charge_time_s[i]!)}</span>
      </li>
    {/each}
  </ul>
{/if}

<style>
  p, ul { max-width: 34rem; }
  p { color: var(--muted); }
  ul { margin: 0; padding: 4px 10px; list-style: none; font-size: .85rem; font-variant-numeric: tabular-nums; }
  li { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 0 8px; padding-block: 6px; }
  li + li { border-top: 1px solid var(--line); }
  li :first-child { margin-right: auto; }
  li :last-child { min-width: 4em; text-align: right; }
</style>
