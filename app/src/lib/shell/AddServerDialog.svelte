<script lang="ts">
  import { goto } from "$app/navigation";
  import { open as openFile } from "@tauri-apps/plugin-dialog";
  import Button from "$lib/components/ui/Button.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import { api, inTauri, type HostKey, type NewServer } from "$lib/api";
  import { addServer, db, fromApi } from "$lib/store.svelte";
  import type { Server } from "$lib/store.svelte";
  import { toast } from "$lib/utils/toast.svelte";

  let {
    open = $bindable(false),
    server,
    onclose,
  }: { open: boolean; server?: Server; onclose?: () => void } = $props();

  let name = $state("");
  let host = $state("");
  let user = $state("root");
  let port = $state("22");
  let keyPath = $state("");
  let busy = $state(false);
  let pending = $state<NewServer | null>(null);
  let hostKey = $state<HostKey | null>(null);

  const editing = $derived(!!server);

  // Refill whenever the dialog opens, so the same component can add and edit.
  $effect(() => {
    if (!open) return;
    name = server?.name ?? "";
    host = server?.host ?? "";
    user = server?.user ?? "root";
    port = String(server?.port ?? 22);
    keyPath = server?.keyPath ?? "";
  });

  async function browse() {
    const picked = await openFile({
      multiple: false,
      directory: false,
      title: "Choose SSH private key",
      defaultPath: "~/.ssh",
    });
    if (typeof picked === "string") keyPath = picked;
  }

  async function save() {
    if (!name.trim() || !host.trim() || busy) return;
    const input: NewServer = {
      name: name.trim(),
      host: host.trim(),
      port: Number(port) || 22,
      user: user.trim() || "root",
      secret: keyPath || null,
    };

    if (!inTauri) {
      if (editing && server) {
        Object.assign(server, { name: input.name, host: input.host, port: input.port, user: input.user });
        toast.success(`${input.name} saved`);
      } else {
        const added = addServer(input.name, input.host, input.user);
        toast.success(`${added.name} added — probing ${added.host}…`);
        void goto(`/servers/${added.id}`);
      }
      close();
      return;
    }

    busy = true;
    try {
      const key = await api.hostKey(input);
      // A changed or unknown key stops here; the user confirms it first.
      if (key.fingerprint && !key.known) {
        pending = input;
        hostKey = key;
        return;
      }
      await persist(input);
    } catch (error) {
      toast.error(String(error));
    } finally {
      busy = false;
    }
  }

  async function trust() {
    const fingerprint = hostKey?.fingerprint;
    if (!pending || !fingerprint) return;
    busy = true;
    try {
      await api.trustHostKey(pending, fingerprint);
      await persist(pending);
    } catch (error) {
      toast.error(String(error));
    } finally {
      busy = false;
      pending = null;
      hostKey = null;
    }
  }

  async function persist(input: NewServer) {
    if (server) {
      const row = await api.updateServer(server.id, input);
      const existing = db.servers.find((entry) => entry.id === row.id);
      if (existing) Object.assign(existing, fromApi(row));
      toast.success(`${row.name} saved — connected, ${row.probe?.os}`);
      close();
    } else {
      const row = await api.addServer(input);
      db.servers.push(fromApi(row));
      close();
      void goto(`/servers/${row.id}`);
      toast.success(`${row.name} connected — ${row.probe?.os}`);
    }
  }

  function close() {
    open = false;
    onclose?.();
  }
</script>

<ModalWrapper
  {open}
  title={editing ? "Edit server" : "Add server"}
  size="md"
  onclose={close}
>
  <form
    class="flex flex-col gap-3"
    onsubmit={(event) => {
      event.preventDefault();
      save();
    }}
  >
    <fieldset class="contents" disabled={busy}>
    <div>
      <label for="server-name">Name</label>
      <Input id="server-name" bind:value={name} placeholder="hetzner-fsn1" />
    </div>
    <div class="grid grid-cols-[1fr_90px] gap-2">
      <div>
        <label for="server-host">Host</label>
        <Input id="server-host" bind:value={host} mono placeholder="10.0.0.4 or vps.example.com" />
      </div>
      <div>
        <label for="server-port">SSH port</label>
        <Input id="server-port" type="number" bind:value={port} mono />
      </div>
    </div>
    <div>
      <label for="server-user">User</label>
      <Input id="server-user" bind:value={user} mono />
    </div>
    <div>
      <label for="server-key">Private key</label>
      <div class="flex items-center gap-2">
        <Input
          id="server-key"
          class="min-w-0 flex-1"
          bind:value={keyPath}
          mono
          placeholder="blank = your ssh agent"
        />
        {#if inTauri}
          <Button variant="outline" onclick={browse}>Browse…</Button>
        {/if}
      </div>
    </div>

    {#if hostKey?.fingerprint}
      <div class="rounded-field border border-warning/40 bg-warning/10 p-3">
        <p class="text-[12px] font-medium text-warning">Unknown host key</p>
        <p class="mt-1 text-[11px] leading-4 text-muted">
          Compare this fingerprint with the one your provider shows for the server before trusting
          it. It is pinned in your ssh known_hosts afterwards.
        </p>
        <p class="mt-2 select-text font-mono text-[11px] break-all text-base-content">
          {hostKey.fingerprint}
          {#if hostKey.key_type}<span class="text-muted"> · {hostKey.key_type}</span>{/if}
        </p>
      </div>
    {:else}
      <p class="text-[11px] leading-4 text-muted">
        The connection is checked before anything is saved. Credentials are stored in Noah's local
        database.
      </p>
    {/if}

    <div class="mt-1 flex justify-end gap-2">
      <Button variant="ghost" size="sm" onclick={close}>Cancel</Button>
      {#if hostKey?.fingerprint}
        <Button size="sm" onclick={trust} disabled={busy}>
          {busy ? "Trusting…" : "Trust and connect"}
        </Button>
      {:else}
        <Button type="submit" size="sm" disabled={busy || !name.trim() || !host.trim()}>
          {busy ? "Checking connection…" : editing ? "Save and reconnect" : "Add and connect"}
        </Button>
      {/if}
    </div>
    </fieldset>
  </form>
</ModalWrapper>
