<script lang="ts">
  import type { Snippet } from 'svelte';
  import InstallerForm, { resourceEnd, resourceLoading } from './InstallerForm.svelte';
  import type { createConnection } from './lib/connection.svelte';
  import { t } from './lib/i18n.svelte';
  import type { createSystem } from './lib/system.svelte';

  // The whole form of one document of the system record. `name` tells its Save button from the others of the page.
  type Settings = ReturnType<typeof createSystem>;
  let { connection, settings, name, ready = true, children }: {
    connection: ReturnType<typeof createConnection>; settings: Settings; name: string; ready?: boolean;
    children: Snippet<[NonNullable<Settings['stored']>, boolean]>;
  } = $props();
  const disabled = $derived(!connection.health.installerActions || settings.saving);
  const blocked = $derived(disabled || settings.reading || !ready);

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!blocked) void settings.save();
  }
</script>

{#if settings.stored}
  <InstallerForm onsubmit={submit}>
    {@render children(settings.stored, disabled)}
    {@render resourceEnd(settings, false, blocked, undefined, t('system.save') + ' – ' + name)}
  </InstallerForm>
{:else}
  {@render resourceLoading(!!settings.readError, connection.health.installerActions, () => settings.reread())}
{/if}
