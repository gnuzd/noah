<script lang="ts">
  import Badge from "$lib/components/ui/Badge.svelte";
  import { cn } from "$lib/utils/cn";

  type Variant = "success" | "warning" | "error" | "neutral";

  let {
    status,
    label,
    dotOnly = false,
    class: cls = "",
  }: { status: string; label?: string; dotOnly?: boolean; class?: string } = $props();

  const MAP: Record<string, Variant> = {
    running: "success",
    online: "success",
    success: "success",
    active: "success",
    ok: "success",
    deploying: "warning",
    building: "warning",
    pending: "warning",
    connecting: "warning",
    restarting: "warning",
    stopped: "neutral",
    exited: "neutral",
    none: "neutral",
    unknown: "neutral",
    error: "error",
    failed: "error",
    offline: "error",
    fail: "error",
  };

  const TONE = {
    success: "bg-success",
    warning: "bg-warning",
    error: "bg-error",
    neutral: "bg-muted",
  };

  const variant = $derived(MAP[status] ?? "neutral");
</script>

{#if dotOnly}
  <span
    class={cn("inline-block size-[7px] shrink-0 rounded-full", TONE[variant], cls)}
    aria-hidden="true"
  ></span>
{:else}
  <Badge {variant} class={cls}>
    <span class={cn("size-1.5 rounded-full", TONE[variant])} aria-hidden="true"></span>
    {label ?? status}
  </Badge>
{/if}
