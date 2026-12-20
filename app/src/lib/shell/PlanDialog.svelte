<script lang="ts">
  import Badge from "$lib/components/ui/Badge.svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import ExtensionSlot from "$lib/components/ExtensionSlot.svelte";
  import { inTauri } from "$lib/api";
  import { edition, loadEdition, machine } from "$lib/extensions.svelte";
  import { license, loadLicense } from "$lib/store.svelte";
  import { toast } from "$lib/utils/toast.svelte";

  let { open = $bindable(false) }: { open: boolean } = $props();

  const NAMES = { free: "Free", pro: "Pro", team: "Team" } as const;

  // Re-read on every open: the token could have crossed its expiry or another
  // window could have activated a key since the app started.
  $effect(() => {
    if (!open) return;
    if (inTauri) {
      void loadLicense();
      void loadEdition();
    }
  });

  /** The plan in force, or `null` while it is being read. */
  const current = $derived(license.value);
  const name = $derived(current ? NAMES[current.plan] : "—");

  const includes = $derived.by(() => {
    const limits = current?.limits;
    if (!limits) return "";
    if (limits.servers === null) return "No limit on servers or services.";
    const servers = limits.servers === 1 ? "1 server" : `${limits.servers} servers`;
    return `${servers}, ${limits.services} services per server.`;
  });

  const expires = $derived(
    current?.expires_at
      ? new Date(current.expires_at * 1000).toLocaleDateString(undefined, {
          year: "numeric",
          month: "short",
          day: "numeric",
        })
      : "Never",
  );

  async function copyMachineId() {
    if (!machine.value) return;
    try {
      await navigator.clipboard.writeText(machine.value.id);
      toast.success("Machine ID copied");
    } catch {
      toast.error("Could not copy the machine ID");
    }
  }
</script>

<ModalWrapper {open} title="Plan" size="md" onclose={() => (open = false)}>
  <div class="flex flex-col gap-4">
    <div class="rounded-field border p-3">
      <div class="flex items-center justify-between">
        <span class="text-[13px] font-medium">{name}</span>
        {#if current?.status.kind === "active"}
          <Badge variant="success">Active</Badge>
        {:else if current?.status.kind === "grace"}
          <Badge variant="warning">Grace</Badge>
        {:else if current?.status.kind === "expired"}
          <Badge variant="error">Expired</Badge>
        {:else if current?.status.kind === "wrong_machine"}
          <Badge variant="warning">Wrong machine</Badge>
        {:else if current?.status.kind === "invalid"}
          <Badge variant="error">Not valid</Badge>
        {:else if license}
          <Badge>No key</Badge>
        {/if}
      </div>

      {#if !current}
        <p class="mt-1 text-[11px] leading-4 text-muted">
          The plan could not be read from the local database.
        </p>
      {:else if current.status.kind === "none"}
        <p class="mt-1 text-[11px] leading-4 text-muted">
          No licence key is activated, so the Free plan applies.
        </p>
      {:else if current.status.kind === "active"}
        <p class="mt-1 text-[11px] leading-4 text-muted">
          Licensed to {current.licensee}. Renews {expires === "Never" ? "never" : `by ${expires}`}.
        </p>
      {:else if current.status.kind === "grace"}
        <p class="mt-1 text-[11px] leading-4 text-warning">
          The key expired on {expires}. {name} continues for {current.status.days_left} more
          {current.status.days_left === 1 ? "day" : "days"}; after that the Free plan applies.
        </p>
      {:else if current.status.kind === "expired"}
        <p class="mt-1 text-[11px] leading-4 text-error">
          The key expired on {expires}. The Free plan applies, and nothing that already existed was
          removed or stopped.
        </p>
      {:else if current.status.kind === "wrong_machine"}
        <p class="mt-1 text-[11px] leading-4 text-warning">
          This licence is bound to another machine. The Free plan applies here until it is
          deactivated there and activated again.
        </p>
      {:else if current.status.kind === "invalid"}
        <p class="mt-1 text-[11px] leading-4 text-error">{current.status.reason}</p>
      {/if}

      {#if includes}
        <p class="mt-2 text-[11px] leading-4 text-muted">{includes}</p>
      {/if}
      {#if current?.seats}
        <p class="mt-1 text-[11px] leading-4 text-muted">
          {current.seats} developer {current.seats === 1 ? "seat" : "seats"}.
        </p>
      {/if}
    </div>

    {#if machine.value}
      <div class="rounded-field border p-3">
        <div class="flex items-center justify-between gap-2">
          <div>
            <p class="text-[11px] text-muted">Machine ID</p>
            <p class="font-mono text-[12px]">{machine.value.id}</p>
          </div>
          <Button variant="outline" size="sm" onclick={copyMachineId}>Copy</Button>
        </div>
        {#if machine.value.weak}
          <p class="mt-2 text-[11px] leading-4 text-warning">
            No hardware machine ID was available, so this installation uses a generated ID. The
            binding is weaker: keep this machine's identity with the installation.
          </p>
        {/if}
      </div>
    {/if}

    <ExtensionSlot slot="plan" />

    {#if inTauri && !edition.value?.canActivate}
      <p class="text-[11px] leading-4 text-muted">
        Activation is available in the official Noah download.
      </p>
    {:else if !inTauri}
      <p class="text-[11px] leading-4 text-muted">
        Activation runs in the desktop app; the browser preview has no local database to keep a key
        in.
      </p>
    {/if}

    <p class="text-[11px] leading-4 text-muted">
      When a plan limit stops you, nothing existing is affected: removing the extra server or
      service frees the slot.
    </p>
  </div>
</ModalWrapper>
