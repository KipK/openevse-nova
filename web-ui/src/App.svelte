<script lang="ts">
  import { onMount } from 'svelte';
  import Charge from './Charge.svelte';
  import { createConnection } from './lib/connection.svelte';
  import { createCommandRunner } from './lib/commands.svelte';

  const connection = createConnection();
  const runner = createCommandRunner(connection);

  onMount(() => {
    connection.start();
    return () => {
      runner.teardown();
      connection.teardown();
    };
  });
</script>

<Charge {connection} {runner} />
