<script lang="ts">
  import { Dice1, Dice2, Dice3, Dice4, Dice5, Dice6 } from "@lucide/svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Dropdown from "$lib/components/ui/Dropdown.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import Switch from "$lib/components/ui/Switch.svelte";
  import { busy, gatewayOf, saveDomains, serverById, targetsOf } from "$lib/store.svelte";
  import { generateHost, HOSTNAME } from "$lib/domain";
  import type { Domain, Service } from "$lib/store.svelte";
  import { toast } from "$lib/utils/toast.svelte";

  let {
    open = $bindable(false),
    service,
    domain = null,
  }: { open?: boolean; service: Service; domain?: Domain | null } = $props();

  const server = $derived(serverById(service.serverId));
  const editing = $derived(!!domain);

  const targets = $derived(targetsOf(service));

  let host = $state(domain?.host ?? "");
  let target = $state<string>(domain?.target ?? targets[0] ?? service.name);
  let port = $state(String(domain?.port ?? service.ports[0] ?? 3000));
  let tls = $state(domain?.cert ?? true);
  let grpc = $state(domain?.grpc ?? false);
  let error = $state("");
  let saving = $state(false);
  const DICE = [Dice1, Dice2, Dice3, Dice4, Dice5, Dice6];
  /** Face shown on the button: flickers while rolling, then settles. */
  let face = $state(0);
  let rolling = $state(false);
  const Die = $derived(DICE[face]);

  /** Dokploy's Generate button: a name that resolves before the user owns any DNS.
   *  The roll is only theatre — a beat of flickering faces before the name lands. */
  function fillGenerated() {
    if (rolling) return;
    rolling = true;
    const flicker = setInterval(() => (face = Math.floor(Math.random() * 6)), 60);
    setTimeout(() => {
      clearInterval(flicker);
      rolling = false;
      face = Math.floor(Math.random() * 6);
      host = generateHost(
        service.name,
        server?.host ?? "",
        Math.random().toString(36).slice(2, 6),
      );
      error = "";
    }, 600);
  }

  function submit() {
    const name = host.trim().toLowerCase();
    const number = Number(port);
    if (!HOSTNAME.test(name)) {
      error = "A hostname looks like shop.acme.dev — no scheme, no port, no trailing dot.";
      return;
    }
    if (service.domains.some((entry) => entry.host === name && entry !== domain)) {
      error = `${name} is already on this service.`;
      return;
    }
    if (!Number.isInteger(number) || number < 1 || number > 65535) {
      error = "The container port must be between 1 and 65535.";
      return;
    }

    const next: Domain[] = domain
      ? service.domains.map((entry) =>
          entry === domain
            ? { ...entry, host: name, target, port: number, cert: tls, tls: tls ? entry.tls : "none" }
            : entry,
        )
      : [
          ...service.domains,
          { host: name, target, port: number, cert: tls, dns: "pending", tls: "none", enabled: true, grpc },
        ];

    if (!gatewayOf(service.serverId).installed) {
      error = "Install the gateway first — the setup card on this tab does it.";
      return;
    }
    // A save recreates the stack; a second one while that runs would race it.
    if (busy(service)) {
      error = "Another change is still running on this service.";
      return;
    }

    error = "";
    const done = domain
      ? `${name} updated`
      : // A generated name already answers for this server; there is no record to make.
        name.endsWith(".sslip.io")
        ? `${name} added — it already resolves to ${server?.host ?? "this server"}`
        : `${name} added — point its A record at ${server?.host ?? "the server IP"}`;
    // The stack has to be recreated for the labels to land. That takes a while, so
    // the fields freeze and the dialog can be closed: the save keeps going as a
    // job, the header shows it working, and the toast says how it went.
    saving = true;
    void saveDomains(service, next)
      .then(() => toast.success(done))
      .catch((failure) => toast.error(`${name} was not saved: ${failure}`))
      .finally(() => {
        saving = false;
        open = false;
      });
  }
</script>

<ModalWrapper
  {open}
  title={editing ? `Edit ${domain?.host}` : "Add domain"}
  onclose={() => (open = false)}
>
  <div class="flex flex-col gap-3">
    <fieldset
      class="flex flex-col gap-3 {saving ? 'pointer-events-none opacity-60' : ''}"
      disabled={saving}
      >
      <div>
        <label class="block text-[11px] font-medium text-muted" for="domain-host">Hostname</label>
        <div class="mt-1 flex items-center gap-2">
          <Input
            id="domain-host"
            class="min-w-0 flex-1"
            bind:value={host}
            mono
            placeholder="shop.acme.dev"
            autofocus
            onkeydown={(event) => event.key === "Enter" && submit()}
          />
          <Button
            variant="outline"
            size="sm"
            class="h-8 px-1.5"
            aria-label="Generate a hostname"
            title="Generate a hostname"
            disabled={rolling}
            onclick={fillGenerated}
          >
            <Die size={15} />
          </Button>
        </div>
        <p class="mt-1 text-[11px] text-muted">
          Traefik answers for this name. It must point at {server?.host ?? "the server"} before a
          certificate can be issued.
        </p>
      </div>

      {#if targets.length > 1}
        <div>
          <label class="block text-[11px] font-medium text-muted" for="domain-target">
            Which container in the stack
          </label>
          <Dropdown
            id="domain-target"
            class="mt-1"
            options={targets.map((name) => ({ value: name, label: name }))}
            bind:value={target}
          />
          <p class="mt-1 text-[11px] text-muted">
            The hostname is routed to this container; the rest stay on the docker network.
          </p>
        </div>
      {/if}

      <div class="grid grid-cols-2 items-start gap-3">
        <div>
          <label class="block text-[11px] font-medium text-muted" for="domain-port">
            Container port
          </label>
          <Input
            id="domain-port"
            class="mt-1"
            bind:value={port}
            mono
            inputmode="numeric"
            placeholder="3000"
          />
          <p class="mt-1 text-[11px] text-muted">Where the request lands inside the container.</p>
        </div>
        <label class="flex items-center justify-between gap-3 pt-6 text-[12px]">
          <span>
            Certificate
            <span class="block text-[11px] text-muted">
              {tls ? "Let's Encrypt, auto-renewed" : "Off — plain http on port 80"}
            </span>
          </span>
          <Switch bind:checked={tls} />
        </label>
      </div>

      <label class="flex items-center justify-between gap-3 text-[12px]">
        <span>
          gRPC
          <span class="block text-[11px] text-muted">
            {grpc ? "HTTP/2 (h2c) to the container" : "HTTP/1.1 — leave off for REST and web apps"}
          </span>
        </span>
        <Switch bind:checked={grpc} />
      </label>

      {#if error}
        <p class="text-[11px] text-error">{error}</p>
      {/if}
    </fieldset>

    <div class="flex justify-end gap-2 border-t pt-3">
      <Button variant="ghost" size="sm" onclick={() => (open = false)}>Cancel</Button>
      <Button size="sm" disabled={saving} onclick={submit}>
        {saving ? "Saving…" : editing ? "Save changes" : "Add domain"}
      </Button>
    </div>
  </div>
</ModalWrapper>
