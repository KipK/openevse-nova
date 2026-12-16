<script lang="ts">
  import { onMount } from 'svelte';
  import { t } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import { ApiError } from './lib/api';
  import { installerError, uncertain } from './lib/system.svelte';
  import type { ConsoleMessage, createConnection } from './lib/connection.svelte';

  type Connection = ReturnType<typeof createConnection>;
  let { consoleStream, unlocked }: {
    consoleStream: Pick<Connection, 'onConsole' | 'subscribe' | 'unsubscribe' | 'api' | 'health' | 'streamGeneration'>;
    unlocked: boolean;
  } = $props();
  const filters = ['all', 'rapi', 'console', 'log'] as const;
  type Filter = typeof filters[number];
  type Line = { kind: Exclude<Filter, 'all'>; text: string };
  type Entry = Line | { kind: 'replay' | 'restart' | 'history' } | { kind: 'dropped'; count: number };
  type Answer = {
    id: number;
    command: string;
    outcome: 'ok' | 'nk' | 'unconfirmed' | 'link_lost' | 'expired';
    reply: string;
    effect: 'none' | 'restored' | 'kept' | 'not_undone';
  };
  type Action = { rapi_console: boolean } | { command: string };
  type Failure = { key: string; duration?: string; volatileOnly?: boolean };

  // Bound both the DOM size and retained history, including markers.
  const MAX_ENTRIES = 2000;
  const MAX_COMMAND_BYTES = 32;
  const OPTION_PATH = '/api/v1/installer/console';
  const encoder = new TextEncoder();
  const refusalReasons: readonly string[] = [
    'invalid', 'forbidden', 'managed', 'unmanaged', 'unsupported', 'above_installer_max',
    'fault', 'charging', 'stale', 'capacity_mismatch', 'too_soon',
  ];
  let entries = $state.raw<Entry[]>([]);
  let filter = $state<Filter>('all');
  const visible = $derived(filter === 'all' ? entries : entries.filter(entry => !('text' in entry) || entry.kind === filter));
  let following = $state(true);
  let log = $state<HTMLDivElement>();
  let input = $state<HTMLInputElement>();
  let overlong = $state(false);
  let hasText = $state(false);
  let boot: string | undefined;
  let writeEpoch = 0;
  let option = $state.raw<{ stream: number; enabled: boolean }>();
  let pending = $state(false);
  let answer = $state.raw<Answer>();
  let failure = $state.raw<Failure>();
  const online = $derived(consoleStream.health.installerActions);
  const enabled = $derived(online && option?.stream === consoleStream.streamGeneration ? option?.enabled : undefined);
  const canWrite = $derived(unlocked && online && !pending);

  function receive(message: ConsoleMessage) {
    const added: Entry[] = [];
    if (boot !== undefined && boot !== message.boot) {
      added.push({ kind: 'restart' });
      writeEpoch++;
      clearCommand();
      answer = undefined;
      failure = undefined;
    } else if (message.restarted) {
      added.push({ kind: boot === undefined ? 'replay' : 'history' });
    }
    boot = message.boot;
    option = { stream: consoleStream.streamGeneration, enabled: message.rapi_console };
    if (message.dropped > 0) added.push({ kind: 'dropped', count: message.dropped });
    for (const text of message.text.split('\n')) {
      if (!text) continue;
      const target = /^\s*\d+\s+(?:(?:TRACE|DEBUG|INFO|WARN|ERROR)\s+)?(rapi|console):/.exec(text)?.[1];
      added.push({ kind: target === 'rapi' || target === 'console' ? target : 'log', text });
    }
    if (added.length) entries = [...entries, ...added].slice(-MAX_ENTRIES);
  }

  onMount(() => {
    const removeListener = consoleStream.onConsole(receive);
    consoleStream.subscribe(null);
    return () => {
      writeEpoch++;
      removeListener();
      consoleStream.unsubscribe();
    };
  });

  $effect(() => {
    if (!unlocked) {
      answer = undefined;
      if (failure?.key !== 'auth.ended') failure = undefined;
    }
    if (!unlocked || !enabled) clearCommand();
  });

  $effect(() => {
    // Svelte has rendered these entries before effects run.
    if (log && visible.length && following) log.scrollTop = log.scrollHeight;
  });

  function jumpToLatest() { following = true; }

  function clearCommand() {
    if (input) input.value = '';
    hasText = false;
    overlong = false;
  }

  function readCommand(value: string) {
    hasText = !!value.trim();
    overlong = encoder.encode(value).length > MAX_COMMAND_BYTES;
  }

  function refusal(error: ApiError): Failure {
    if (error.code === 'command_refused') {
      const { reason, retry_after_s, hint } = error.details;
      if (typeof reason === 'string' && refusalReasons.includes(reason)) {
        return {
          key: 'developer.refusal.' + reason,
          duration: reason === 'too_soon' && typeof retry_after_s === 'number' && retry_after_s > 0
            ? formatDuration(retry_after_s) : undefined,
          volatileOnly: reason === 'forbidden' && typeof hint === 'string',
        };
      }
      return { key: 'developer.refusal.command_refused' };
    }
    if (error.code === 'not_sent') return { key: 'auth.not_sent' };
    if (error.status === 401) return { key: 'auth.ended' };
    if (uncertain(error)) return { key: 'developer.outcome_unknown' };
    if (error.code === 'console_disabled' || error.code === 'link_not_ready' || error.code === 'busy') {
      return { key: 'developer.refusal.' + error.code };
    }
    return { key: 'auth.failed' };
  }

  async function perform(action: Action) {
    const command = 'command' in action;
    if (!canWrite || command && !enabled) return;
    pending = true;
    failure = undefined;
    if (command) answer = undefined;
    const started = writeEpoch;
    const stream = consoleStream.streamGeneration;
    const currentStream = () => stream === consoleStream.streamGeneration;
    try {
      if (command) {
        const result = await consoleStream.api.installer<Answer>('POST', OPTION_PATH + '/rapi', action);
        if (unlocked && started === writeEpoch) answer = result;
      } else {
        const result = await consoleStream.api.installer<{ rapi_console: boolean }>('PUT', OPTION_PATH, action);
        if (typeof result?.rapi_console !== 'boolean') throw new ApiError('bad_response', 200);
        if (unlocked && started === writeEpoch && currentStream()) option = { stream, enabled: result.rapi_console };
      }
    } catch (reason) {
      if (started === writeEpoch) {
        const error = installerError(reason);
        if (currentStream() && error.code === 'console_disabled') option = { stream, enabled: false };
        if (currentStream() && !command && uncertain(error)) option = undefined;
        failure = refusal(error);
      }
    } finally {
      pending = false;
    }
  }

  function send(event: SubmitEvent) {
    event.preventDefault();
    if (!canWrite || !enabled || !input) return;
    const command = input.value;
    readCommand(command);
    if (!hasText || overlong) return;
    clearCommand();
    void perform({ command });
  }
</script>

<div class="toolbar">
  <label>{t('developer.filter')}
    <select bind:value={filter}>
      {#each filters as target (target)}
        <option value={target}>{t('developer.filter.' + target)}</option>
      {/each}
    </select>
  </label>
  <button type="button" disabled={following} onclick={jumpToLatest}>{t('developer.latest')}</button>
</div>
<!-- svelte-ignore a11y_no_noninteractive_tabindex (The scrollable log needs keyboard focus.) -->
<div class="log" role="log" aria-label={t('developer.log')} aria-live="off" tabindex="0" bind:this={log}
  onscroll={event => {
    const element = event.currentTarget;
    following = element.scrollHeight - element.scrollTop - element.clientHeight <= 2;
  }}>
  {#each visible as entry (entry)}
    {#if 'text' in entry}
      <div>{entry.text}</div>
    {:else}
      <div class="marker">{t('developer.marker.' + entry.kind, entry.kind === 'dropped' ? { count: entry.count } : undefined)}</div>
    {/if}
  {:else}
    <p>{t(entries.length ? 'developer.no_matches' : 'developer.waiting')}</p>
  {/each}
</div>
<div class="controls">
  <p>{t('developer.public')}</p>
  {#if !online}<p role="status">{t(consoleStream.health.banner?.key ?? 'charge.status.waiting')}</p>{/if}
  {#if unlocked}
    <div class="toolbar">
      <strong>{t('developer.commands')}</strong>
      <button type="button" role="switch" aria-checked={enabled === true} aria-label={t('developer.commands')}
        aria-describedby="console-lifetime" disabled={!canWrite} onclick={() => perform({ rapi_console: enabled !== true })}>
        {t(enabled === undefined ? 'developer.unknown' : enabled ? 'developer.on' : 'developer.off')}
      </button>
    </div>
    <p id="console-lifetime">{t('developer.lifetime')}</p>
    {#if enabled}
      <form method="post" onsubmit={send}>
        <label for="console-command">{t('developer.command')}</label>
        <div class="command">
          <input id="console-command" maxlength={MAX_COMMAND_BYTES} bind:this={input} autocomplete="off" autocapitalize="off" spellcheck="false"
            disabled={!canWrite} aria-invalid={overlong} aria-describedby={overlong ? 'console-lcd console-length' : 'console-lcd'}
            oninput={event => readCommand(event.currentTarget.value)} />
          <button type="submit" disabled={!canWrite || !hasText || overlong}>{t('developer.send')}</button>
        </div>
        {#if overlong}<p id="console-length" role="status">{t('developer.length', { count: MAX_COMMAND_BYTES })}</p>{/if}
        <p id="console-lcd">{t('developer.lcd')}</p>
      </form>
    {/if}
  {:else}
    <p>{t('developer.locked')} <a href="#installer">{t('nav.installer')}</a></p>
  {/if}
  {#if pending}<p role="status">{t('auth.busy')}</p>{/if}
  {#if failure}
    <p class="notice" role="status">
      {t(failure.key)}
      {#if failure.duration} {t('auth.wait', { duration: failure.duration })}{/if}
      {#if failure.volatileOnly} {t('developer.volatile_only')}{/if}
    </p>
  {:else if answer && unlocked}
    <div class="answer" role="status">
      <strong>{t('developer.answer', { id: answer.id, command: answer.command })}</strong>
      <p>{t('developer.outcome.' + answer.outcome)}</p>
      {#if answer.reply}<code>{answer.reply}</code>{/if}
      <p>{t('developer.effect.' + answer.effect)}</p>
    </div>
  {/if}
</div>

<style>
  .toolbar, .command { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px; }
  .toolbar label { display: flex; align-items: center; gap: 10px; }
  .toolbar, .controls { padding: 8px 16px; background: var(--paper); }
  .controls .toolbar { padding: 0; }
  .log { flex: 1 1 0; min-height: 7rem; overflow: auto; padding: 12px 16px; border-block: 1px solid var(--line); font: .9rem/1.5 var(--font-mono); white-space: pre-wrap; overflow-wrap: anywhere; }
  .marker { color: var(--amberink); background: var(--amber); }
  .controls { display: grid; gap: 6px; padding-bottom: max(10px, env(safe-area-inset-bottom)); }
  p { margin: 0; color: var(--muted); font-size: .9rem; }
  label { font-weight: 650; }
  button, select, input { box-sizing: border-box; min-height: var(--target); padding: 4px 10px; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); font: inherit; }
  button, select { cursor: pointer; }
  button[aria-checked="true"], button[type="submit"] { background: var(--lime); color: var(--limeink); }
  button:disabled { background: var(--bg); color: var(--muted); cursor: default; }
  input { flex: 1; min-width: 8ch; font: 1rem var(--font-mono); }
  form { display: grid; gap: 4px; }
  a { display: inline-flex; align-items: center; min-height: var(--target); }
  .notice, .answer { padding: 8px; border-radius: var(--radius); overflow-wrap: anywhere; }
  .notice { color: var(--amberink); background: var(--amber); }
  .answer { background: var(--bg); }
  .answer strong, .answer code { white-space: pre-wrap; }
</style>
