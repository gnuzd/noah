<script lang="ts">
  import { Check, Save } from "@lucide/svelte";
  import Badge from "$lib/components/ui/Badge.svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import Switch from "$lib/components/ui/Switch.svelte";
  import CodeEditor from "$lib/components/CodeEditor.svelte";
  import Dropdown from "$lib/components/ui/Dropdown.svelte";
  import SourceDialog from "$lib/shell/SourceDialog.svelte";
  import {
    absorbComposeEnv,
    busy,
    checkCompose,
    composeServices,
    restart,
    saveCompose,
    saveRuntime,
    deploy,
    servicesOf,
    serverById,
    targetsOf,
    writeEnv,
    working,
  } from "$lib/store.svelte";
  import type { Service } from "$lib/store.svelte";
  import { toast } from "$lib/utils/toast.svelte";
  import { CARD, CARD_BODY, CARD_HEAD, HINT, LABEL } from "$lib/ui";
  import { connectTo, connectionString, passwordKey } from "$lib/database";
  import { untrack } from "svelte";
  import { POLICIES, readRuntime, writeRuntime, type Runtime } from "$lib/compose";

  let { service }: { service: Service } = $props();

  let yaml = $state(service.compose);
  let saving = $state(false);
  let editingSource = $state(false);
  let checking = $state(false);

  const stackServices = $derived(composeServices(service));
  const targets = $derived(targetsOf(service));

  /** Read out of the stack's own compose text, so the card shows what is on disk.
   *  Seeded once on purpose: the tab is keyed by service, so a rescan that
   *  replaces the object would throw away edits in progress. */
  let runtime = $state<Runtime>(untrack(() => readRuntime(service.compose)));
  /** The switch is UI only; the path in the input is what gets written. */
  let gate = $state(untrack(() => runtime.path !== ""));
  let lastPath = $state("/healthz");
  let savingRuntime = $state(false);

  async function saveRuntimeSettings() {
    if (savingRuntime) return;
    if (gate && runtime.path) lastPath = runtime.path;
    savingRuntime = true;
    const path = gate ? lastPath : "";
    const next = writeRuntime(yaml, { ...runtime, path });
    try {
      await saveRuntime(service, next);
      yaml = next;
      runtime = readRuntime(next);
      gate = runtime.path !== "";
      toast.success("Saved — the stack is being re-applied");
    } catch (error) {
      toast.error(String(error));
    } finally {
      savingRuntime = false;
    }
  }

  const facts = $derived([
    ["Kind", service.kind],
    ["Image", service.image],
    ["Created", service.created],
    ["Ports", service.ports.length ? service.ports.map((p) => `:${p}`).join(", ") : "internal only"],
    ["Placement", `/opt/noah/${service.name}`],
  ]);

  // A database the app made carries the marker it wrote beside its compose file.
  const marker = $derived(service.database);
  const server = $derived(serverById(service.serverId));
  const connect = $derived(marker ? connectTo(service.name, marker) : null);
  const password = $derived(
    marker ? service.env.find((row) => row.key === passwordKey(marker.engineId))?.value : undefined,
  );
  let revealed = $state(false);
  // Same URL either way: only where it is dialled changes with access.
  const url = $derived(
    marker
      ? connectionString(
          service.name,
          marker,
          password ?? "",
          marker.exposure === "tunnel"
            ? "127.0.0.1"
            : marker.exposure === "published"
              ? server?.host
              : undefined,
        )
      : "",
  );
  const shown = $derived(
    revealed || !password ? url : url.replace(password, "••••••••"),
  );
  const access = $derived(
    !marker
      ? ""
      : marker.exposure === "tunnel"
        ? "loopback only · reached over SSH"
        : marker.exposure === "published"
          ? `open on ${server?.host ?? "the host"}`
          : "internal only · reached by name",
  );
  const hasGenerated = $derived(
    !!(marker || service.pgdogToml || service.pgdogUsers),
  );
  const files = $derived(
    hasGenerated
      ? [
          { name: "compose.yml", what: "the stack" },
          { name: ".env", what: "the passwords" },
          ...(marker ? [{ name: "database", what: "what was chosen" }] : []),
          ...(marker?.pool || service.pgdogToml
            ? [{ name: "pgdog.toml", what: "the pool" }]
            : []),
          ...(marker?.pool || service.pgdogUsers
            ? [{ name: "users.toml", what: "the pool's logins" }]
            : []),
        ]
      : [],
  );
</script>

{#if service.source}
  <div class="{CARD} mb-3">
    <div class="{CARD_HEAD}">
      <p class="text-[12px] font-medium">Source</p>
      <Button variant="ghost" size="sm" disabled={busy(service)} onclick={() => (editingSource = true)}>Edit</Button>
    </div>
    <div class="{CARD_BODY} grid grid-cols-2 gap-2 text-[11px]">
      <div><p class={LABEL}>Repository</p><p class="truncate font-mono">{service.source.repo}</p></div>
      <div><p class={LABEL}>Branch</p><p class="font-mono">{service.source.branch}</p></div>
      <div><p class={LABEL}>Kind</p><p>{service.source.kind === "app" ? `app · ${service.source.build}` : "compose from git"}</p></div>
      <div><p class={LABEL}>On push</p><p>{service.source.autoDeploy ? "deploy" : "off"}{service.source.previews ? " · branch previews" : ""}</p></div>
    </div>
  </div>
  {#if server}
    <SourceDialog
      open={editingSource}
      serverId={service.serverId}
      service={service.name}
      hookHost={server.hookHost}
      onclose={() => (editingSource = false)}
      ondeploy={(slug) => {
        const entry = servicesOf(service.serverId).find((item) => item.name === slug);
        if (entry) void deploy(entry);
      }}
    />
  {/if}
{/if}

<div class="flex flex-col gap-3">
  {#if service.kind === "compose"}
    <div class={CARD}>
      <div class={CARD_HEAD}>
        <div class="flex items-center gap-2">
          <p class="text-[12px] font-medium">Compose file</p>
          <span class={HINT}>one stack · many services</span>
        </div>
        <div class="flex items-center gap-2">
          <Button
            variant="ghost"
            size="sm"
            disabled={checking || busy(service)}
            onclick={async () => {
              checking = true;
              try {
                const services = await checkCompose(service, yaml);
                toast.success(
                  services.length
                    ? `compose.yml is valid — ${services.length} services: ${services.join(", ")}`
                    : "compose.yml is valid",
                );
              } catch (failure) {
                toast.error(String(failure));
              } finally {
                checking = false;
              }
            }}
          >
            <Check size={13} /> {checking ? "Checking…" : "Validate"}
          </Button>
          <Button
            size="sm"
            disabled={saving || busy(service)}
            onclick={async () => {
              saving = true;
              try {
                // Mark busy before the first await so the header Deploy button
                // cannot start a second compose up while this one is running.
                await working(service, async () => {
                  const before = new Set(service.env.map((row) => row.key));
                  yaml = absorbComposeEnv(service, yaml);
                  const moved = service.env.filter((row) => !before.has(row.key)).length;
                  // .env first, so the compose up below can fill every ${KEY}.
                  await writeEnv(service);
                  await saveCompose(service, yaml);
                  toast.success(
                    moved
                      ? `compose.yml written — ${moved} environment ${moved === 1 ? "value" : "values"} moved to .env`
                      : "compose.yml written — stack reconciled",
                  );
                });
              } catch (failure) {
                toast.error(String(failure));
              } finally {
                saving = false;
              }
            }}
          >
            <Save size={13} /> Save & apply
          </Button>
        </div>
      </div>
      <div class="mt-3 h-[360px] border-t border-b {saving ? 'pointer-events-none opacity-60' : ''}">
        <CodeEditor bind:value={yaml} readOnly={saving} language="yaml" />
      </div>
      <div class="flex flex-wrap items-center gap-1.5 px-4 py-3">
        <span class={HINT}>services:</span>
        {#each stackServices as name (name)}
          <Badge>{name}</Badge>
        {/each}
        {#if stackServices.length === 0}
          <span class={HINT}>none detected</span>
        {/if}
      </div>
      <p class="border-t px-4 py-2.5 text-[11px] leading-4 text-muted">
        Each service in the file is a separate container, with its own image, replicas and Traefik
        labels. Saving runs <span class="font-mono">docker compose up -d --remove-orphans</span> and
        re-reads the stack.
      </p>
    </div>
  {/if}

  {#if marker && connect}
    <div class={CARD}>
      <div class={CARD_HEAD}>
        <div class="flex items-center gap-2">
          <p class="text-[12px] font-medium">Connect</p>
          <span class={HINT}>{marker.engine} · {access}</span>
        </div>
        <div class="flex items-center gap-2">
          <Button variant="ghost" size="sm" disabled={busy(service)} onclick={() => (revealed = !revealed)}>
            {revealed ? "Hide password" : "Show password"}
          </Button>
          <Button
            variant="outline"
            size="sm"
            disabled={busy(service)}
            onclick={async () => {
              await navigator.clipboard.writeText(url);
              toast.success(revealed ? "Connection string copied" : "Copied — it includes the password");
            }}
          >
            Copy
          </Button>
        </div>
      </div>
      <div class={CARD_BODY + " flex flex-col gap-2"}>
        <p class="truncate font-mono text-[11px]">{shown}</p>
        {#if !password}
          <p class="text-[11px] leading-4 text-muted">
            The password has not been read back from the host yet. It sits in
            <span class="font-mono">/opt/noah/{service.name}/.env</span> as
            <span class="font-mono">{passwordKey(marker.engineId)}</span>.
          </p>
        {:else if marker.exposure === "tunnel"}
          <p class="text-[11px] leading-4 text-muted">
            Bound to loopback on the host. From your machine, run
            <span class="font-mono"
              >ssh -L {connect.port}:127.0.0.1:{connect.port} {server?.user}@{server?.host}</span
            >, then dial <span class="font-mono">127.0.0.1:{connect.port}</span>.
          </p>
        {:else if marker.exposure === "published"}
          <p class="text-[11px] leading-4 text-muted">
            {#if marker.allow.length}
              Port {connect.port} is open to {marker.allow.join(", ")} in the host firewall.
            {:else}
              <span class="text-error">
                Port {connect.port} is open to anything that can reach the host — no source
                addresses were set.
              </span>
            {/if}
          </p>
        {:else}
          <p class="text-[11px] leading-4 text-muted">
            Paste this into the other stack's <span class="font-mono">.env</span>. Containers on
            the <span class="font-mono">noah</span> network reach it at
            <span class="font-mono">{connect.host}:{connect.port}</span>; nothing is on the host.
          </p>
        {/if}
      </div>
    </div>
  {/if}

  {#if hasGenerated}
    <div class={CARD}>
      <div class={CARD_HEAD}>
        <div class="flex items-center gap-2">
          <p class="text-[12px] font-medium">Generated stack</p>
          <span class={HINT}>what is on the host</span>
        </div>
        <span class={HINT}>/opt/noah/{service.name}</span>
      </div>
      <div class={CARD_BODY + " flex flex-col gap-3 pb-3"}>
        <pre
          class="max-h-[280px] overflow-auto rounded-field bg-base-200 p-3 font-mono text-[11px] leading-5 whitespace-pre select-text">{service.compose}</pre
        >
        {#if service.pgdogToml}
          <div>
            <p class={HINT}>pgdog.toml · the pool's setup</p>
            <pre
              class="mt-1 max-h-[200px] overflow-auto rounded-field bg-base-200 p-3 font-mono text-[11px] leading-5 whitespace-pre select-text">{service.pgdogToml}</pre
            >
          </div>
        {/if}
        {#if service.pgdogUsers}
          <div>
            <p class={HINT}>users.toml · the pool's logins (contains the database password)</p>
            <pre
              class="mt-1 max-h-[160px] overflow-auto rounded-field bg-base-200 p-3 font-mono text-[11px] leading-5 whitespace-pre select-text">{service.pgdogUsers}</pre
            >
          </div>
        {/if}
      </div>
      <div class="flex flex-wrap items-center gap-1.5 border-t px-4 py-3">
        {#each files as file (file.name)}
          <span class="flex items-center gap-1.5 rounded-field border px-2 py-0.5 text-[11px]">
            <span class="font-mono">{file.name}</span>
            <span class="text-muted">{file.what}</span>
          </span>
        {/each}
      </div>
      <p class="border-t px-4 py-2.5 text-[11px] leading-4 text-muted">
        These files are written when the service is created, and a re-scan reads them back: the
        host stays the source of truth. Changing a database's engine or port means creating it
        again.
      </p>
    </div>
  {/if}

  <div class={CARD}>
    <div class={CARD_HEAD}>
      <p class="text-[12px] font-medium">Identity</p>
      <span class={HINT}>{service.id}</span>
    </div>
    <dl class={CARD_BODY + " grid grid-cols-2 gap-x-8 gap-y-2.5 text-[12px]"}>
      {#each facts as [label, value] (label)}
        <div class="flex items-baseline justify-between gap-3">
          <dt class="shrink-0 text-muted">{label}</dt>
          <dd class="truncate font-mono text-[11px]">{value}</dd>
        </div>
      {/each}
    </dl>
  </div>

  <div class={CARD}>
    <div class={CARD_HEAD}>
      <p class="text-[12px] font-medium">Runtime</p>
    </div>
    <div class={CARD_BODY + " flex flex-col gap-3"}>
      <fieldset class="contents" disabled={savingRuntime || busy(service)}>
      <div class="grid grid-cols-2 gap-3">
        <div>
          <p class={LABEL}>Restart policy</p>
          <Dropdown
            class="mt-1"
            options={POLICIES.map((value) => ({ value, label: value }))}
            bind:value={runtime.policy}
          />
        </div>
        <div>
          <p class={LABEL}>Healthcheck path</p>
          <Input
            class="mt-1"
            mono
            bind:value={runtime.path}
            placeholder="/healthz"
            disabled={runtime.foreign}
          />
        </div>
      </div>

      {#if service.kind === "database"}
        <div>
          <p class={LABEL}>Containers per service</p>
          <p class="mt-1.5 text-[11px] leading-4 text-muted">
            A database runs exactly one container: a second copy would be a second database on the
            same volume, not a replica. Scale the pool in front of it instead.
          </p>
        </div>
      {:else}
      <div>
        <p class={LABEL}>Containers per {service.kind === "compose" ? "service in the stack" : "service"}</p>
        <div class="mt-1.5 flex flex-col gap-1.5">
          {#each targets as target (target)}
            {@const count = runtime.scale[target] ?? 1}
            <div class="flex items-center gap-2">
              <span class="min-w-0 flex-1 truncate font-mono text-[11px]">{target}</span>
              <Button
                variant="outline"
                size="sm"
                onclick={() => (runtime.scale[target] = Math.max(1, count - 1))}>−</Button
              >
              <span
                class="flex h-[26px] w-10 items-center justify-center rounded-field border font-mono text-[12px]"
              >
                {count}
              </span>
              <Button
                variant="outline"
                size="sm"
                onclick={() => (runtime.scale[target] = Math.min(20, count + 1))}>+</Button
              >
            </div>
          {/each}
        </div>
        <p class="mt-1.5 text-[11px] leading-4 text-muted">
          How many identical copies of each container run. A domain points at one of these targets,
          and requests are spread across all of its copies.
        </p>
      </div>
      {/if}

      <label class="flex items-center justify-between gap-3 text-[12px]">
        <span>
          Healthcheck
          <span class="block text-[11px] text-muted">
            {#if runtime.foreign}
              This stack defines its own healthcheck; Noah will not overwrite it.
            {:else}
              Docker marks each service that publishes a port unhealthy when this path stops
              answering. The image needs <code>wget</code> for it.
            {/if}
          </span>
        </span>
        <Switch bind:checked={gate} disabled={runtime.foreign} />
      </label>

      </fieldset>
      <div class="flex justify-end gap-2 border-t pt-3">
        <Button
          variant="ghost"
          size="sm"
          disabled={busy(service) || service.status === "deploying"}
          onclick={() => restart(service)}>Restart</Button
        >
        <Button size="sm" disabled={savingRuntime || busy(service)} onclick={saveRuntimeSettings}>
          Save changes
        </Button>
      </div>
    </div>
  </div>
</div>
