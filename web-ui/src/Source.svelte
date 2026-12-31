<script lang="ts">
  import type { Snippet } from 'svelte';
  import { t } from './lib/i18n.svelte';

  // Where one value comes from: nowhere, a topic (MQTT) or the reports of a sender (HTTP).
  let { id, kind, field, unit, http, topic = $bindable(), disabled, invalid, hint = '', saved, setHttp, chosen }: {
    id: string; kind: 'measurements' | 'vehicle'; field: string; unit: string; http: boolean; topic: string;
    disabled: boolean; invalid: boolean; hint?: string; saved: boolean; setHttp: (http: boolean) => void;
    /** More settings of the value, while it has a source. */
    chosen?: Snippet;
  } = $props();
  const endpoint = $derived(`POST ${location.origin}/api/v1/inputs/${kind}`);
  // MQTT chosen with no topic yet, and the topic put aside by another choice: a successful save forgets both.
  let picked = $state(false);
  let aside = $state('');
  // Only on a success: `saved` also falls back to false when the next save starts, which may be refused.
  $effect(() => {
    if (!saved) return;
    picked = false;
    aside = '';
  });
  const source = $derived(http ? 'http' : topic || picked ? 'mqtt' : 'off');

  function choose(next: string) {
    if (topic) aside = topic;
    picked = next === 'mqtt';
    topic = picked ? aside : '';
    setHttp(next === 'http');
  }
</script>

<label id={id + '-from'} for={id + '-source'}>{t('source.label')}</label>
<select id={id + '-source'} aria-labelledby="{id} {id}-from" aria-describedby={hint || undefined} value={source} {disabled}
  onchange={event => choose(event.currentTarget.value)}>
  <option value="off">{t('source.off')}</option>
  <option value="mqtt">{t('source.mqtt')}</option>
  <option value="http">{t('source.http')}</option>
</select>
{#if source === 'mqtt'}
  <label id={id + '-label'} for={id + '-topic'}>{t('measurements.topic')}</label>
  <!-- A topic emptied by hand stays a field to type in. -->
  <input id={id + '-topic'} bind:value={topic} oninput={() => picked = true} {disabled} autocapitalize="none" autocomplete="off"
    spellcheck="false" aria-labelledby="{id} {id}-label" aria-invalid={invalid}
    aria-describedby="{hint} {id}-error" />
  {#if invalid}<p id={id + '-error'} data-error role="status">{t('mqtt.invalid_topic')}</p>{/if}
{:else if http}
  <code>{endpoint}</code>
  <small>{t('source.field', { field, unit })}</small>
{/if}

{#if source !== 'off'}{@render chosen?.()}{/if}

<style>
  code { overflow-wrap: anywhere; font-family: var(--font-mono); }
</style>
