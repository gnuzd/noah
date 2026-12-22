<script lang="ts">
  import { Play, RotateCw, Square, Trash2 } from "@lucide/svelte";
  import { goto } from "$app/navigation";
  import Button from "$lib/components/ui/Button.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import Status from "$lib/components/ui/Status.svelte";
  import Switch from "$lib/components/ui/Switch.svelte";
  import { busy, removeContainers, restart, servicePath, start, stop } from "$lib/store.svelte";
  import type { Container, Service } from "$lib/store.svelte";
  import { toast } from "$lib/utils/toast.svelte";
  import { CARD, CARD_HEAD, CLIP, HINT, TD, TH } from "$lib/ui";

  let { service }: { service: Service } = $props();

  const containers = $derived(service.containers);
  const running = $derived(containers.filter((c) => c.state === "running").length);
  /** Every verb goes through one round trip, so the buttons die on the click that
   * started it rather than on the answer. */
  const working = () => busy(service) || service.status === "deploying";

  // Remove acts on the compose service, so every replica of the clicked row goes.
  let target = $state<string | null>(null);
  let images = $state(false);
  let volumes = $state(false);
  const doomed = $derived(target ? containers.filter((c) => c.service === target) : []);

  function openRemove(container: Container) {
    target = container.service ?? null;
    images = false;
    volumes = false;
  }
</script>

<div class={CARD}>
  <div class={CARD_HEAD}>
    <div class="flex items-center gap-2">
      <p class="text-[12px] font-medium">Containers</p>
      <Status status={service.status} />
    </div>
    <div class="flex items-center gap-2">
      <span class={HINT}>{running}/{containers.length} running</span>
      <Button variant="ghost" size="sm" disabled={working()} onclick={() => restart(service)}>
        <RotateCw size={13} /> Restart stack
      </Button>
      {#if service.status === "running"}
        <Button variant="ghost" size="sm" disabled={working()} onclick={() => stop(service)}>
          <Square size={12} /> Stop
        </Button>
      {:else}
        <Button variant="ghost" size="sm" disabled={working()} onclick={() => start(service)}>
          <Play size={12} /> Start
        </Button>
      {/if}
    </div>
  </div>

  {#if containers.length === 0}
    <p class="px-4 py-6 text-[12px] text-muted">No containers. docker compose up has not run yet.</p>
  {:else}
    <table class="w-full border-collapse text-[12px]">
      <thead>
        <tr class="border-b">
          <th class="{TH} h-8 pl-4">Service</th>
          <th class={TH}>Container</th>
          <th class={TH}>Image</th>
          <th class={TH}>State</th>
          <th class="{TH} text-right">CPU</th>
          <th class="{TH} text-right">Memory</th>
          <th class={TH}>Uptime</th>
          <th class="{TH} pr-4"></th>
        </tr>
      </thead>
      <tbody>
        {#each containers as container (container.id)}
          <tr class="border-b border-base-300/60 last:border-0 hover:bg-base-200/60">
            <td class="{TD} {CLIP} pl-4 font-medium" title={container.service ?? ""}>
              {container.service ?? "—"}
            </td>
            <td class="{TD} {CLIP} font-mono text-[11px] text-muted" title={container.name}>
              {container.name}
            </td>
            <td class="{TD} {CLIP} font-mono text-[11px] text-muted" title={container.image}>
              {container.image}
            </td>
            <td class={TD}><Status status={container.state} /></td>
            <td class="{TD} text-right tabular-nums text-muted">{container.cpu}</td>
            <td class="{TD} text-right tabular-nums text-muted">{container.mem}</td>
            <td class="{TD} text-muted">{container.uptime}</td>
            <td class="{TD} pr-4">
              <div class="flex items-center justify-end gap-1">
                <Button
                  variant="ghost"
                  size="sm"
                  class="h-6 px-1.5 text-[11px]"
                  disabled={working()}
                  onclick={() => toast.success(`Restarting ${container.name}`)}
                >
                  <RotateCw size={12} />
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  class="h-6 px-1.5 text-[11px]"
                  disabled={busy(service) || !container.service}
                  onclick={() => openRemove(container)}
                >
                  <Trash2 size={12} />
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  class="h-6 px-1.5 text-[11px]"
                  onclick={() => void goto(servicePath(service, "logs"))}
                >
                  Logs
                </Button>
              </div>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}

  <p class="border-t px-4 py-2.5 font-mono text-[10px] text-muted">
    docker compose -p {service.name} ps --format json
  </p>

  <ModalWrapper
    open={target !== null}
    title="Remove containers"
    size="sm"
    onclose={() => (target = null)}
  >
    <p class="text-[12.5px] leading-5 text-muted">
      Stops and removes {doomed.length}
      {doomed.length === 1 ? "container" : "containers"} for
      <span class="font-mono font-medium text-base-content">{target}</span>. The compose file is
      left alone — the next <span class="font-mono">up</span> recreates them.
    </p>
    <div class="mt-3 space-y-2">
      <label class="flex items-center justify-between gap-3 rounded-field border px-3 py-2">
        <span class="text-[12px]">
          Images
          <span class="block text-[11px] text-muted">
            Also run <span class="font-mono">docker rmi</span> on what these containers ran, even
            if another stack uses it.
          </span>
        </span>
        <Switch bind:checked={images} />
      </label>
      <label class="flex items-center justify-between gap-3 rounded-field border px-3 py-2">
        <span class="text-[12px]">
          Volumes
          <span class="block text-[11px] text-muted">
            Also drops anonymous volumes attached to these containers. Named volumes stay.
          </span>
        </span>
        <Switch bind:checked={volumes} />
      </label>
    </div>
    <div class="mt-4 flex justify-end gap-2">
      <Button variant="ghost" size="sm" onclick={() => (target = null)}>Cancel</Button>
      <Button
        variant="danger"
        size="sm"
        onclick={() => {
          if (target) void removeContainers(service, target, { images, volumes });
          target = null;
        }}
      >
        <Trash2 size={13} /> Remove
      </Button>
    </div>
  </ModalWrapper>
</div>
