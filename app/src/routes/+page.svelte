<script lang="ts">
  import { Plus } from "@lucide/svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Status from "$lib/components/ui/Status.svelte";
  import AddServerDialog from "$lib/shell/AddServerDialog.svelte";
  import { db, servicesOf } from "$lib/store.svelte";
  import { BODY, CARD, CLIP, LABEL, PAGE, PAGE_HEAD, TD, TH, WIDTH } from "$lib/ui";

  let adding = $state(false);

  const services = $derived(db.services);
  const stats = $derived([
    { label: "Servers", value: db.servers.filter((s) => s.status === "online").length, total: db.servers.length },
    { label: "Services", value: services.length },
    { label: "Running", value: services.filter((s) => s.status === "running").length },
    { label: "Containers", value: services.reduce((n, s) => n + s.containers.length, 0) },
  ]);
</script>

<div class={PAGE}>
  <header class="{PAGE_HEAD} flex items-center gap-3">
    <div>
      <h1 class="text-[15px] font-semibold tracking-tight">Servers</h1>
      <p class="mt-0.5 text-[12px] text-muted">Machines reached over SSH. Nothing runs here.</p>
    </div>
    <Button class="ml-auto" size="sm" onclick={() => (adding = true)}>
      <Plus size={13} />
      Add server
    </Button>
  </header>

  <div class={BODY}>
    <div class={WIDTH}>
      <div class="grid grid-cols-4 gap-2">
        {#each stats as stat (stat.label)}
          <div class="{CARD} px-3 py-2.5">
            <p class={LABEL}>{stat.label}</p>
            <p class="mt-1 text-[20px] font-semibold tracking-tight tabular-nums">
              {stat.value}{#if stat.total !== undefined}<span class="text-[12px] font-normal text-muted">
                  / {stat.total}</span
                >{/if}
            </p>
          </div>
        {/each}
      </div>

      <div class={CARD}>
        <table class="w-full border-collapse text-[12px]">
          <thead class="border-b">
            <tr>
              <th class="{TH} h-8 pl-4">Server</th>
              <th class={TH}>Host</th>
              <th class="{TH} text-right">Services</th>
              <th class="{TH} text-right">Containers</th>
              <th class="{TH} pr-4 text-right">Status</th>
            </tr>
          </thead>
          <tbody>
            {#each db.servers as server (server.id)}
              {@const svcs = servicesOf(server.id)}
              <tr class="border-b border-base-300/60 last:border-0 hover:bg-base-200/60">
                <td class={TD}>
                  <a
                    href="/servers/{server.id}"
                    class="{CLIP} block font-medium hover:text-primary"
                    title={server.name}>{server.name}</a
                  >
                </td>
                <td class="{TD} {CLIP} font-mono text-[11px] text-muted" title={server.host}>{server.host}</td>
                <td class="{TD} text-right tabular-nums">{svcs.length}</td>
                <td class="{TD} text-right tabular-nums">
                  {svcs.reduce((n, s) => n + s.containers.length, 0)}
                </td>
                <td class="{TD} pr-4 text-right"><Status status={server.status} /></td>
              </tr>
            {/each}
          </tbody>
        </table>

        {#if db.servers.length === 0}
          <div class="flex flex-col items-center gap-2 px-4 py-10 text-center">
            <p class="text-[13px] font-medium">No servers yet</p>
            <p class="max-w-[320px] text-[11px] leading-4 text-muted">
              Add a VPS and noah installs its engine plus a Traefik gateway over SSH.
            </p>
            <Button size="sm" class="mt-1" onclick={() => (adding = true)}>
              <Plus size={13} /> Add server
            </Button>
          </div>
        {/if}
      </div>
    </div>
  </div>
</div>

<AddServerDialog bind:open={adding} />
