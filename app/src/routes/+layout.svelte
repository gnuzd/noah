<script lang="ts">
  import { onMount } from "svelte";
  import "../app.css";
  import Toaster from "$lib/components/ui/Toaster.svelte";
  import Sidebar from "$lib/shell/Sidebar.svelte";
  import TitleBar from "$lib/shell/TitleBar.svelte";
  import ExtensionSlot from "$lib/components/ExtensionSlot.svelte";
  import { listenLogs, listenJobs, loadLicense, syncServers } from "$lib/store.svelte";
  import { loadEdition, loadExtensions } from "$lib/extensions.svelte";

  let { children } = $props();

  onMount(() => {
    void listenLogs();
    void listenJobs();
    void syncServers();
    void loadEdition().then(loadExtensions);
    void loadLicense();
  });
</script>

<div class="flex h-screen flex-col overflow-hidden bg-base-200">
  <TitleBar />
  <div class="flex min-h-0 flex-1 gap-2 p-2">
    <Sidebar />
    <main class="min-w-0 flex-1 overflow-hidden rounded-box bg-base-100">
      {@render children()}
    </main>
  </div>
</div>
<ExtensionSlot slot="boot" />
<Toaster />
