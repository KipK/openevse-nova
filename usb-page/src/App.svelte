<script lang="ts">
  import type { Board } from './board';
  import { connect } from './esptool';
  import { fetchFiles, fetchVersion, headFile, inspect, install, mayBeOlder, Refused, update, type Files, type Found, type Step } from './flash';
  import { getLang, guides, languages, setLang, t } from './i18n.svelte';

  const serial = 'serial' in navigator;
  // The page is at <site>/install/: the versions are next to it.
  const site = '..';
  const channels = ['stable', 'beta', 'development'] as const;

  let versions = $state.raw<{ channel: string; name: string }[] | undefined>();
  let name = $state('');
  let files = $state.raw<Files | undefined>();
  let safe = $state(false);
  let board = $state.raw<Board | undefined>(); // kept while it still answers
  let found = $state.raw<Found | undefined>();
  let view = $state<'start' | 'reading' | 'choose' | 'confirm' | 'busy' | 'done' | 'error'>('start');
  let step = $state<Step | 'download'>('download');
  let percent = $state<number | undefined>();
  let problem = $state(''); // the text of the failure; `state.*` is a board partly written
  let updated = $state(false);
  let lines = $state<string[]>([]);

  const log = (line: string) => void lines.push(line);
  const folder = () => `${site}/firmware/${name}`;
  const onBoard = $derived(found?.firmware?.name === 'nova-esp32' ? found.firmware.version : undefined);

  async function loadVersions() {
    let list: { channel: string; name: string }[] = [];
    try {
      const latest = await (await fetch(`${site}/latest.json`, { cache: 'no-cache' })).json();
      // The name becomes a part of an address.
      list = channels.flatMap((channel) =>
        /^[A-Za-z0-9][A-Za-z0-9.-]*$/.test(latest[channel] ?? '') ? [{ channel, name: latest[channel] }] : []);
    } catch { /* said by the empty list */ }
    versions = list;
    if (list[0]) await select(list[0].name);
  }

  async function select(chosen: string) {
    name = chosen;
    files = undefined;
    const listed = await fetchFiles(folder()).catch(() => ({}));
    if (chosen === name) files = listed;
  }

  function fail(error: unknown, text = error instanceof Refused ? `error.${error.code}` : 'connect.failed') {
    log(String(error));
    problem = text;
    view = 'error';
  }

  async function close() {
    await board?.close().catch((error) => log(String(error)));
    board = undefined;
  }

  async function start() {
    let port: SerialPort;
    try {
      port = await navigator.serial.requestPort();
    } catch {
      return; // no port chosen
    }
    view = 'reading';
    try {
      board = await connect(port, log);
      found = await inspect(board);
      log(`${board.chip}, ${found.size} MB, table ${found.table ?? 'unknown'}, ${found.firmware?.name ?? '-'} ${found.firmware?.version ?? ''}`);
      view = 'choose';
    } catch (error) {
      await close();
      fail(error);
    }
  }

  async function run(full: boolean) {
    view = 'busy';
    step = 'download';
    percent = undefined;
    const report = (next: Step, done?: number, total?: number) => {
      step = next;
      percent = total ? Math.round((100 * done!) / total) : undefined;
    };
    try {
      log(`${full ? 'install' : 'update'} ${name}`);
      const version = await fetchVersion(folder(), files!, full ? found!.size : undefined);
      if (full) await install(board!, { app: version.app, head: version.head! }, report);
      else await update(board!, found!, version, report);
      updated = !full;
      log('done');
      view = 'done';
      await close();
    } catch (error) {
      // What the board holds depends on the step that was running.
      const state = step === 'download' ? undefined
        : step === 'erase' ? 'state.erase'
        : full ? 'state.install'
        : step === 'start' ? 'state.start' : 'state.app';
      // Nothing written: the board still answers, and connecting to it again would not work.
      if (state) await close();
      fail(error, state ?? (error instanceof Refused ? `error.${error.code}` : 'error.download'));
    }
  }

  if (serial) void loadVersions();
</script>

<svelte:window onbeforeunload={(event) => { if (view === 'busy') event.preventDefault(); }} />

<main>
  <header>
    <svg width="40" height="40" viewBox="0 0 30 30" aria-hidden="true"><rect width="30" height="30" rx="7" fill="#c9f36a"/><path d="M8 22V8h4l6 8.4V8h4v14h-4l-6-8.4V22z" fill="#26350c"/></svg>
    <h1>{t('title')}</h1>
    <select aria-label={t('language')} value={getLang()} onchange={(event) => setLang(event.currentTarget.value)}>
      {#each languages as language (language.code)}<option value={language.code}>{language.name}</option>{/each}
    </select>
  </header>

  <p>{t('intro')} <a href={guides().commands}>{t('commands')}</a></p>

  {#if !serial}
    <p class="card warn" role="alert">{t('unsupported')}</p>
  {:else}
    <section class="card danger">
      <h2>{t('safety.title')}</h2>
      <p>{t('safety.text')}</p>
      <p>{t('safety.adapter')}</p>
      <label><input type="checkbox" bind:checked={safe} disabled={view !== 'start'}> {t('safety.tick')}</label>
    </section>

    <section class="card">
      <h2>{t('version.title')}</h2>
      {#if versions && !versions.length}
        <p role="alert">{t('version.none')}</p>
      {:else}
        <select aria-label={t('version.title')} value={name} disabled={view === 'busy'} onchange={(event) => select(event.currentTarget.value)}>
          {#each versions ?? [] as version (version.channel)}
            <option value={version.name}>{t(`version.${version.channel}`)} – {version.name}</option>
          {/each}
        </select>
      {/if}
      {#if files && !files['nova-esp32.bin']}<p role="alert">{t('error.download')}</p>{/if}
    </section>

    {#if view === 'start' || view === 'reading'}
      <section class="card">
        <h2>{t('connect.title')}</h2>
        <p>{t('connect.wire')}</p>
        <p>{t('connect.power')}</p>
        <p>{t('connect.button')}</p>
        <button class="main" disabled={!safe || !name || view === 'reading'} onclick={start}>{t('connect.action')}</button>
        <p role="status">{view === 'reading' ? t('connect.busy') : ''}</p>
      </section>
    {:else if found && (view === 'choose' || view === 'confirm')}
      <section class="card">
        <h2>{t('board.title')}</h2>
        <dl>
          <dt>{t('board.chip')}</dt><dd>ESP32</dd>
          <dt>{t('board.flash')}</dt><dd>{found.size} MB</dd>
          <dt>{t('board.now')}</dt>
          <dd>{onBoard !== undefined ? t('board.nova', { version: onBoard })
            : found.firmware ? t('board.other', { name: found.firmware.name })
            : t(found.empty ? 'board.empty' : 'board.unknown')}</dd>
        </dl>
        {#if found.size === 16 && found.table === 4}<p>{t('board.expand')}</p>{/if}
      </section>
      {#if view === 'choose'}
        <section class="card">
          <h2>{t('choice.update')}</h2>
          <p id="update-text">{t(found.updatable ? 'choice.update.text' : 'choice.update.no')}</p>
          {#if found.updatable && onBoard === undefined}
            <p class="warn note">{t(found.firmware ? 'choice.update.foreign' : 'choice.update.unread')}</p>
          {:else if found.updatable && mayBeOlder(onBoard!, name)}
            <p class="warn note">{t('choice.update.older')}</p>
          {/if}
          <button class="main" aria-describedby="update-text" disabled={!found.updatable || !files?.['nova-esp32.bin']} onclick={() => run(false)}>{t('choice.update')}</button>
        </section>
        <section class="card">
          <h2>{t('choice.install')}</h2>
          <p id="install-text">{t('choice.install.text')}</p>
          {#if files?.['nova-esp32.bin'] && !files[headFile(found.size)]}<p class="warn note">{t('choice.install.no')}</p>{/if}
          <button aria-describedby="install-text" disabled={!files?.[headFile(found.size)]} onclick={() => (view = 'confirm')}>{t('choice.install')}</button>
        </section>
      {:else}
        <div class="card danger" role="alertdialog" aria-labelledby="confirm-text">
          <p id="confirm-text">{t('choice.confirm')}</p>
          <div class="row">
            <button class="erase" disabled={!files?.[headFile(found.size)]} onclick={() => run(true)}>{t('choice.confirm.yes')}</button>
            <button onclick={() => (view = 'choose')}>{t('cancel')}</button>
          </div>
        </div>
      {/if}
    {:else if view === 'busy'}
      <section class="card">
        <h2>{t('progress.title')}</h2>
        <p role="status">{t(`progress.${step}`)}</p>
        <progress max="100" value={percent} aria-label={t(`progress.${step}`)}></progress>
      </section>
    {:else if view === 'done'}
      <section class="card good" role="status">
        <h2>{t('done.title')}</h2>
        <ol>
          <li>{t('done.unplug')}</li>
          <li>{t('done.board')}</li>
          <li><a href={guides().setup}>{t('done.setup')}</a></li>
        </ol>
        {#if updated}
          {#if onBoard !== undefined}<p>{t('done.kept')}</p>{/if}
          <p>{t('done.fallback')}</p>
        {/if}
      </section>
    {:else if view === 'error'}
      <section class="card danger" role="alert">
        <h2>{t('error.title')}</h2>
        <p>{t(problem)}</p>
        {#if !board}<p>{t('connect.again')} {t('connect.button')}</p>{/if}
        {#if problem.startsWith('state.')}<p>{t('state.nothing_broken')}</p>{/if}
        <button class="main" onclick={() => (view = board ? 'choose' : 'start')}>{t(board ? 'back' : 'retry')}</button>
      </section>
    {/if}

    <details>
      <summary>{t('details')}</summary>
      <p>{t('details.help')}</p>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <pre tabindex="0">{lines.join('\n')}</pre>
      <button onclick={() => navigator.clipboard.writeText(lines.join('\n'))}>{t('details.copy')}</button>
    </details>
  {/if}

  <footer><a href="./licenses.txt">{t('licenses')}</a></footer>
</main>

<style>
  main { box-sizing: border-box; max-width: 40rem; margin: 0 auto; padding: var(--gap); display: grid; grid-template-columns: minmax(0, 1fr); gap: var(--gap); overflow-wrap: anywhere; }
  header { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; }
  h1 { flex: 1 1 12rem; margin: 0; font-size: 1.4rem; }
  p, ol { margin: 0 0 8px; }
  .card { margin: 0; }
  .danger { background: var(--red); color: var(--redink); border-color: currentColor; }
  .good { background: var(--green); color: var(--greenink); }
  .warn { background: var(--amber); color: var(--amberink); }
  .note { padding: 6px 10px; border-radius: var(--radius); }
  .good a { color: inherit; }
  label { display: flex; gap: 10px; align-items: center; min-height: var(--target); font-weight: 700; }
  input { flex: none; width: 20px; height: 20px; }
  button, select { min-height: var(--target); max-width: 100%; padding: 6px 14px; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); font: inherit; }
  button { font-weight: 700; cursor: pointer; }
  button:disabled { color: var(--muted); cursor: default; }
  .main:not(:disabled) { background: var(--lime); color: var(--limeink); }
  .erase { background: var(--redink); color: var(--red); }
  .row { display: flex; flex-wrap: wrap; gap: 8px; }
  dl { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 4px 12px; margin: 0; }
  dd { margin: 0; font-weight: 700; }
  progress { width: 100%; height: 16px; accent-color: var(--greenink); }
  summary { min-height: var(--target); line-height: var(--target); cursor: pointer; }
  pre { max-height: 16rem; overflow: auto; padding: 8px; background: var(--paper); border: 1px solid var(--line); border-radius: var(--radius); font: .75rem var(--font-mono); white-space: pre-wrap; }
  footer { font-size: .81rem; }
</style>
