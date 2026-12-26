<!-- One control for every current, duration and energy: the value in large, - and + for one fine step, a slider. -->
<script module lang="ts">
  import { formatNumber, t } from './lib/i18n.svelte';
  export { stepper, amount, times, energies, socs, ranges, kwh };

  // The slider goes from stop to stop, closer together for the short times.
  const times = [5, 10, 15, 20, 30, 45, 60, 75, 90, 105, 120, 150, 180, 210, 240, 300, 360, 420, 480, 600, 720, 960, 1200, 1440]
    .map(value => value * 60);
  const energies = [1000, ...Array.from({ length: 40 }, (_, index) => (index + 1) * 5000)];
  const socs = [1, ...Array.from({ length: 20 }, (_, index) => (index + 1) * 5)];
  const ranges = Array.from({ length: 100 }, (_, index) => (index + 1) * 10);

  function kwh(wh: number): string {
    return t('unit.energy', { value: formatNumber(wh / 1000) });
  }
</script>

{#snippet stepper(name: string, value: string, disabled: boolean, lowest: boolean, highest: boolean, press: (by: number) => void)}
  <div class="stepper">
    <button type="button" aria-label={t('limit.decrease', { name })} disabled={disabled || lowest} onclick={() => press(-1)}>{t('limit.minus')}</button>
    <div><small>{name}</small><strong aria-live="polite">{value}</strong></div>
    <button type="button" aria-label={t('limit.increase', { name })} disabled={disabled || highest} onclick={() => press(1)}>{t('limit.plus')}</button>
  </div>
{/snippet}

{#snippet amount(name: string, stops: number[], fine: number, value: number, format: (value: number) => string,
  set: (value: number) => void, disabled: boolean)}
  {@const last = stops.length - 1}
  {@render stepper(name, format(value), disabled, value <= stops[0], value >= stops[last], by => {
    // To the next or previous fine step, also from a value set elsewhere.
    const steps = by > 0 ? Math.floor(value / fine) + 1 : Math.ceil(value / fine) - 1;
    set(Math.max(stops[0], Math.min(steps * fine, stops[last])));
  })}
  <!-- A value between two positions stands on the one below, but never on the first: both arrows then move. -->
  {@const at = Math.max(Number(value > stops[0]), stops.filter(stop => stop <= value).length - 1)}
  <div class="track">
    <input type="range" aria-label={name} max={last} value={at} aria-valuetext={format(value)}
      {disabled} oninput={event => set(stops[event.currentTarget.valueAsNumber])} />
  </div>
  <div class="legend"><span>{format(stops[0])}</span><span>{format(stops[last])}</span></div>
{/snippet}

<style>
  .stepper { display: grid; grid-template-columns: var(--target) 1fr var(--target); gap: 4px; align-items: center; text-align: center; }
  .stepper div { display: grid; }
  .stepper button { width: 100%; justify-self: stretch; padding: 0; }
  small { font-size: .7rem; font-weight: 650; letter-spacing: .06em; text-transform: uppercase; color: var(--muted); }
  strong { font-size: 1.85rem; line-height: 1.1; font-variant-numeric: tabular-nums; color: var(--ink); }
  button {
    box-sizing: border-box; min-height: var(--target); padding: 4px 6px; border: 1px solid var(--linestrong);
    border-radius: var(--radius); color: var(--ink); background: var(--paper); font: inherit; font-size: .86rem;
  }
  button:not(:disabled) { cursor: pointer; }
  button:disabled { color: var(--muted); }
</style>
