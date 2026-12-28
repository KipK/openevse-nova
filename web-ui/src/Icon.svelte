<script lang="ts" module>
  const paths = {
    charge: 'M14 2 4 14h7l-1 8 10-12h-7z',
    history: 'M3 11a9 9 0 1 1 2 7M3 5v6h6m3-4v5l4 2',
    settings: 'M3 6h4m4 0h10M3 18h10m4 0h4M7 6a2 2 0 1 0 4 0 2 2 0 1 0-4 0m6 12a2 2 0 1 0 4 0 2 2 0 1 0-4 0',
    lock: 'M5 10h14v11H5zM8 10V7a4 4 0 0 1 8 0v3m-4 5v2',
    unlocked: 'M5 10h14v11H5zM8 10V7a4 4 0 0 1 8 0m-4 8v2',
    status: 'M2 12h5l3-9 4 18 3-9h5',
    schedule: 'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M12 7v5l3 3',
    solar: 'M7 12a5 5 0 1 0 10 0 5 5 0 1 0-10 0M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1 1m12 12 1 1M5 19l1-1M18 6l1-1',
    shedding: 'M3 19V9m5 10V4m5 15v-7m6-9v12m-3-3 3 3 3-3',
    home: 'M3 10 12 2l9 8v11h-6v-8H9v8H3z',
    mqtt: 'M4 20v-1h1v1zM4 14a6 6 0 0 1 6 6M4 9a11 11 0 0 1 11 11M4 4a16 16 0 0 1 16 16',
    measurements: 'M3 18a9 9 0 1 1 18 0M12 18l4-6',
    vehicle: 'M4 17v-5l3-6h10l3 6v5zm0-5h16M7 17v2m10-2v2',
    plug: 'M9 3v5m6-5v5M6 8h12v3a6 6 0 0 1-12 0zm6 9v4M3 3l18 18',
    pause: 'M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0m7-3v6m4-6v6',
    boost: 'M8 13q3-9 12-9 0 9-9 12zm1-3H5l-2 3h5m3 3v5l3-2v-4M4 20l3-3m7-7h.1',
    fault: 'M12 3 2 20h20zm0 6v5m0 3h.1',
    offline: 'M2 8q10-9 20 0M5 12q7-6 14 0m-11 4q4-3 8 0m-4 4h.1M3 3l18 18',
    flag: 'M6 21V4h13l-3 4 3 4H6',
    next: 'm9 6 6 6-6 6',
    back: 'm15 6-6 6 6 6',
    network: 'M2 8q10-9 20 0M5 12q7-6 14 0m-11 4q4-3 8 0m-4 4h.1',
    device: 'M6 4h12v16H6zM9 8h6v5H9zM9 17h1m4 0h1',
    panel: 'M5 3h14v18H5zM9 7v4m6-4v4M9 15h6',
    shield: 'M12 3 4 6v6q1 6 8 9 7-3 8-9V6z',
    counter: 'M3 6h18v12H3zM7 10v4m5-4v4m5-4v4',
    light: 'M9 18h6m-5 3h4m-6-7a6 6 0 1 1 8 0l-1 2H9z',
    key: 'M3 16a4 4 0 1 0 8 0 4 4 0 1 0-8 0m7-3L20 3m-4 4 3 3',
    temperature: 'M9 13V5a3 3 0 0 1 6 0v8a5 5 0 1 1-6 0M12 9v8m5-9h3m-3-4h3',
  };
</script>

<script lang="ts">
  let { name }: { name: keyof typeof paths } = $props();
</script>

<svg aria-hidden="true" width="21" height="21" viewBox="0 0 24 24" fill="none" stroke="currentColor"
  stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d={paths[name]} /></svg>
