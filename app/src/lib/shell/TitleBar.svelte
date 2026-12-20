<script lang="ts">
  import { getVersion } from "@tauri-apps/api/app";
  import { page } from "$app/state";
  import { inTauri } from "$lib/api";
  import { serverById, serviceById } from "$lib/store.svelte";
  import Status from "$lib/components/ui/Status.svelte";

  let version = $state("");
  // The bundle version, not a constant: release-please bumps it on every release.
  $effect(() => {
    if (inTauri) void getVersion().then((value) => (version = value));
  });

  const segments = $derived(page.url.pathname.split("/").filter(Boolean));
  const server = $derived(segments[0] === "servers" ? serverById(segments[1]) : undefined);
  const service = $derived(server && segments[2] === "services" ? serviceById(segments[3]) : undefined);
</script>

<!-- macOS Overlay title bar floats the traffic lights over the webview; this
 strip keeps them clear of the UI and gives the window a drag handle. -->
<header
  class="flex h-7 shrink-0 items-center justify-between gap-3 pr-3 pl-[80px] pt-1"
  data-tauri-drag-region="deep"
>
  <div class="flex h-[22px] min-w-0 items-center gap-1.5 text-[11px] text-muted">
    <a href="/" class="shrink-0 hover:text-base-content">Servers</a>
    {#if server}
      <span>/</span>
      <a href="/servers/{server.id}" class="max-w-[170px] truncate hover:text-base-content">
        {server.name}
      </a>
    {/if}
    {#if service}
      <span>/</span>
      <span class="max-w-[170px] truncate font-medium text-base-content">{service.displayName ?? service.name}</span>
    {/if}
  </div>

  <div class="flex h-[22px] shrink-0 items-center gap-2">
    {#if server}
      <span class="font-mono text-[10px] text-muted">{server.user}@{server.host}</span>
      <div class="flex h-[22px] items-center gap-1.5 rounded-selector bg-base-100 px-2">
        <Status status={server.status} dotOnly />
        <span class="text-[11px] font-medium text-muted">
          {server.status === "online" ? "SSH connected" : server.status}
        </span>
      </div>
    {:else}
      <span class="text-[10px] text-muted">no server selected</span>
    {/if}
    {#if version}
      <span class="font-mono text-[10px] text-muted">v{version}</span>
    {/if}
  </div>
</header>
