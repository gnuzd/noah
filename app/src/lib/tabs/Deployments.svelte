<script lang="ts">
  import { onMount } from "svelte";
  import { RefreshCw, Rocket } from "@lucide/svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Status from "$lib/components/ui/Status.svelte";
  import { busy, deploy, jobFor, loadRuns, runsOf } from "$lib/store.svelte";
  import type { Service } from "$lib/store.svelte";
  import { CARD, CARD_HEAD, CLIP, HINT, TD, TH } from "$lib/ui";

  let { service }: { service: Service } = $props();

  const runs = $derived(runsOf(service));
  const job = $derived(jobFor(service));
  const deployJob = $derived(job?.action === "deploy" ? job : undefined);

  const when = (seconds: number) =>
    new Date(seconds * 1000).toLocaleString(undefined, {
      month: "short",
      day: "numeric",
      hour: "2-digit",
      minute: "2-digit",
    });

  // The host keeps no deploy history, so when this app never ran one, the
  // containers that are up right now stand in for the last deployment.
  const rows = $derived(
    runs.length
      ? runs.map((run) => ({
          id: run.id,
          started: when(run.started),
          took: `${run.seconds}s`,
          image: run.image,
          status: run.status,
        }))
      : service.containers
          .filter((container) => container.state === "running")
          .map((container) => ({
            id: container.id,
            started: container.uptime,
            took: "—",
            image: container.image,
            status: "running",
          })),
  );

  onMount(() => void loadRuns(service));

  // A deploy finished: the header swapped the service out, so read again.
  $effect(() => {
    service.status;
    void loadRuns(service);
  });
</script>

<div class={CARD}>
  <div class={CARD_HEAD}>
    <p class="text-[12px] font-medium">Deployments</p>
    <div class="flex items-center gap-2">
      <span class={HINT}>
        {runs.length ? `${runs.length} recent` : rows.length ? "running now" : "no runs yet"}
      </span>
      <Button
        variant="ghost"
        size="sm"
        disabled={busy(service)}
        onclick={() => deploy(service)}
      >
        <Rocket size={12} /> Deploy
      </Button>
    </div>
  </div>
  {#if deployJob?.running}
    <div class="max-h-40 overflow-y-auto border-t px-4 py-2 font-mono text-[11px] leading-4">
      {#each deployJob.lines as line, index (index)}
        <p class="truncate text-muted">{line}</p>
      {/each}
      <p class="mt-1 text-primary">working…</p>
    </div>
  {/if}
  {#if rows.length === 0}
    <p class="px-4 py-6 text-[12px] text-muted">
      Nothing deployed from this app yet. <span class="text-base-content/60">Deploy runs
      <span class="font-mono">docker compose up -d</span> in <span class="font-mono">/opt/noah/{service.name}</span>
      and the run is listed here.</span>
    </p>
  {:else}
    <table class="w-full border-collapse text-[12px]">
      <thead>
        <tr class="border-b">
          <th class="{TH} pl-4">Started</th>
          <th class={TH}>Took</th>
          <th class={TH}>Image</th>
          <th class="{TH} pr-4 text-right">Result</th>
        </tr>
      </thead>
      <tbody>
        {#each rows as row (row.id)}
          <tr class="border-b border-base-300/60 last:border-0 hover:bg-base-200/60">
            <td class="{TD} pl-4">{row.started}</td>
            <td class="{TD} tabular-nums text-muted">{row.took}</td>
            <td class="{TD} {CLIP} font-mono text-[11px] text-muted" title={row.image}>{row.image}</td>
            <td class="{TD} pr-4">
              <div class="flex justify-end"><Status status={row.status} /></div>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p class="flex items-center gap-1.5 border-t px-4 py-2 text-[11px] text-muted">
      <RefreshCw size={11} />
      {runs.length
        ? "kept for this machine — the host only remembers what is running now"
        : "read from the running containers — deploy here to keep the run"}
    </p>
  {/if}
</div>
