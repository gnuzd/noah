<script lang="ts">
  import type { HTMLTextareaAttributes } from "svelte/elements";
  import { cn } from "$lib/utils/cn";

  type Props = HTMLTextareaAttributes & {
    value?: string;
    /** Monospace text, for compose files and expressions. */
    mono?: boolean;
  };

  let { value = $bindable(""), mono = false, class: cls = "", ...rest }: Props = $props();
</script>

<textarea
  bind:value
  class={cn(
    "w-full resize-none rounded-field border bg-base-100 px-2.5 py-1.5 text-[13px] text-base-content transition-colors placeholder:text-muted hover:border-base-content/25 focus:border-primary focus:outline-none disabled:pointer-events-none disabled:opacity-50",
    mono && "font-mono text-[11.5px] leading-5",
    cls,
  )}
  {...rest}
></textarea>
