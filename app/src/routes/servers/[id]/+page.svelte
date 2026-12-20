<script lang="ts">
  import {
    ArrowDownToLine,
    Blocks,
    Boxes,
    ChevronDown,
    Database,
    GitBranch,
    Pencil,
    Plus,
    RefreshCw,
    Trash2,
  } from "@lucide/svelte";
  import { untrack } from "svelte";
  import { goto } from "$app/navigation";
  import { page } from "$app/state";
  import Badge from "$lib/components/ui/Badge.svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import ConfirmName from "$lib/components/ConfirmName.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import ExtensionSlot from "$lib/components/ExtensionSlot.svelte";
  import Status from "$lib/components/ui/Status.svelte";
  import Textarea from "$lib/components/ui/Textarea.svelte";
  import AddServerDialog from "$lib/shell/AddServerDialog.svelte";
  import AddDatabaseDialog from "$lib/shell/AddDatabaseDialog.svelte";
  import AddTemplateDialog from "$lib/shell/AddTemplateDialog.svelte";
  import SourceDialog from "$lib/shell/SourceDialog.svelte";
  import AreaChart from "$lib/components/AreaChart.svelte";
  import { api, inTauri } from "$lib/api";
  import {
    addService,
    deploy,
    createDatabase,
    createTemplate,
    db,
    metricsOf,
    missingOnServer,
    refreshMetrics,
    fromApi,
    pullImage,
    removeImages,
    removeServer,
    serverById,
    serverImages,
    license,
    serviceIdFor,
    servicePath,
    servicesOf,
    slugify,
    switchImage,
    syncServices,
    type Service,
    type ServiceKind,
  } from "$lib/store.svelte";
  import type { Image, ImageUse } from "$lib/api";
  import { publishedPorts } from "$lib/compose";
  import { toast } from "$lib/utils/toast.svelte";
  import type { DatabaseConfig } from "$lib/database";
  import { rate } from "$lib/utils/format";
  import { BODY, CARD, CARD_BODY, CARD_HEAD, CLIP, HINT, LABEL, PAGE, PAGE_HEAD, TD, TH, WIDTH } from "$lib/ui";

  type Option = {
    kind: ServiceKind | "template" | "source";
    label: string;
    icon: typeof Boxes;
    hint: string;
    group: string;
    /** Only the compose stack writes to the host so far. */
    soon?: boolean;
  };

  const OPTIONS: Option[] = [
    { kind: "compose", label: "Compose stack", icon: Boxes, hint: "compose.yml, one or many services", group: "Build" },
    { kind: "source", label: "Git repository", icon: GitBranch, hint: "Compose file or build an app from a branch", group: "Build" },
    { kind: "database", label: "Database", icon: Database, hint: "postgres, mysql, mariadb, mongo, redis", group: "Database" },
    { kind: "template", label: "Template", icon: Blocks, hint: "lazypock · postgres, REST, auth", group: "Templates" },
  ];

  const GROUPS = ["Build", "Database", "Templates"];
  const KIND_LABEL = { compose: "Compose", application: "Application", database: "Database" } as const;

  const server = $derived(serverById(page.params.id));
  const services = $derived(servicesOf(page.params.id));
  const missing = $derived(server ? missingOnServer(server) : []);
  const serviceLimit = $derived(license.value?.limits.services ?? null);
  const atServiceLimit = $derived(serviceLimit != null && services.length >= serviceLimit);
  const usedPorts = $derived.by(() => {
    const used: Record<number, string> = { 80: "the gateway", 443: "the gateway" };
    for (const service of services) {
      for (const port of publishedPorts(service.compose)) {
        used[port] = service.displayName ?? service.name;
      }
    }
    return used;
  });

  let menuOpen = $state(false);
  let adding = $state(false);
  let addingDatabase = $state(false);
  let addingTemplate = $state(false);
  let addingSource = $state<"app" | "compose-git" | null>(null);
  let pick = $state<Option | null>(null);
  let name = $state("");
  let appName = $state("");
  let linked = $state(true);
  let description = $state("");
  let yaml = $state("");
  let busy = $state(false);
  let confirming = $state(false);
  let editing = $state(false);
  let reconnecting = $state(false);
  let images = $state<Image[]>([]);
  let picked = $state<string[]>([]);
  let loadingImages = $state(false);
  let removingImages = $state(false);
  let pulling = $state<string | null>(null);
  let expanded = $state<string | null>(null);
  let pullRef = $state("");
  let switching = $state<string | null>(null);
  let imageTargets = $state<Record<string, string>>({});
  const unused = $derived(images.filter((image) => image.unused));

  async function loadImages() {
    if (!server || loadingImages) return;
    loadingImages = true;
    try {
      images = await serverImages(server);
      // An id that just went away must not stay selected.
      picked = picked.filter((id) => images.some((image) => image.id === id));
    } catch (error) {
      toast.error(String(error));
    } finally {
      loadingImages = false;
    }
  }

  /** `repo:tag` is what a registry is asked for; a dangling image has none. */
  const reference = (image: Image) =>
    image.repo === "<none>" ? "" : `${image.repo}:${image.tag}`;
  const imageRefs = $derived(
    [...new Set(images.map(reference).filter((name) => name))].sort(),
  );

  type ImageStackUse = { stack: string; services: string[]; containers: ImageUse[] };
  function imageStacks(image: Image): ImageStackUse[] {
    const groups = new Map<string, ImageStackUse>();
    for (const use of image.usedBy) {
      const group = groups.get(use.stack) ?? { stack: use.stack, services: [], containers: [] };
      if (use.service && !group.services.includes(use.service)) group.services.push(use.service);
      group.containers.push(use);
      groups.set(use.stack, group);
    }
    return [...groups.values()];
  }

  const serviceNamed = (name: string) => services.find((service) => service.name === name);

  function toggleImage(image: Image) {
    if (expanded === image.id) {
      expanded = null;
      return;
    }
    expanded = image.id;
    pullRef = reference(image);
  }

  async function pull(name: string) {
    const ref = name.trim();
    if (!server || !ref || pulling) return;
    pulling = ref;
    try {
      await pullImage(server, ref);
      toast.success(`${ref} pulled — switch a stack below or deploy when you want it to run`);
      await loadImages();
    } catch (error) {
      toast.error(String(error));
    } finally {
      pulling = null;
    }
  }

  async function switchTo(service: Service, from: string, to: string) {
    if (!server || switching || !to || !from || to === from) return;
    switching = service.id;
    try {
      await switchImage(service, from, to);
      toast.success(`${service.displayName ?? service.name} switched to ${to} — deploying`);
      expanded = null;
      await loadImages();
    } catch (error) {
      toast.error(String(error));
    } finally {
      switching = null;
    }
  }

  async function deleteImages(ids: string[]) {
    if (!server || ids.length === 0 || removingImages) return;
    removingImages = true;
    try {
      await removeImages(server, ids);
      toast.success(`${ids.length} ${ids.length === 1 ? "image" : "images"} deleted`);
      picked = [];
      await loadImages();
    } catch (error) {
      toast.error(String(error));
    } finally {
      removingImages = false;
    }
  }

  const valid = $derived(/^[a-z0-9][a-z0-9-]*$/.test(appName));

  function choose(option: Option) {
    menuOpen = false;
    if (option.kind === "database") {
      addingDatabase = true;
      return;
    }
    if (option.kind === "template") {
      addingTemplate = true;
      return;
    }
    if (option.kind === "source") {
      addingSource = "app";
      return;
    }
    pick = option;
    name = "";
    appName = "";
    description = "";
    yaml = "";
    linked = true;
    adding = true;
  }

  /** The compose stack is created empty and pasted into later; a database is
   * generated whole from the dialog and started in one go. */
  async function createDatabaseService(input: {
    name: string;
    appName: string;
    description: string;
    config: DatabaseConfig;
  }) {
    if (!server || busy) return;
    busy = true;
    try {
      const service = await createDatabase(server, input.appName, {
        displayName: input.name,
        description: input.description,
        database: input.config,
      });
      addingDatabase = false;
      toast.success(`${service.displayName ?? service.name} created — ${service.image}`);
      void goto(servicePath(service));
    } catch (error) {
      toast.error(String(error));
    } finally {
      busy = false;
    }
  }

  async function createTemplateService(input: {
    name: string;
    appName: string;
    description: string;
    compose: string;
    env: string;
    files: Record<string, string>;
  }) {
    if (!server || busy) return;
    busy = true;
    try {
      const service = await createTemplate(server, input.appName, {
        displayName: input.name,
        description: input.description,
        compose: input.compose,
        env: input.env,
        files: input.files,
      });
      addingTemplate = false;
      toast.success(`${service.displayName ?? service.name} created — ${service.image}`);
      void goto(servicePath(service));
    } catch (error) {
      toast.error(String(error));
    } finally {
      busy = false;
    }
  }

  async function create() {
    if (!server || !pick || !valid || pick.kind !== "compose") return;

    if (inTauri) {
      if (busy) return;
      busy = true;
      try {
        await api.createService(server.id, appName);
        await syncServices(server.id);
        adding = false;
        toast.success(`/opt/noah/${appName} created — paste a compose file to deploy`);
        const service = db.services.find((entry) => entry.id === serviceIdFor(server.id, appName));
        if (service) void goto(servicePath(service));
      } catch (error) {
        toast.error(String(error));
      } finally {
        busy = false;
      }
      return;
    }

    const service = addService(server.id, pick.kind, appName, {
      displayName: name.trim() || appName,
      description: description.trim(),
    });
    toast.success(`${service.displayName} created`);
    adding = false;
    void goto(servicePath(service));
  }

  async function reconnect() {
    if (!server || reconnecting) return;
    if (!inTauri) {
      toast.success("Reconnecting over SSH…");
      return;
    }
    reconnecting = true;
    try {
      Object.assign(server, fromApi(await api.probeServer(server.id)));
      toast.success(`${server.name} connected — ${server.os}`);
      void syncServices(server.id).catch(() => {});
    } catch (error) {
      toast.error(String(error));
    } finally {
      reconnecting = false;
    }
  }

  async function remove() {
    if (!server) return;
    try {
      if (inTauri) await api.removeServer(server.id);
      removeServer(server.id);
      confirming = false;
      toast.success(`${server.name} removed`);
      void goto("/");
    } catch (error) {
      toast.error(String(error));
    }
  }

  // Live vitals while the page is open; the stored numbers until the first sample.
  const sample = $derived(server ? metricsOf(server.id) : undefined);
  const gb = (bytes: number) => `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  const duration = (seconds: number) => {
    const days = Math.floor(seconds / 86_400);
    const hours = Math.floor((seconds % 86_400) / 3_600);
    return days > 0 ? `${days}d ${hours}h` : `${hours}h`;
  };

  $effect(() => {
    const id = server?.id;
    if (!id) return;
    void refreshMetrics(server!);
    const timer = setInterval(() => void refreshMetrics(server!), 10_000);
    return () => clearInterval(timer);
  });

  // Images are only read when the page opens: nothing on the host changes them
  // on its own unless something deploys. Track the id, not the record: the
  // server object is rewritten on every poll. Untracked because `loadImages`
  // toggles `loadingImages`, which would otherwise re-arm this effect each load.
  $effect(() => {
    if (!server?.id) return;
    void untrack(loadImages);
  });

  const gauges = $derived.by(() => {
    type Gauge = {
      label: string;
      value: string;
      note: string;
      series: number[];
      max?: number;
      format?: (value: number) => string;
      tone: "primary" | "error";
    };
    if (!server) return [] as Gauge[];
    const cpu = sample ? sample.cpu : server.cpu;
    const mem = sample
      ? Math.round((100 * sample.memUsed) / Math.max(sample.memTotal, 1))
      : server.ram;
    const disk = sample
      ? Math.round((100 * sample.diskUsed) / Math.max(sample.diskTotal, 1))
      : server.disk;
    return [
      {
        label: "CPU",
        value: `${Math.round(cpu)}%`,
        note: sample ? `${sample.cores} vCPU · load ${sample.load}` : "—",
        series: sample?.series.cpu ?? [],
        max: 100,
        tone: cpu > 80 ? "error" : "primary",
      },
      {
        label: "Memory",
        value: `${mem}%`,
        note: sample ? `${gb(sample.memUsed)} / ${gb(sample.memTotal)}` : "—",
        series: sample?.series.mem ?? [],
        max: 100,
        tone: mem > 80 ? "error" : "primary",
      },
      {
        label: "Disk",
        value: `${disk}%`,
        note: sample ? `${gb(sample.diskUsed)} / ${gb(sample.diskTotal)}` : "—",
        series: sample?.series.disk ?? [],
        max: 100,
        tone: disk > 80 ? "error" : "primary",
      },
      {
        label: "Network",
        value: sample ? rate(sample.netRx + sample.netTx) : "—",
        note: sample ? `↓ ${rate(sample.netRx)} · ↑ ${rate(sample.netTx)}` : "—",
        series: sample?.series.net ?? [],
        format: rate,
        tone: "primary",
      },
    ] satisfies Gauge[];
  });
</script>

{#if !server}
  <div class="grid h-full place-items-center">
    <p class="text-[12px] text-muted">Server not found. <a class="text-primary" href="/">Back to servers</a></p>
  </div>
{:else}
  <div class={PAGE}>
    <header class="{PAGE_HEAD} flex items-center gap-3">
      <div>
        <div class="flex items-center gap-2">
          <h1 class="text-[15px] font-semibold tracking-tight">{server.name}</h1>
          <Status status={server.status} />
        </div>
        <p class="mt-0.5 font-mono text-[11px] text-muted">
          {server.user}@{server.host} · {server.os} · {server.region}
        </p>
      </div>
      <div class="ml-auto flex items-center gap-2">
        <Button variant="ghost" size="sm" onclick={() => (editing = true)}>
          <Pencil size={13} />
          Edit
        </Button>
        <Button variant="ghost" size="sm" onclick={reconnect} disabled={reconnecting}>
          <RefreshCw size={13} />
          {reconnecting ? "Connecting…" : "Reconnect"}
        </Button>
        <div class="relative">
          <span
            class="inline-flex"
            title={atServiceLimit
              ? `Reached the Free plan limit of ${serviceLimit} services — remove one or upgrade to add another.`
              : undefined}
          >
            <Button
              size="sm"
              onclick={() => (menuOpen = !menuOpen)}
              aria-expanded={menuOpen}
              disabled={atServiceLimit}
            >
              <Plus size={13} />
              Add service
              <ChevronDown size={12} class="opacity-60" />
            </Button>
          </span>

          {#if menuOpen}
            <button
              class="fixed inset-0 z-40 cursor-default"
              aria-hidden="true"
              tabindex="-1"
              onclick={() => (menuOpen = false)}
            ></button>
            <div class="absolute top-full right-0 z-50 mt-1 w-[248px] rounded-box border bg-base-100 p-1 shadow-lg">
              {#each GROUPS as group (group)}
                <p class="px-2 pt-1.5 pb-1 text-[10px] font-semibold uppercase tracking-[0.04em] text-muted">
                  {group}
                </p>
                {#each OPTIONS.filter((option) => option.group === group) as option (option.label)}
                  <button
                    class="flex w-full items-start gap-2 rounded-field px-2 py-1.5 text-left transition-colors hover:bg-base-300 disabled:pointer-events-none disabled:opacity-40"
                    disabled={option.soon}
                    onclick={() => choose(option)}
                  >
                    <option.icon size={14} class="mt-0.5 shrink-0 text-muted" />
                    <span class="min-w-0">
                      <span class="block text-[12px] font-medium">
                        {option.label}
                        {#if option.soon}
                          <span class="ml-1 text-[10px] uppercase tracking-wide text-muted">soon</span>
                        {/if}
                      </span>
                      <span class="block truncate text-[11px] text-muted">{option.hint}</span>
                    </span>
                  </button>
                {/each}
              {/each}
            </div>
          {/if}
        </div>
      </div>
    </header>

    <div class={BODY}>
      <div class={WIDTH}>
        <div class="grid grid-cols-4 gap-2">
          {#each gauges as gauge (gauge.label)}
            <div class="{CARD} overflow-hidden px-3 pt-2.5 pb-3">
              <div class="flex items-center justify-between gap-2">
                <p class={LABEL}>{gauge.label}</p>
                <span class="truncate text-[10px] text-muted" title={gauge.note}>{gauge.note}</span>
              </div>
              <p class="mt-1 text-[20px] font-semibold tracking-tight tabular-nums">{gauge.value}</p>
              <AreaChart
                values={gauge.series}
                height={40}
                max={gauge.max}
                format={gauge.format}
                tone={gauge.tone}
                spark
              />
            </div>
          {/each}
        </div>

        <div class={CARD}>
          <div class={CARD_HEAD}>
            <p class="text-[12px] font-medium">Runtime</p>
            <div class="flex items-center gap-2">
              {#if missing.length > 0}
                <span class="text-[11px] text-warning">Missing: {missing.join(", ")}</span>
              {/if}
              <ExtensionSlot slot="runtime" {server} />
            </div>
          </div>
          <dl class={CARD_BODY + " grid grid-cols-2 gap-x-6 gap-y-2 text-[12px]"}>
            {#each [["Docker", server.docker], ["noah-engine", server.engine], ["Uptime", sample ? duration(sample.uptime) : server.uptime], ["Load", sample ? sample.load.toFixed(2) : "—"], ["Cores", sample ? String(sample.cores) : "—"], ["Gateway", "traefik v3 · :80/:443"]] as [label, value] (label)}
              <div class="flex items-center justify-between gap-3">
                <dt class="text-muted">{label}</dt>
                <dd class="truncate font-mono text-[11px]">{value}</dd>
              </div>
            {/each}
          </dl>
        </div>

        {#if services.length > 0}
          <div class={CARD}>
            <div class={CARD_HEAD}>
              <p class="text-[12px] font-medium">Services</p>
              <span class={HINT}>deployed from /opt/noah</span>
            </div>
            <table class="w-full border-collapse text-[12px]">
              <thead>
                <tr class="border-b">
                  <th class="{TH} h-8 pl-4">Service</th>
                  <th class={TH}>Kind</th>
                  <th class={TH}>Image</th>
                  <th class={TH}>Domain</th>
                  <th class="{TH} text-right">Replicas</th>
                  <th class="{TH} pr-4 text-right">Status</th>
                </tr>
              </thead>
              <tbody>
                {#each services as service (service.id)}
                  {@const Icon = OPTIONS.find((o) => o.kind === service.kind)?.icon ?? Boxes}
                  <tr class="border-b border-base-300/60 last:border-0 hover:bg-base-200/60">
                    <td class={TD}>
                      <a href={servicePath(service)} class="flex items-center gap-2 hover:text-primary">
                        <Icon size={13} class="shrink-0 text-muted" />
                        <span class="min-w-0">
                          <span class="block truncate font-medium" title={service.displayName ?? service.name}
                            >{service.displayName ?? service.name}</span
                          >
                          {#if service.displayName && service.displayName !== service.name}
                            <span class="block truncate font-mono text-[10px] text-muted">{service.name}</span>
                          {/if}
                        </span>
                      </a>
                    </td>
                    <td class={TD}><Badge>{KIND_LABEL[service.kind]}</Badge></td>
                    <td class="{TD} {CLIP} font-mono text-[11px] text-muted" title={service.image}>{service.image}</td>
                    <td
                      class="{TD} {CLIP} text-muted"
                      title={service.domains.map((domain) => domain.host).join(", ")}
                    >
                      {service.domains[0]?.host ?? "—"}
                      {#if service.domains.length > 1}
                        <span class="ml-1 text-[10px] tabular-nums">+{service.domains.length - 1}</span>
                      {:else if service.domains[0]}
                        <span class="ml-1 text-[10px] uppercase tracking-wide">
                          {service.domains[0].tls === "active" ? "tls" : service.domains[0].tls}
                        </span>
                      {/if}
                    </td>
                    <td class="{TD} text-right tabular-nums">
                      {Object.values(service.scale).reduce((sum, n) => sum + n, 0)}
                    </td>
                    <td class="{TD} pr-4 text-right"><Status status={service.status} /></td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
        <div class={CARD}>
          <div class={CARD_HEAD}>
            <p class="text-[12px] font-medium">Images</p>
            <div class="flex items-center gap-2">
              <span class={HINT}>
                {unused.length} unused · every image on the host
              </span>
              <Button variant="ghost" size="sm" disabled={loadingImages} onclick={loadImages}>
                <RefreshCw size={13} /> {loadingImages ? "Reading…" : "Refresh"}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                disabled={removingImages || picked.length === 0}
                onclick={() => deleteImages(picked)}
              >
                <Trash2 size={13} /> Delete selected
              </Button>
            </div>
          </div>
          {#if images.length === 0}
            <p class="px-4 py-6 text-[12px] text-muted">
              {loadingImages ? "Reading the host…" : "No images on this host yet."}
            </p>
          {:else}
            <table class="w-full border-collapse text-[12px]">
              <thead>
                <tr class="border-b">
                  <th class="h-8 w-8 pl-4"></th>
                  <th class={TH}>Image</th>
                  <th class="{TH} w-24 text-right">Size</th>
                  <th class="{TH} w-28">State</th>
                  <th class="{TH} pr-4 text-right">Actions</th>
                </tr>
              </thead>
              <tbody>
                {#each images as image (image.id)}
                  {@const used = !image.unused}
                {@const name = reference(image)}
                  <tr class="border-b border-base-300/60 last:border-0 hover:bg-base-200/60">
                    <td class="pl-4">
                      <input
                        type="checkbox"
                        class="size-3.5 accent-primary align-middle"
                        checked={picked.includes(image.id)}
                        disabled={removingImages || image.gateway}
                        aria-label="Select {image.repo}:{image.tag}"
                        onchange={() =>
                          (picked = picked.includes(image.id)
                            ? picked.filter((id) => id !== image.id)
                            : [...picked, image.id])}
                      />
                    </td>
                    <td class="{TD} {CLIP}">
                      <button
                        type="button"
                        class="flex w-full items-center gap-1.5 text-left font-mono text-[11px] transition-colors hover:text-primary"
                        title={image.repo === "<none>" ? image.id : `${image.repo}:${image.tag}`}
                        aria-expanded={expanded === image.id}
                        onclick={() => toggleImage(image)}
                      >
                        <ChevronDown
                          size={13}
                          class="shrink-0 text-muted transition-transform {expanded === image.id ? "rotate-180" : "-rotate-90"}"
                        />
                        <span class="truncate">
                          {image.repo === "<none>" ? image.id.slice(0, 19) : `${image.repo}:${image.tag}`}
                        </span>
                      </button>
                    </td>
                    <td class="{TD} text-right tabular-nums text-muted">{image.size}</td>
                    <td class={TD}>
                      {#if image.gateway}
                        <Badge variant="primary">gateway</Badge>
                      {:else}
                        <Badge variant={used ? "success" : "warning"}>
                          {used ? "in use" : "unused"}
                        </Badge>
                      {/if}
                    </td>
                    <td class="{TD} pr-4">
                      <div class="flex justify-end gap-1">
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={!!pulling || !name}
                          title={pulling === name ? `Pulling ${name}…` : name ? `Pull ${name}` : "Nothing to pull"}
                          aria-label={pulling === name ? `Pulling ${name}` : `Pull ${name}`}
                          onclick={() => pull(name)}
                        >
                          {#if pulling === name}
                            <RefreshCw size={13} class="animate-spin" /> Pulling…
                          {:else}
                            <ArrowDownToLine size={13} />
                          {/if}
                        </Button>
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={removingImages || used}
                          title={used ? "A container still runs from this image" : "Delete this image"}
                          aria-label="Delete {image.repo}:{image.tag}"
                          onclick={() => deleteImages([image.id])}
                        >
                          <Trash2 size={13} />
                        </Button>
                      </div>
                    </td>
                  </tr>
                  {#if expanded === image.id}
                    <tr class="border-b border-base-300/60 bg-base-200/30 last:border-0">
                      <td colspan="5" class="px-4 py-3">
                        <div class="grid gap-4 lg:grid-cols-2">
                          <div>
                            <p class={LABEL}>Used by</p>
                            {#if image.usedBy.length === 0}
                              <p class="mt-2 text-[11px] text-muted">No container is using this image.</p>
                            {:else}
                              <div class="mt-2 flex flex-col gap-2">
                                {#each imageStacks(image) as use (use.stack)}
                                  {@const svc = serviceNamed(use.stack)}
                                  <div class="rounded-field border bg-base-100 px-2.5 py-2">
                                    <div class="flex items-center justify-between gap-2">
                                      {#if svc}
                                        <a href={servicePath(svc)} class="text-[12px] font-medium hover:text-primary">
                                          {svc.displayName ?? svc.name}
                                        </a>
                                      {:else}
                                        <span class="text-[12px] font-medium">{use.stack || "Host container"}</span>
                                      {/if}
                                      <span class="text-[10px] text-muted">
                                        {use.containers.filter((item) => item.state === "running").length} running · {use.containers.length} total
                                      </span>
                                    </div>
                                    <p
                                      class="mt-1 truncate font-mono text-[10px] text-muted"
                                      title={`${use.services.join(", ") || "—"} · ${use.containers.map((item) => item.container).join(", ")}`}
                                    >
                                      {use.services.join(", ") || "—"} · {use.containers.map((item) => item.container).join(", ")}
                                    </p>
                                  </div>
                                {/each}
                              </div>
                            {/if}
                          </div>
                          <div class="flex flex-col gap-3">
                            <div>
                              <p class={LABEL}>Pull another version</p>
                              <div class="mt-2 flex gap-2">
                                <Input bind:value={pullRef} mono placeholder="registry/image:tag" />
                                <Button
                                  size="sm"
                                  disabled={!pullRef.trim() || !!pulling}
                                  onclick={() => pull(pullRef)}
                                >
                                  {#if pulling === pullRef.trim()}
                                    <RefreshCw size={13} class="animate-spin" /> Pulling…
                                  {:else}
                                    <ArrowDownToLine size={13} /> Pull
                                  {/if}
                                </Button>
                              </div>
                              <p class="mt-1.5 text-[11px] text-muted">
                                Pulls the reference here, then switch a stack below or deploy it.
                              </p>
                            </div>
                            {#if image.usedBy.length > 0 && reference(image)}
                              <div>
                                <p class={LABEL}>Switch stack image</p>
                                <div class="mt-2 flex flex-col gap-2">
                                  {#each imageStacks(image) as use (use.stack)}
                                    {@const svc = serviceNamed(use.stack)}
                                    {#if svc}
                                      {@const target = imageTargets[svc.id] ?? ""}
                                      <div class="flex items-center gap-2">
                                        <span class="w-28 shrink-0 truncate text-[11px]" title={svc.name}>
                                          {svc.displayName ?? svc.name}
                                        </span>
                                        <select
                                          class="h-8 min-w-0 flex-1 rounded-field border bg-base-100 px-2 font-mono text-[11px] focus:border-primary focus:outline-none"
                                          value={target}
                                          aria-label="Image for {svc.name}"
                                          onchange={(event) => {
                                            imageTargets = {
                                              ...imageTargets,
                                              [svc.id]: (event.currentTarget as HTMLSelectElement).value,
                                            };
                                          }}
                                        >
                                          <option value="">Choose an image…</option>
                                          {#each imageRefs as option (option)}
                                            <option value={option}>{option}</option>
                                          {/each}
                                        </select>
                                        <Button
                                          size="sm"
                                          disabled={!target || target === reference(image) || switching === svc.id}
                                          onclick={() => switchTo(svc, reference(image), target)}
                                        >
                                          {switching === svc.id ? "Switching…" : "Switch"}
                                        </Button>
                                      </div>
                                    {/if}
                                  {/each}
                                </div>
                                <p class="mt-1.5 text-[11px] text-muted">
                                  Rewrites the stack's compose image and deploys it.
                                </p>
                              </div>
                            {/if}
                          </div>
                        </div>
                      </td>
                    </tr>
                  {/if}
                {/each}
              </tbody>
            </table>
          {/if}
        </div>

        <div class="{CARD} border-error/30">
          <div class={CARD_HEAD}>
            <p class="text-[12px] font-medium text-error">Delete server</p>
            <span class={HINT}>its services go too</span>
          </div>
          <div class={CARD_BODY + " flex items-center justify-between gap-3"}>
            <p class="max-w-[60ch] text-[11px] leading-4 text-muted">
              Noah forgets this server and its services. Containers and files on the host are left
              untouched — the server itself is not modified.
            </p>
            <Button variant="danger" size="sm" onclick={() => (confirming = true)}>
              <Trash2 size={13} /> Delete
            </Button>
          </div>
        </div>
      </div>
    </div>
  </div>
{/if}

<AddServerDialog bind:open={editing} server={server} onclose={() => (editing = false)} />

<AddDatabaseDialog
  open={addingDatabase}
  {busy}
  onclose={() => (addingDatabase = false)}
  oncreate={createDatabaseService}
/>

{#if addingSource && server}
  <SourceDialog
    open={addingSource !== null}
    serverId={server.id}
    kind={addingSource}
    onclose={() => (addingSource = null)}
    ondeploy={(slug, preview) => {
      const entry = servicesOf(server.id).find((item) => item.name === slug);
      if (entry) void deploy(entry);
      void preview;
    }}
  />
{/if}

<AddTemplateDialog
  open={addingTemplate}
  {busy}
  onclose={() => (addingTemplate = false)}
  oncreate={createTemplateService}
  {usedPorts}
/>

<ConfirmName
  bind:open={confirming}
  title="Delete {server?.name ?? 'server'}"
  body="This removes the server from Noah. Containers, volumes and files on the host stay where they are."
  word={server?.name ?? ""}
  onconfirm={remove}
  onclose={() => (confirming = false)}
/>

<ModalWrapper open={adding} title={pick ? `Add ${pick.label.toLowerCase()}` : "Add service"} size="md" onclose={() => (adding = false)}>
  <form
    class="flex flex-col gap-3"
    onsubmit={(event) => {
      event.preventDefault();
      create();
    }}
  >
    <fieldset class="contents" disabled={busy}>
    <div>
      <label for="display-name">Name</label>
      <Input
        id="display-name"
        bind:value={name}
        placeholder="API server"
        oninput={() => {
          if (linked) appName = slugify(name);
        }}
      />
      <p class="mt-1.5 text-[11px] text-muted">Shown in this app.</p>
    </div>

    <div>
      <label for="app-name">App name</label>
      <Input
        id="app-name"
        bind:value={appName}
        mono
        placeholder="api-server"
        oninput={() => (linked = false)}
      />
      <p class="mt-1.5 text-[11px] text-muted">
        {#if appName && !valid}
          <span class="text-error">Lowercase letters, digits and dashes only.</span>
        {:else}
          Directory, compose project and systemd units use this.
        {/if}
      </p>
    </div>

    <div>
      <label for="description">Description (optional)</label>
      <Textarea
        id="description"
        class="mt-1"
        bind:value={description}
        rows={3}
        placeholder="What this service does"
      />
    </div>

    {#if pick?.kind === "compose"}
      <p class="text-[11px] leading-4 text-muted">
        Only <span class="font-mono">/opt/noah/{appName || "…"}/</span> is created. Paste the
        compose file on the General tab and press <span class="font-mono">Save &amp; apply</span> —
        it is validated before anything starts.
      </p>
    {/if}

    <div class="mt-1 flex justify-end gap-2">
      <Button variant="ghost" size="sm" onclick={() => (adding = false)}>Cancel</Button>
      <Button
        type="submit"
        size="sm"
        disabled={!valid || busy}
      >
        {busy ? "Creating…" : "Create service"}
      </Button>
    </div>
    </fieldset>
  </form>
</ModalWrapper>
