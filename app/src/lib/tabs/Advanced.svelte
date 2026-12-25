<script lang="ts">
  import { Trash2 } from "@lucide/svelte";
  import { untrack } from "svelte";
  import { goto } from "$app/navigation";
  import Button from "$lib/components/ui/Button.svelte";
  import Dropdown from "$lib/components/ui/Dropdown.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import Switch from "$lib/components/ui/Switch.svelte";
  import ConfirmName from "$lib/components/ConfirmName.svelte";
  import CodeEditor from "$lib/components/CodeEditor.svelte";
  import {
    busy,
    composeServices,
    deleteService,
    jobFor,
    savePgdogConfig,
    updateDatabase,
    updateResources,
  } from "$lib/store.svelte";
  import type { Service } from "$lib/store.svelte";
  import {
    CPU_LIMITS,
    DISK_LIMITS,
    EXPOSURE,
    MEMORY_LIMITS,
    engineById,
    fromMarker,
    parseAllow,
    type Exposure,
  } from "$lib/database";
  import { readResources, writeResources, type Resources } from "$lib/compose";
  import { toast } from "$lib/utils/toast.svelte";
  import { CARD, CARD_BODY, CARD_HEAD, HINT, LABEL } from "$lib/ui";

  let { service }: { service: Service } = $props();

  const job = $derived(jobFor(service));
  const deleting = $derived(job?.action === "delete" ? job : undefined);

  // Delete finishes while the user may be looking elsewhere; land back on the
  // server only when the job ended well and this tab is still open.
  $effect(() => {
    if (deleting && !deleting.running && !deleting.failed && deleting.lines.length) {
      void goto(`/servers/${service.serverId}`);
    }
  });

  let confirming = $state(false);
  let volumes = $state(false);
  let images = $state(false);
  let force = $state(false);

  const config = $derived(service.database ? fromMarker(service.database) : null);
  let exposure = $state<Exposure>(untrack(() => service.database?.exposure ?? "internal"));
  let allow = $state(untrack(() => (service.database?.allow ?? []).join(" ")));
  let savingDb = $state(false);

  async function saveDatabase() {
    if (!config || savingDb) return;
    savingDb = true;
    try {
      await updateDatabase(service, { ...config, exposure, allow: parseAllow(allow) });
      toast.success(`${service.name} updated — the stack is being re-applied`);
    } catch (error) {
      toast.error(String(error));
    } finally {
      savingDb = false;
    }
  }

  let pgdogToml = $state(untrack(() => service.pgdogToml ?? ""));
  let savingPgdog = $state(false);

  async function savePgdog() {
    if (savingPgdog) return;
    savingPgdog = true;
    try {
      await savePgdogConfig(service, pgdogToml);
      toast.success("pgdog.toml saved — the pool is being re-applied");
    } catch (error) {
      toast.error(String(error));
    } finally {
      savingPgdog = false;
    }
  }

  const names = $derived(composeServices(service));

  function initialResources(source: Service): Record<string, Resources> {
    const current = readResources(source.compose);
    const out: Record<string, Resources> = {};
    for (const name of composeServices(source)) {
      out[name] = {
        cpus: current[name]?.cpus || "1",
        memory: current[name]?.memory || "1g",
        disk: current[name]?.disk || "",
      };
    }
    return out;
  }

  let resources = $state<Record<string, Resources>>(untrack(() => initialResources(service)));
  let savingResources = $state(false);

  const optionsWith = (values: string[], current: string, label?: (value: string) => string) =>
    [...new Set([current, ...values])]
      .filter(Boolean)
      .map((value) => ({ value, label: label ? label(value) : value }));

  async function saveResources() {
    if (savingResources) return;
    savingResources = true;
    try {
      const updates: Record<string, Partial<Resources>> = {};
      for (const name of names) updates[name] = resources[name];
      await updateResources(service, writeResources(service.compose, updates));
      toast.success(`${service.name} resources updated — the stack is being re-applied`);
    } catch (error) {
      toast.error(String(error));
    } finally {
      savingResources = false;
    }
  }
</script>

<div class="flex flex-col gap-3">
  {#if names.length}
    <div class={CARD}>
      <div class={CARD_HEAD}>
        <div class="flex items-center gap-2">
          <p class="text-[12px] font-medium">Resources</p>
          <span class={HINT}>per container · CPU, memory, disk size</span>
        </div>
      </div>
      <div class={CARD_BODY + " flex flex-col gap-3"}>
        {#each names as name (name)}
          <div class="rounded-field border p-3">
            <p class="font-mono text-[11px]">{name}</p>
            <div class="mt-2 grid grid-cols-3 gap-3">
              <div>
                <p class={LABEL}>Memory limit</p>
                <Dropdown
                  class="mt-1"
                  disabled={busy(service)}
                  options={optionsWith(MEMORY_LIMITS, resources[name].memory)}
                  bind:value={resources[name].memory}
                />
              </div>
              <div>
                <p class={LABEL}>CPU limit</p>
                <Dropdown
                  class="mt-1"
                  disabled={busy(service)}
                  options={optionsWith(CPU_LIMITS, resources[name].cpus, (value) => `${value} vCPU`)}
                  bind:value={resources[name].cpus}
                />
              </div>
              <div>
                <p class={LABEL}>Disk size limit</p>
                <Dropdown
                  class="mt-1"
                  disabled={busy(service)}
                  options={[
                    { value: "", label: "no limit" },
                    ...optionsWith(DISK_LIMITS, resources[name].disk),
                  ]}
                  bind:value={resources[name].disk}
                />
              </div>
            </div>
          </div>
        {/each}
        <p class="text-[11px] leading-4 text-muted">
          CPU and memory come from compose's <span class="font-mono">deploy.resources.limits</span>.
          Disk size is Docker's <span class="font-mono">storage_opt.size</span> on the container
          writable layer — enforced where the host storage driver supports quotas (e.g. XFS with
          pquota); named volumes keep their own size.
        </p>
        <div class="flex justify-end border-t pt-3">
          <Button size="sm" disabled={savingResources || busy(service)} onclick={saveResources}>
            {savingResources ? "Saving…" : "Save & apply"}
          </Button>
        </div>
      </div>
    </div>
  {/if}

  {#if service.pgdogToml !== undefined}
    <div class={CARD}>
      <div class={CARD_HEAD}>
        <div class="flex items-center gap-2">
          <p class="text-[12px] font-medium">pgdog</p>
          <span class={HINT}>pgdog.toml · pool setup</span>
        </div>
        <Button size="sm" disabled={savingPgdog || busy(service)} onclick={savePgdog}>
          {savingPgdog ? "Saving…" : "Save & apply"}
        </Button>
      </div>
      <div class="h-[220px] {savingPgdog ? 'pointer-events-none opacity-60' : ''}">
        <CodeEditor bind:value={pgdogToml} readOnly={savingPgdog || busy(service)} language="text" />
      </div>
      <p class="border-t px-4 py-2.5 text-[11px] leading-4 text-muted">
        <span class="font-mono">pooler_mode = "transaction"</span> plus
        <span class="font-mono">pub_sub_channel_size = 100</span> carries LISTEN/NOTIFY for realtime.
        Saving rewrites the file and restarts the stack so pgdog rereads it.
      </p>
    </div>
  {/if}

  {#if config}
    <div class={CARD}>
      <div class={CARD_HEAD}>
        <p class="text-[12px] font-medium">Database</p>
        <span class={HINT}>
          {engineById(config.engine).label} {config.version} · {config.name}
        </span>
      </div>
      <div class={CARD_BODY + " flex flex-col gap-3"}>
        <div>
          <p class={LABEL}>Exposure</p>
          <Dropdown class="mt-1" disabled={busy(service)} options={EXPOSURE} bind:value={exposure} />
          {#if exposure === "published"}
            <Input
              class="mt-2"
              mono
              disabled={busy(service)}
              placeholder="10.0.0.0/8, 203.0.113.7"
              bind:value={allow}
            />
          {/if}
          <p class="mt-1.5 text-[11px] leading-4 text-muted">
            {#if exposure === "published"}
              {#if parseAllow(allow).length === 0}
                No source addresses, so nothing filters it — the provider's firewall is all that
                stands in front.
              {:else}
                Written as firewall rules for these addresses. A port opened before stays open:
                nothing here closes one.
              {/if}
            {:else}
              Nothing outside the host can reach it; other stacks dial it over the docker network.
            {/if}
            The image stays <span class="font-mono">{service.image}</span>: a new major version is a
            restore, not a setting.
          </p>
        </div>
        <div class="flex justify-end border-t pt-3">
          <Button size="sm" disabled={savingDb || busy(service)} onclick={saveDatabase}>
            {savingDb ? "Saving…" : "Save & apply"}
          </Button>
        </div>
      </div>
    </div>
  {/if}

  <div class="rounded-box border border-error/30 bg-error/5">
    <div class="flex items-center justify-between gap-3 px-4 py-3">
      <div>
        <p class="text-[12px] font-medium">Delete service</p>
        <p class="mt-0.5 text-[11px] text-muted">
          Stops containers and removes {service.kind === "database" ? "the volume — its data is gone" : "the compose files"}.
          Deployments are kept in history.
        </p>
      </div>
      <Button
        variant="danger"
        size="sm"
        disabled={busy(service)}
        onclick={() => (confirming = true)}
      >
        <Trash2 size={13} /> {deleting?.running ? "Working…" : "Delete"}
      </Button>
    </div>
    {#if deleting}
      <div class="border-t border-error/20 px-4 py-2.5 font-mono text-[11px] leading-4">
        {#each deleting.lines as line, index (index)}
          <p class="truncate text-muted">{line}</p>
        {/each}
        {#if deleting.running}
          <p class="mt-1 text-primary">running…</p>
        {:else if deleting.failed}
          <p class="mt-1 text-error">{deleting.failed}</p>
        {:else}
          <p class="mt-1 text-success">done</p>
        {/if}
      </div>
    {/if}
  </div>
</div>

<ConfirmName
  bind:open={confirming}
  title="Delete service"
  body={`This stops the stack, then deletes /opt/noah/${service.name} and its domains on the server. It cannot be undone.`}
  word={service.name}
  onconfirm={() => void deleteService(service, { volumes, images, force })}
  onclose={() => (confirming = false)}
>
  <div class="space-y-2">
    <label class="flex items-center justify-between gap-3 rounded-field border px-3 py-2">
      <span class="text-[12px]">
        Volumes
        <span class="block text-[11px] text-muted">
          Also drops named volumes — database contents included.
        </span>
      </span>
      <Switch bind:checked={volumes} />
    </label>
    <label class="flex items-center justify-between gap-3 rounded-field border px-3 py-2">
      <span class="text-[12px]">
        Images
        <span class="block text-[11px] text-muted">
          Also removes the images this stack pulled, even if another stack uses them.
        </span>
      </span>
      <Switch bind:checked={images} />
    </label>
    <label class="flex items-center justify-between gap-3 rounded-field border border-error/30 px-3 py-2">
      <span class="text-[12px]">
        Delete the files even if stopping fails
        <span class="block text-[11px] text-muted">
          Skips <code>docker compose down</code>. Containers and volumes keep running on the server,
          invisible to Noah. Volumes and images above are ignored.
        </span>
      </span>
      <Switch bind:checked={force} />
    </label>
  </div>
</ConfirmName>
