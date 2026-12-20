<script lang="ts">
  import { ExternalLink, Rocket } from "@lucide/svelte";
  import { page } from "$app/state";
  import Badge from "$lib/components/ui/Badge.svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Status from "$lib/components/ui/Status.svelte";
  import { busy, deploy, domainUrl, openDomain, serverById, serviceById, servicePath, tabsFor } from "$lib/store.svelte";
  import { TAB_COMPONENTS } from "$lib/tabs";
  import { cn } from "$lib/utils/cn";
  import { BODY, HINT, PAGE, PAGE_HEAD, WIDTH } from "$lib/ui";

  const KIND_LABEL = { compose: "Compose", application: "Application", database: "Database" } as const;

  const service = $derived(serviceById(page.params.sid));
  const server = $derived(serverById(service?.serverId));
  /** Only enabled hostnames are routed by the gateway, so a disabled one does not
   * belong in the header. */
  const hosts = $derived(
    (service?.domains ?? []).filter((domain) => domain.enabled).map((domain) => domain.host),
  );
  const tabs = $derived(service ? tabsFor(service.kind) : []);
  const current = $derived(tabs.find((tab) => tab.id === page.params.tab) ?? tabs[0]);
</script>

{#if !service || !current}
  <div class="grid h-full place-items-center">
    <p class="text-[12px] text-muted">Service not found. <a class="text-primary" href="/">Back to servers</a></p>
  </div>
{:else}
  {@const Tab = TAB_COMPONENTS[current.id]}
  <div class={PAGE}>
    <header class="{PAGE_HEAD} flex items-center gap-3 pb-2">
      <div class="min-w-0">
        <div class="flex items-center gap-2">
          <h1 class="truncate text-[15px] font-semibold tracking-tight">{service.displayName ?? service.name}</h1>
          <Badge>{KIND_LABEL[service.kind]}</Badge>
          <Status status={service.status} />
          {#if busy(service)}
            <Badge variant="warning">working…</Badge>
          {/if}
        </div>
        <p class="mt-0.5 flex items-center gap-2 text-[11px] text-muted" title={hosts.join("\n")}>
          {#if server}
            <span class="truncate font-mono">{server.user}@{server.host} · {server.os}</span>
          {/if}
          {#if hosts[0]}
            <span class="text-base-300">·</span>
            <span class="truncate">{hosts[0]}</span>
            {#if hosts.length > 1}
              <span class="shrink-0 text-[10px] tabular-nums">+{hosts.length - 1}</span>
            {/if}
          {/if}
        </p>
      </div>
      <div class="ml-auto flex shrink-0 items-center gap-2">
        {#if service.domains[0]}
          <Button
            variant="ghost"
            size="sm"
            onclick={() => openDomain(service.domains[0])}
          >
            <ExternalLink size={13} /> Open
          </Button>
        {/if}
        <Button
          variant={service.status === "running" ? "outline" : "primary"}
          size="sm"
          disabled={service.status === "deploying" || busy(service)}
          onclick={() => deploy(service)}
        >
          <Rocket size={13} />
          {service.status === "deploying" ? "Deploying…" : "Deploy"}
        </Button>
      </div>
    </header>

    <nav
      class="flex min-h-0 shrink-0 items-center gap-1 overflow-x-auto overflow-y-hidden border-b px-4 pb-px scrollbar-none"
      aria-label="Service tabs"
    >
      {#each tabs as tab (tab.id)}
        <a
          href={servicePath(service, tab.id)}
          class={cn(
            "-mb-px border-b-2 px-2 py-2 text-[12px] whitespace-nowrap transition-colors",
            tab.id === current.id
              ? "border-primary text-base-content"
              : "border-transparent text-muted hover:text-base-content",
          )}
          aria-current={tab.id === current.id ? "page" : undefined}
        >
          {tab.label}
        </a>
      {/each}
      <span class="{HINT} ml-auto hidden shrink-0 pr-1 lg:block">
        managed over SSH · no agent listening
      </span>
    </nav>

    <div class={BODY}>
      <!-- Catch-all while a job owns this service: every control in the tab body
           stops taking clicks, including ones added later. -->
      <!-- Logs fills the window and scrolls inside its own card, so it needs a
           real height. Every other tab grows past the scroller instead: a
           fixed-height inner div lets its last card spill over the outer
           padding and end flush with the window edge. -->
      <div
        class={cn(
          WIDTH,
          current.id === "logs" ? "h-full" : "min-h-full pb-6",
          busy(service) && "pointer-events-none opacity-60",
        )}
      >
        {#key service.id + current.id}
          <Tab {service} />
        {/key}
      </div>
    </div>
  </div>
{/if}
