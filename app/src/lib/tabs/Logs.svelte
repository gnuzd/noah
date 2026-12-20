<script lang="ts">
  import { RefreshCw, Search } from "@lucide/svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Dropdown from "$lib/components/ui/Dropdown.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import Switch from "$lib/components/ui/Switch.svelte";
  import { busy, composeServices, loadLogs, logsLoading, startFollow, stopFollow } from "$lib/store.svelte";
  import type { LogLevel, Service } from "$lib/store.svelte";
  import { cn } from "$lib/utils/cn";
  import { CARD, CARD_HEAD, HINT } from "$lib/ui";

  let { service }: { service: Service } = $props();

  const LEVELS: (LogLevel | "all")[] = ["all", "info", "warn", "error", "debug"];

  let level = $state<LogLevel | "all">("all");
  let query = $state("");
  let follow = $state(true);
  // Docker logs are per compose service: the tab follows one at a time, never
  // the whole stack. The compose file names them before the first run.
  const targets = $derived(composeServices(service));
  let container = $state("");

  // A compose save can drop the service whose logs are open; fall to the first.
  $effect(() => {
    if (!targets.includes(container)) container = targets[0] ?? "";
  });

  $effect(() => {
    if (!container) return;
    if (!follow) {
      stopFollow(service);
      void refresh();
      return;
    }
    // `docker compose logs -f --tail 200` carries the backlog itself, so a
    // second one-shot read only doubles the ssh round trip.
    void startFollow(service, container);
    return () => stopFollow(service);
  });
  const loading = $derived(logsLoading(service));
  let inspected = $state<{ at: string; json: string } | null>(null);

  async function refresh() {
    try {
      await loadLogs(service, container);
    } catch (failure) {
      console.error(failure);
    }
  }

  const lines = $derived(
    service.logs.filter(
      (line) =>
        (level === "all" || line.level === level) &&
        (!query.trim() || line.msg.toLowerCase().includes(query.trim().toLowerCase())),
    ),
  );

  /** Log lines are often structured; the row itself cannot show that. */
  function asJson(msg: string): string | null {
    const start = msg.indexOf("{");
    if (start < 0) return null;
    try {
      return JSON.stringify(JSON.parse(msg.slice(start)), null, 2);
    } catch {
      return null;
    }
  }

  const TONE: Record<LogLevel, string> = {
    info: "text-muted",
    warn: "text-warning",
    error: "text-error",
    debug: "text-base-content/45",
  };
</script>

<div class={cn(CARD, "flex h-full min-h-0 flex-col overflow-hidden")}>
  <div class={CARD_HEAD}>
    <p class="text-[12px] font-medium">Logs</p>
    <div class="flex items-center gap-2">
      <span class={HINT}>
        {loading ? "reading…" : `${lines.length} lines · ${follow ? "following" : `last 200 · ${container || "…"}`}`}
      </span>
      <Button variant="ghost" size="sm" disabled={loading || busy(service)} onclick={refresh}>
        <RefreshCw size={12} class={loading ? "animate-spin" : ""} /> Refresh
      </Button>
    </div>
  </div>

  <div class="flex flex-wrap items-center gap-2 border-b px-4 py-2">
    <div class="flex items-center gap-1">
      {#each LEVELS as option (option)}
        <button
          class={cn(
            "h-6 rounded-field px-2 text-[11px] transition-colors",
            level === option ? "bg-base-300 font-medium text-base-content" : "text-muted hover:text-base-content",
          )}
          onclick={() => (level = option)}
        >
          {option}
        </button>
      {/each}
    </div>
    <Dropdown
      class="w-[200px]"
      size="sm"
      clearable={false}
      aria-label="Compose service"
      options={targets.map((name) => ({ value: name, label: name }))}
      bind:value={container}
    />
    <div class="ml-auto flex items-center gap-3">
      <label class="flex items-center gap-1.5 text-[11px] text-muted">
        <Switch bind:checked={follow} />
        follow
        <span class="text-base-content/40">— live, until you switch it off</span>
      </label>
      <div class="relative">
        <Search size={12} class="pointer-events-none absolute top-2 left-2 text-muted" />
        <Input class="h-7 w-[180px] pl-6 text-[11px]" bind:value={query} placeholder="Filter…" />
      </div>
    </div>
  </div>

  <div class="relative min-h-0 flex-1">
    <div class="absolute inset-0 overflow-x-hidden overflow-y-auto px-4 py-3 font-mono text-[11px] leading-5 select-text">
      {#each lines as line, i (i)}
        {@const json = asJson(line.msg)}
        {#if json}
          <button
            class="flex w-full gap-3 rounded px-1 text-left whitespace-pre-wrap transition-colors hover:bg-base-200/60"
            onclick={() => (inspected = { at: line.at, json })}
          >
            <span class="shrink-0 text-muted/70">{line.at}</span>
            <span class={cn("w-9 shrink-0 uppercase", TONE[line.level])}>{line.level}</span>
            <span class="min-w-0 flex-1 break-words">{line.msg}</span>
            <span class="shrink-0 text-muted/50">json</span>
          </button>
        {:else}
          <div class="flex gap-3 whitespace-pre-wrap px-1">
            <span class="shrink-0 text-muted/70">{line.at}</span>
            <span class={cn("w-9 shrink-0 uppercase", TONE[line.level])}>{line.level}</span>
            <span class="min-w-0 flex-1 break-words">{line.msg}</span>
          </div>
        {/if}
      {:else}
        <p class="py-6 text-muted">
          {loading
            ? "Reading…"
            : service.logs.length
              ? "No lines match the filter."
              : "No output from this container yet."}
        </p>
      {/each}
    </div>

    {#if loading}
      <div
        class="pointer-events-none absolute inset-0 flex items-center justify-center bg-base-100/70 backdrop-blur-[1px]"
      >
        <span class="flex items-center gap-2 rounded-field bg-base-200 px-3 py-1.5 text-muted">
          <RefreshCw size={12} class="animate-spin" />
          reading {container || "logs"}…
        </span>
      </div>
    {/if}
  </div>
</div>

<ModalWrapper
  open={inspected !== null}
  title={`Log line · ${inspected?.at ?? ""}`}
  size="lg"
  onclose={() => (inspected = null)}
>
  <pre class="max-h-[60vh] overflow-auto rounded-field bg-base-200 p-3 font-mono text-[11px] leading-5 whitespace-pre select-text">{inspected?.json ?? ""}</pre>
</ModalWrapper>
