<script lang="ts">
  import { ArrowLeft, Database, RefreshCw } from "@lucide/svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Dropdown, { type Option } from "$lib/components/ui/Dropdown.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import Switch from "$lib/components/ui/Switch.svelte";
  import Textarea from "$lib/components/ui/Textarea.svelte";
  import {
    CPU_LIMITS,
    DISK_LIMITS,
    ENGINES,
    EXPOSURE,
    MEMORY_LIMITS,
    POOL_SIZES,
    POOL_PORT,
    engineById,
    generatePassword,
    parseAllow,
    type DatabaseConfig,
    type Engine,
    type Exposure,
  } from "$lib/database";
  import { slugify } from "$lib/store.svelte";
  import { LABEL } from "$lib/ui";

  // Annotated so `bind:value` lands on the union rather than plain string.
  const POOL_MODES: Option<"transaction" | "session">[] = [
    { value: "transaction", label: "transaction · reuses most" },
    { value: "session", label: "session · pins per client" },
  ];

  type Props = {
    open: boolean;
    busy: boolean;
    onclose: () => void;
    oncreate: (input: {
      name: string;
      appName: string;
      description: string;
      config: DatabaseConfig;
    }) => void;
  };

  let { open, busy, onclose, oncreate }: Props = $props();

  // Step one picks the engine; step two is everything the engine needs.
  let engine = $state<Engine | null>(null);
  let version = $state("");
  let name = $state("");
  let appName = $state("");
  let description = $state("");
  let linked = $state(true);
  let database = $state("");
  let user = $state("");
  let password = $state("");
  let port = $state("");
  let exposure = $state<Exposure>("internal");
  let allow = $state("");
  let memory = $state("1g");
  let cpus = $state("1");
  let disk = $state("");
  let pooled = $state(false);
  let poolSize = $state("20");
  let poolMode = $state<"transaction" | "session">("transaction");
  const valid = $derived(/^[a-z0-9][a-z0-9-]*$/.test(appName));

  $effect(() => {
    if (!open) return;
    engine = null;
    name = "";
    appName = "";
    description = "";
    linked = true;
    database = "";
    user = "";
    port = "";
    exposure = "internal";
    allow = "";
    memory = "1g";
    cpus = "1";
    disk = "";
    pooled = false;
    poolSize = "20";
    password = generatePassword();
  });

  function pick(next: Engine) {
    engine = next;
    version = next.versions[0].version;
    port = String(next.port);
  }

  function submit() {
    if (!engine || !valid) return;
    oncreate({
      name: name.trim() || appName,
      appName,
      description: description.trim(),
      config: {
        engine: engine.id,
        version: version || engine.versions[0].version,
        name: database.trim() || appName,
        user: user.trim() || appName,
        password,
        port: Number(port) || engine.port,
        exposure,
        allow: parseAllow(allow),
        limits: { cpus, memory, disk },
        pool: { enabled: engine.pool && pooled, size: Number(poolSize) || 20, mode: poolMode },
      },
    });
  }
</script>

<ModalWrapper
  {open}
  title={engine ? `Add ${engine.label} database` : "Add database"}
  size="lg"
  {onclose}
>
  {#if !engine}
    <div class="flex flex-col gap-2">
      <p class="text-[11px] text-muted">
        Runs as one container on this server, with its own volume and resource limits. Pick the
        engine — the version and everything else comes next.
      </p>
      <div class="grid grid-cols-2 gap-2">
        {#each ENGINES as option (option.id)}
          <button
            type="button"
            class="flex items-start gap-2 rounded-field border px-3 py-2 text-left transition-colors hover:border-primary/50 hover:bg-base-200"
            onclick={() => pick(option)}
          >
            <Database size={14} class="mt-0.5 shrink-0 text-muted" />
            <span class="min-w-0">
              <span class="block text-[12px] font-medium">{option.label}</span>
              <span class="block truncate text-[11px] text-muted">{option.hint}</span>
              <span class="mt-0.5 block font-mono text-[10px] text-muted">
                {option.versions.map((entry) => entry.version).join(" · ")}
              </span>
            </span>
          </button>
        {/each}
      </div>
    </div>
  {:else}
    <form
      class="flex flex-col gap-3"
      onsubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <fieldset class="contents" disabled={busy}>
      <button
        type="button"
        class="flex w-fit items-center gap-1.5 text-[11px] text-muted transition-colors hover:text-base-content"
        onclick={() => (engine = null)}
      >
        <ArrowLeft size={12} /> all engines
      </button>

      <div>
        <label for="db-name">Name</label>
        <Input
          id="db-name"
          bind:value={name}
          placeholder="Ledger database"
          oninput={() => {
            if (linked) appName = slugify(name);
          }}
        />
        <p class="mt-1.5 text-[11px] text-muted">Shown in this app.</p>
      </div>

      <div>
        <label for="db-app">App name</label>
        <Input
          id="db-app"
          bind:value={appName}
          mono
          placeholder="ledger-db"
          oninput={() => (linked = false)}
        />
        <p class="mt-1.5 text-[11px] text-muted">
          {#if appName && !valid}
            <span class="text-error">Lowercase letters, digits and dashes only.</span>
          {:else}
            Directory <span class="font-mono">/opt/noah/{appName || "…"}/</span>, compose project and
            container names use this.
          {/if}
        </p>
      </div>

      <div class="grid grid-cols-2 gap-3">
        <div>
          <p class={LABEL}>Version</p>
          <Dropdown
            class="mt-1"
            options={engine.versions.map((entry) => ({
              value: entry.version,
              label: `${entry.version} · ${entry.image}`,
            }))}
            bind:value={version}
          />
        </div>
        <div>
          <p class={LABEL}>Port</p>
          <Input class="mt-1" bind:value={port} mono inputmode="numeric" />
        </div>
      </div>

      <div class="grid grid-cols-2 gap-3">
        <div>
          <p class={LABEL}>Database</p>
          <Input class="mt-1" bind:value={database} mono placeholder={appName || "app"} />
        </div>
        <div>
          <p class={LABEL}>User</p>
          <Input class="mt-1" bind:value={user} mono placeholder={appName || "app"} />
        </div>
      </div>

      <div>
        <p class={LABEL}>Password</p>
        <div class="mt-1 flex items-center gap-2">
          <Input bind:value={password} mono />
          <Button
            variant="ghost"
            size="sm"
            type="button"
            onclick={() => (password = generatePassword())}
          >
            <RefreshCw size={13} /> New
          </Button>
        </div>
        <p class="mt-1.5 text-[11px] text-muted">
          Kept in <span class="font-mono">.env</span> on the server, next to the compose file — not
          in this app.
        </p>
      </div>

      <div class="grid grid-cols-2 gap-3">
        <div>
          <p class={LABEL}>Memory limit</p>
          <Dropdown
            class="mt-1"
            options={MEMORY_LIMITS.map((value) => ({ value, label: value }))}
            bind:value={memory}
          />
        </div>
        <div>
          <p class={LABEL}>CPU limit</p>
          <Dropdown
            class="mt-1"
            options={CPU_LIMITS.map((value) => ({ value, label: `${value} vCPU` }))}
            bind:value={cpus}
          />
        </div>
      </div>
      <div>
        <p class={LABEL}>Disk size limit</p>
        <Dropdown
          class="mt-1"
          options={[
            { value: "", label: "no limit" },
            ...DISK_LIMITS.map((value) => ({ value, label: value })),
          ]}
          bind:value={disk}
        />
        <p class="mt-1.5 text-[11px] leading-4 text-muted">
          Docker's <span class="font-mono">storage_opt.size</span> caps the writable layer where the
          host storage driver supports quotas; the data volume keeps its own size.
        </p>
      </div>

      {#if engine.pool}
        <div class="rounded-field border px-3 py-2.5">
          <label class="flex items-center justify-between gap-3 text-[12px]">
            <span>
              Connection pool (pgdog)
              <span class="block text-[11px] text-muted">
                A second container in front of the database that reuses postgres connections, so
                the app's own pool does not exhaust them. Clients connect on {POOL_PORT} instead of
                {engine.port}.
              </span>
            </span>
            <Switch bind:checked={pooled} />
          </label>

          {#if pooled}
            <div class="mt-3 grid grid-cols-2 gap-3">
              <div>
                <p class={LABEL}>Pool size</p>
                <Dropdown
                  class="mt-1"
                  options={POOL_SIZES.map((value) => ({ value: String(value), label: String(value) }))}
                  bind:value={poolSize}
                />
              </div>
              <div>
                <p class={LABEL}>Mode</p>
                <Dropdown class="mt-1" options={POOL_MODES} bind:value={poolMode} />
              </div>
            </div>
          {/if}
        </div>
      {/if}

      <div>
        <p class={LABEL}>Access</p>
        <Dropdown class="mt-1" options={EXPOSURE} bind:value={exposure} />
        {#if exposure === "published"}
          <Input
            class="mt-2"
            mono
            placeholder="203.0.113.7, 2001:db8::/32"
            bind:value={allow}
          />
        {/if}
        <p class="mt-1.5 text-[11px] leading-4 text-muted">
          {#if exposure === "published"}
            <span class="text-error">
              The port is open on the host. Anything that can reach it may try the password.
            </span>
            {#if parseAllow(allow).length === 0}
              No source addresses given, so nothing filters it — the provider's firewall is all that
              stands in front.
            {:else}
              Written as firewall rules for these addresses. If the host has no active firewall,
              they do nothing and you will be told so.
            {/if}
          {:else if exposure === "tunnel"}
            Bound to loopback. Reach it with
            <span class="font-mono"
              >ssh -L {pooled ? POOL_PORT : engine.port}:127.0.0.1:{pooled ? POOL_PORT : engine.port}
              user@host</span
            >, then dial <span class="font-mono">127.0.0.1</span>. Nothing is exposed.
          {:else}
            Other stacks reach it as
            <span class="font-mono"
              >{appName || "app"}{pooled ? "-pool" : ""}:{pooled ? POOL_PORT : engine.port}</span
            > over the <span class="font-mono">noah</span> network. Nothing is on the host.
          {/if}
        </p>
      </div>

      <div>
        <label for="db-description">Description (optional)</label>
        <Textarea
          id="db-description"
          class="mt-1"
          bind:value={description}
          rows={2}
          placeholder="What this database holds"
        />
      </div>

      <p class="text-[11px] leading-4 text-muted">
        Creates <span class="font-mono">/opt/noah/{appName || "…"}/compose.yml</span> with a named
        volume, the limits above and <span class="font-mono">restart: unless-stopped</span>, then
        starts the stack. The database is empty — restore a dump or run your migrations from the
        app.
      </p>

      <div class="mt-1 flex justify-end gap-2">
        <Button variant="ghost" size="sm" onclick={onclose}>Cancel</Button>
        <Button type="submit" size="sm" disabled={!valid || busy || !password}>
          {busy ? "Creating…" : "Create database"}
        </Button>
      </div>
      </fieldset>
    </form>
  {/if}
</ModalWrapper>
