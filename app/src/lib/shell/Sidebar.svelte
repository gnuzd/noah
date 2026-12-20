<script lang="ts">
  import { page } from "$app/state";
  import { Box, Plus, Server as ServerIcon, Settings } from "@lucide/svelte";
  import Badge from "$lib/components/ui/Badge.svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import Status from "$lib/components/ui/Status.svelte";
  import AddServerDialog from "$lib/shell/AddServerDialog.svelte";
  import PlanDialog from "$lib/shell/PlanDialog.svelte";
  import { edition } from "$lib/extensions.svelte";
  import { db, license, serviceRoot, servicesOf, servicePath } from "$lib/store.svelte";
  import { cn } from "$lib/utils/cn";

  const ITEM =
    "flex h-7 items-center gap-2 rounded-field px-2 text-[12px] text-base-content/75 transition-colors hover:bg-base-200 hover:text-base-content";

  let filter = $state("");
  let adding = $state(false);
  let planning = $state(false);

  const official = $derived(edition.value?.name === "official");
  const PLAN = { free: "Free", pro: "Pro", team: "Team" } as const;
  const planName = $derived(license.value ? PLAN[license.value.plan] : "—");

  /** Compact plan line: current licence status and server allowance. */
  const summary = $derived.by(() => {
    const state = license.value;
    if (!state) return "Reading licence…";
    const labels = {
      active: "Active",
      grace: `Grace · ${state.status.kind === "grace" ? state.status.days_left : 0}d left`,
      expired: "Expired",
      wrong_machine: "Wrong machine",
      invalid: "Not valid",
      none: "No licence",
    } as const;
    const servers =
      state.limits.servers === null
        ? "Unlimited servers"
        : `${state.limits.servers} server${state.limits.servers === 1 ? "" : "s"}`;
    return `${labels[state.status.kind]} · ${servers}`;
  });

  const path = $derived(page.url.pathname);
  const query = $derived(filter.trim().toLowerCase());
  const servers = $derived(
    db.servers
      .map((server) => ({
        server,
        services: servicesOf(server.id).filter(
          (service) =>
            !query ||
            server.name.toLowerCase().includes(query) ||
            (service.displayName ?? service.name).toLowerCase().includes(query),
        ),
      }))
      .filter(
        ({ server, services }) =>
          !query || services.length > 0 || server.name.toLowerCase().includes(query),
      ),
  );
</script>

<aside class="flex w-[248px] shrink-0 flex-col rounded-box bg-base-100 p-3">
  <div class="flex items-center gap-1 pl-1">
    <p class="text-[11px] font-bold uppercase tracking-[0.04em] text-muted">Servers</p>
    <Button
      variant="ghost"
      size="sm"
      class="ml-auto size-[22px] px-0 text-muted"
      title="Add server"
      aria-label="Add server"
      onclick={() => (adding = true)}
    >
      <Plus size={14} />
    </Button>
  </div>

  <Input
    class="mt-1.5 mb-2 h-7 text-[12px]"
    placeholder="Filter servers and services…"
    aria-label="Filter servers and services"
    bind:value={filter}
  />

  <div class="flex min-h-0 flex-col gap-2 overflow-y-auto">
    {#each servers as { server, services } (server.id)}
      <div class="space-y-0.5">
        <a
          href="/servers/{server.id}"
          class={cn(ITEM, path === `/servers/${server.id}` && "bg-base-300! text-base-content")}
        >
          <Status status={server.status} dotOnly />
          <span class="truncate font-medium">{server.name}</span>
          <span class="ml-auto font-mono text-[10px] text-muted">{services.length}</span>
        </a>

        {#each services as service (service.id)}
          <a
            href={servicePath(service)}
            class={cn(ITEM, "ml-4 text-muted", path.startsWith(serviceRoot(service)) && "bg-base-300! text-base-content")}
          >
            <Box size={13} class="shrink-0 opacity-70" />
            <span class="truncate">{service.displayName ?? service.name}</span>
          </a>
        {/each}
      </div>
    {/each}

    {#if servers.length === 0}
      <p class="px-2 py-1 text-[11px] text-muted">
        {db.servers.length === 0 ? "No servers yet." : "Nothing matches."}
      </p>
    {/if}
  </div>

  {#if official}
    <div class="mt-auto -mx-3 flex items-center gap-1 border-t border-base-300 px-3 pt-2">
      <button
        type="button"
        class="flex min-w-0 flex-1 items-center gap-2 rounded-field px-1 py-1 text-left transition-colors hover:bg-base-200"
        aria-label="Plan and licence"
        onclick={() => (planning = true)}
      >
        <Badge
          variant={license.value?.status.kind === "active"
            ? "success"
            : license.value?.status.kind === "wrong_machine"
              ? "warning"
              : "neutral"}
        >
          {planName}
        </Badge>
        <span class="truncate text-[10px] text-muted" title={summary}>{summary}</span>
      </button>
      <Button
        variant="ghost"
        size="sm"
        class="px-1 text-muted"
        aria-label="Plan and licence"
        onclick={() => (planning = true)}
      >
        <Settings size={14} />
      </Button>
    </div>
  {/if}
</aside>
<AddServerDialog bind:open={adding} />
{#if official}
  <PlanDialog bind:open={planning} />
{/if}
