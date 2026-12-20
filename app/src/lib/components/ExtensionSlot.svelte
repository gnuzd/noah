<script lang="ts">
  import { extensionsFor, type ExtensionSlot } from "$lib/extensions.svelte";

  let { slot, ...rest }: { slot: ExtensionSlot; [key: string]: unknown } = $props();
  const extensions = $derived(extensionsFor(slot));
</script>

{#each extensions as extension}
  {@const Component = extension.component}
  <Component {...rest} />
{/each}
