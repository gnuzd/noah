<script lang="ts">
  import { Pencil, Plus, Power, PowerOff, RefreshCw, Trash2 } from "@lucide/svelte";
  import Badge from "$lib/components/ui/Badge.svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import DomainDialog from "$lib/components/DomainDialog.svelte";
  import {
    busy,
    domainUrl,
    gatewayOf,
    installGateway,
    openDomain,
    saveDomains,
    serverById,
    verifyHost,
  } from "$lib/store.svelte";
  import type { Domain, Service } from "$lib/store.svelte";
  import { toast } from "$lib/utils/toast.svelte";
  import { CARD, CARD_HEAD, HINT, TD, TH } from "$lib/ui";

  let { service }: { service: Service } = $props();

  const server = $derived(serverById(service.serverId));
  const gateway = $derived(gatewayOf(service.serverId));

  let dialogOpen = $state(false);
  let editing = $state<Domain | null>(null);
  let email = $state("");
  let installing = $state(false);
  let gatewayError = $state("");
  /** The row whose save is on the wire: every save rewrites the whole list, so
   * the other row actions wait for it. */
  let pending = $state<{ host: string; action: "park" | "remove" } | null>(null);

  // A new domain starts as "pending" and nothing else would ever resolve it, so
  // the row sat on "checking…" forever. Ask the server as soon as it appears.
  const inFlight = new Set<string>();
  $effect(() => {
    for (const domain of service.domains) {
      if (!domain.enabled || domain.dns !== "pending" || inFlight.has(domain.host)) continue;
      inFlight.add(domain.host);
      void verifyHost(service, domain.host).finally(() => inFlight.delete(domain.host));
    }
  });

  function create() {
    editing = null;
    dialogOpen = true;
  }

  function edit(domain: Domain) {
    editing = domain;
    dialogOpen = true;
  }

  async function setup() {
    installing = true;
    gatewayError = "";
    try {
      await installGateway(service.serverId, email.trim());
      toast.success("Gateway installed — certificates are issued per hostname");
    } catch (error) {
      gatewayError = String(error);
    } finally {
      installing = false;
    }
  }

  async function remove(domain: Domain) {
    pending = { host: domain.host, action: "remove" };
    try {
      await saveDomains(
        service,
        service.domains.filter((entry) => entry !== domain),
      );
      toast.success(`${domain.host} removed`);
    } catch (error) {
      toast.error(String(error));
    } finally {
      pending = null;
    }
  }

  /** Parking keeps the row, its port and its certificate while writing no
   * labels, so the hostname can go quiet without being set up again. */
  async function park(domain: Domain) {
    pending = { host: domain.host, action: "park" };
    try {
      await saveDomains(
        service,
        service.domains.map((entry) =>
          entry === domain ? { ...entry, enabled: !entry.enabled } : entry,
        ),
      );
      toast.success(`${domain.host} ${domain.enabled ? "disabled" : "enabled"}`);
    } catch (error) {
      toast.error(String(error));
    } finally {
      pending = null;
    }
  }
</script>

<div class="flex flex-col gap-3">
  {#if !gateway.installed || !gateway.running}
    <div class={CARD}>
      <div class={CARD_HEAD}>
        <div class="flex items-center gap-2">
          <p class="text-[12px] font-medium">Gateway</p>
          <span class={HINT}>Traefik on :80/:443, shared by this server</span>
        </div>
        {#if gateway.running}
          <Badge variant="success">running</Badge>
        {:else if gateway.installed}
          <Badge variant="warning">starting</Badge>
        {:else}
          <Badge>not installed</Badge>
        {/if}
      </div>
      {#if !gateway.installed}
        <div class="flex flex-col gap-2 px-4 py-3">
          <p class="text-[11px] leading-4 text-muted">
            Domains need one gateway per server. It takes :80 and :443, terminates TLS, and is
            reachable by every routed stack through the <code class="font-mono">noah</code> network.
          </p>
          <div class="flex items-center gap-2">
            <Input
              class="max-w-[280px]"
              bind:value={email}
              placeholder="you@example.com"
              aria-label="Email for Let's Encrypt"
            />
            <Button size="sm" disabled={installing || busy(service)} onclick={setup}>
              {installing ? "Installing…" : "Install gateway"}
            </Button>
          </div>
          {#if gatewayError}
            <p class="text-[11px] text-error">{gatewayError}</p>
          {/if}
        </div>
      {:else}
        <p class="px-4 py-3 text-[11px] leading-4 text-muted">
          The gateway container is not running. Check <code class="font-mono"
            >docker compose ps</code
          > in <code class="font-mono">/opt/noah/gateway</code>, then reconnect.
        </p>
      {/if}
    </div>
  {/if}

  <div class={CARD}>
    <div class={CARD_HEAD}>
      <div class="flex items-center gap-2">
        <p class="text-[12px] font-medium">Domains</p>
        <span class={HINT}>the hostnames this service answers for</span>
      </div>
      <div class="flex items-center gap-2">
        <Badge>{service.domains.length}</Badge>
        <Button variant="outline" size="sm" disabled={busy(service) || pending !== null} onclick={create}>
          <Plus size={13} /> Add domain
        </Button>
      </div>
    </div>

    {#if service.domains.length}
      <table class="w-full border-collapse text-[12px]">
        <thead>
          <tr class="border-b">
            <th class="{TH} h-8 pl-4">Hostname</th>
            <th class={TH}>Goes to</th>
            <th class={TH}>Port</th>
            <th class={TH}>DNS</th>
            <th class={TH}>Certificate</th>
            <th class="{TH} pr-4"></th>
          </tr>
        </thead>
        <tbody>
          {#each service.domains as domain (domain.host)}
            <tr class="border-b border-base-300/60 last:border-0 {domain.enabled ? '' : 'opacity-60'}">
              <td class="{TD} pl-4 font-mono text-[11px]">
                <div class="flex items-center gap-2">
                  <button
                    type="button"
                    class="max-w-[260px] truncate text-left hover:text-primary hover:underline"
                    title="{domain.host} — {domainUrl(domain)}"
                    onclick={() => openDomain(domain)}
                  >
                    {domain.host}
                  </button>
                  {#if !domain.enabled}
                    <Badge variant="warning">disabled</Badge>
                  {/if}
                </div>
              </td>
              <td class={TD}>
                <Badge>{domain.target}</Badge>
              </td>
              <td class="{TD} font-mono text-[11px] text-muted">
                <div class="flex items-center gap-1.5">
                  {domain.port}
                  {#if domain.grpc}
                    <Badge>gRPC</Badge>
                  {/if}
                </div>
              </td>
              <td class={TD}>
                {#if !domain.enabled}
                  <span class="text-muted">—</span>
                {:else if domain.dns === "ok"}
                  <Badge variant="success">verified</Badge>
                {:else}
                  <button
                    class="inline-flex h-5 items-center gap-1 rounded-field border border-warning/40 bg-warning/10 px-1.5 text-[11px] font-semibold text-warning transition-colors hover:bg-warning/20 disabled:opacity-60"
                    disabled={domain.dns === "pending" || busy(service)}
                    title="Resolve the name from the server and compare with its IP"
                    onclick={() => verifyHost(service, domain.host)}
                  >
                    {#if domain.dns === "pending"}
                      checking…
                    {:else}
                      <RefreshCw size={11} /> verify
                    {/if}
                  </button>
                {/if}
              </td>
              <td class={TD}>
                {#if !domain.cert}
                  <Badge>http only</Badge>
                {:else if domain.tls === "active"}
                  <Badge variant="success">active</Badge>
                {:else if domain.tls === "pending"}
                  <Badge variant="warning">issuing</Badge>
                {:else}
                  <Badge>none</Badge>
                {/if}
              </td>
              <td class="{TD} pr-4">
                <div class="flex items-center justify-end gap-1.5">
                  <Button
                    variant="ghost"
                    size="sm"
                    class="size-[26px] px-0"
                    aria-label={domain.enabled ? `Disable ${domain.host}` : `Enable ${domain.host}`}
                    title={domain.enabled
                      ? "Stop answering for this name, keeping its port and certificate"
                      : "Write its labels again and answer for this name"}
                    disabled={busy(service) || pending !== null}
                    onclick={() => park(domain)}
                  >
                    {#if pending?.host === domain.host && pending.action === "park"}
                      <RefreshCw size={14} class="animate-spin" />
                    {:else if domain.enabled}
                      <PowerOff size={14} />
                    {:else}
                      <Power size={14} />
                    {/if}
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    class="size-[26px] px-0"
                    aria-label="Edit {domain.host}"
                    disabled={busy(service) || pending !== null}
                    onclick={() => edit(domain)}
                  >
                    <Pencil size={14} />
                  </Button>
                  <Button
                    variant="ghost"
                    size="sm"
                    class="size-[26px] px-0 hover:text-error"
                    aria-label="Remove {domain.host}"
                    disabled={busy(service) || pending !== null}
                    onclick={() => remove(domain)}
                  >
                    {#if pending?.host === domain.host && pending.action === "remove"}
                      <RefreshCw size={14} class="animate-spin" />
                    {:else}
                      <Trash2 size={14} />
                    {/if}
                  </Button>
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <div class="flex flex-col items-center gap-2 px-4 py-8">
        <p class="text-[12px] text-muted">
          No hostname yet — the service is only reachable inside the docker network.
        </p>
        <Button variant="outline" size="sm" disabled={busy(service) || pending !== null} onclick={create}>
          <Plus size={13} /> Add domain
        </Button>
      </div>
    {/if}

    <p class="border-t px-4 py-2.5 text-[11px] leading-4 text-muted">
      Each hostname needs an A record at {server?.host ?? "the server IP"}. DNS is checked from the
      VPS, not from this machine, and a certificate is only issued once the name resolves.
    </p>
  </div>

  {#if dialogOpen}
    {#if editing}
      <DomainDialog bind:open={dialogOpen} {service} domain={editing} />
    {:else}
      <DomainDialog bind:open={dialogOpen} {service} />
    {/if}
  {/if}
</div>
