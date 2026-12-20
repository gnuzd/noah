<script lang="ts">
  import { Camera } from "@lucide/svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import type { Service } from "$lib/store.svelte";
  import { CARD, CARD_HEAD, CLIP, HINT, TD, TH } from "$lib/ui";

  let { service }: { service: Service } = $props();

  const volumes = $derived(service.volumes);
</script>

<div class="flex flex-col gap-3">
  <div class={CARD}>
    <div class={CARD_HEAD}>
      <p class="text-[12px] font-medium">Volumes</p>
      <div class="flex items-center gap-2">
        <span class={HINT}>restic → remote object storage, deduplicated</span>
        <Button variant="outline" size="sm" disabled title="Snapshots are not taken yet">
          <Camera size={13} /> Snapshot now
        </Button>
      </div>
    </div>

    {#if volumes.length === 0}
      <p class="px-4 py-6 text-[12px] text-muted">This service declares no named volumes.</p>
    {:else}
      <table class="w-full border-collapse text-[12px]">
        <thead>
          <tr class="border-b">
            <th class="{TH} h-8 pl-4">Volume</th>
            <th class={TH}>Mount</th>
            <th class="{TH} text-right">Size</th>
            <th class="{TH} text-right">Snapshots</th>
            <th class={TH}>Last</th>
            <th class="{TH} pr-4"></th>
          </tr>
        </thead>
        <tbody>
          {#each volumes as volume (volume.name)}
            <tr class="border-b border-base-300/60 last:border-0 hover:bg-base-200/60">
              <td class="{TD} {CLIP} pl-4 font-mono text-[11px]" title={volume.name}>{volume.name}</td>
              <td class="{TD} {CLIP} font-mono text-[11px] text-muted" title={volume.mount}>{volume.mount}</td>
              <td class="{TD} text-right tabular-nums text-muted">{volume.size}</td>
              <td class="{TD} text-right tabular-nums">{volume.snapshots}</td>
              <td class="{TD} text-muted">{volume.last}</td>
              <td class="{TD} pr-4 text-right">
                <Button
                  variant="ghost"
                  size="sm"
                  class="h-6 px-1.5 text-[11px]"
                  disabled
                  title="Nothing has been snapshotted yet"
                >
                  Restore
                </Button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}

    <p class="border-t px-4 py-2.5 text-[11px] leading-4 text-muted">
      These are the volumes the host reports, with their real sizes. Taking a snapshot and restoring
      one are not wired up yet, so both stay disabled. Volume snapshots will share the same
      repository as database dumps, so restic dedupes across services.
    </p>
  </div>
</div>
