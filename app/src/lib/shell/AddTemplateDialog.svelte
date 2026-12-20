<script lang="ts">
  import { ArrowLeft, Blocks, RefreshCw } from "@lucide/svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import Textarea from "$lib/components/ui/Textarea.svelte";
  import { generatePassword } from "$lib/database";
  import { slugify } from "$lib/store.svelte";
  import { TEMPLATES, type Template } from "$lib/templates";
  import { LABEL } from "$lib/ui";

  type Props = {
    open: boolean;
    busy: boolean;
    onclose: () => void;
    oncreate: (input: {
      name: string;
      appName: string;
      description: string;
      compose: string;
      env: string;
      files: Record<string, string>;
    }) => void;
    /** host ports already published on this server, by owner */
    usedPorts?: Record<number, string>;
  };

  let { open, busy, onclose, oncreate, usedPorts = {} }: Props = $props();

  // Step one picks the template; step two is its name and its ports.
  let template = $state<Template | null>(null);
  let name = $state("");
  let appName = $state("");
  let description = $state("");
  let linked = $state(true);
  let httpPort = $state("8000");
  let grpcPort = $state("7700");
  let password = $state("");

  const valid = $derived(/^[a-z0-9][a-z0-9-]*$/.test(appName));
  const portError = $derived.by(() => {
    const ports = [Number(httpPort), Number(grpcPort)];
    const labels = ["API", "Studio"];
    for (let i = 0; i < ports.length; i++) {
      const port = ports[i];
      if (!Number.isInteger(port) || port < 1 || port > 65535) {
        return `${labels[i]} port must be between 1 and 65535.`;
      }
      const owner = usedPorts[port];
      if (owner) return `${labels[i]} port ${port} is already published by ${owner}.`;
    }
    if (ports[0] === ports[1]) return "API and Studio must use different ports.";
    return "";
  });

  $effect(() => {
    if (!open) return;
    template = null;
    name = "";
    appName = "";
    description = "";
    linked = true;
    httpPort = "8000";
    grpcPort = "7700";
    password = generatePassword();
  });

  function pick(next: Template) {
    template = next;
  }

  function submit() {
    if (!template || !valid || !password || portError) return;
    const options = {
      httpPort: Number(httpPort),
      grpcPort: Number(grpcPort),
      password,
    };
    oncreate({
      name: name.trim() || appName,
      appName,
      description: description.trim(),
      compose: template.compose(appName, options),
      env: template.env(options),
      files: template.files?.(options) ?? {},
    });
  }
</script>

<ModalWrapper
  {open}
  title={template ? `Add ${template.label}` : "Add template"}
  size="lg"
  {onclose}
>
  {#if !template}
    <div class="flex flex-col gap-2">
      <p class="text-[11px] text-muted">
        A ready-made stack: Noah writes the compose file and the values it needs, then starts it.
        Everything can be edited afterwards on the General tab.
      </p>
      <div class="grid grid-cols-2 gap-2">
        {#each TEMPLATES as option (option.id)}
          <button
            type="button"
            class="flex items-start gap-2 rounded-field border px-3 py-2 text-left transition-colors hover:border-primary/50 hover:bg-base-200"
            onclick={() => pick(option)}
          >
            <Blocks size={14} class="mt-0.5 shrink-0 text-muted" />
            <span class="min-w-0">
              <span class="block text-[12px] font-medium">{option.label}</span>
              <span class="block truncate text-[11px] text-muted">{option.hint}</span>
              <span class="mt-0.5 block truncate font-mono text-[10px] text-muted">{option.docs}</span>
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
        onclick={() => (template = null)}
      >
        <ArrowLeft size={12} /> all templates
      </button>

      <div>
        <label for="template-name">Name</label>
        <Input
          id="template-name"
          bind:value={name}
          placeholder={template.defaultName}
          oninput={() => {
            if (linked) appName = slugify(name);
          }}
        />
        <p class="mt-1.5 text-[11px] text-muted">Shown in this app.</p>
      </div>

      <div>
        <label for="template-app">App name</label>
        <Input
          id="template-app"
          bind:value={appName}
          mono
          placeholder={template.appName}
          oninput={() => (linked = false)}
        />
        <p class="mt-1.5 text-[11px] text-muted">
          {#if appName && !valid}
            <span class="text-error">Lowercase letters, digits and dashes only.</span>
          {:else}
            Directory <span class="font-mono">/opt/noah/{appName || "…"}/</span>, compose project and
            volumes use this.
          {/if}
        </p>
      </div>

      <div class="grid grid-cols-2 gap-3">
        <div>
          <p class={LABEL}>API port</p>
          <Input class="mt-1" bind:value={httpPort} mono inputmode="numeric" />
          <p class="mt-1.5 text-[11px] text-muted">Published on the host as the REST API.</p>
        </div>
        <div>
          <p class={LABEL}>Studio port</p>
          <Input class="mt-1" bind:value={grpcPort} mono inputmode="numeric" />
          <p class="mt-1.5 text-[11px] text-muted">gRPC, for the lazypock Studio app.</p>
        </div>
      </div>
      {#if portError}
        <p class="text-[11px] text-error">{portError}</p>
      {/if}

      <div>
        <p class={LABEL}>Postgres password</p>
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
          Kept in <span class="font-mono">.env</span> and pgdog's
          <span class="font-mono">users.toml</span> on the server, next to the compose file — not in
          this app.
        </p>
      </div>

      <div>
        <label for="template-description">Description (optional)</label>
        <Textarea
          id="template-description"
          class="mt-1"
          bind:value={description}
          rows={2}
          placeholder="What this app is for"
        />
      </div>

      <p class="text-[11px] leading-4 text-muted">
        Creates <span class="font-mono">/opt/noah/{appName || "…"}/compose.yml</span> with
        <span class="font-mono">postgres:16</span>, a
        <span class="font-mono">db-pool</span> (pgdog) in front of it and
        <span class="font-mono">ghcr.io/gnuzd/lazypock:latest</span>, plus
        <span class="font-mono">pgdog.toml</span>, <span class="font-mono">users.toml</span> and
        <span class="font-mono">.env</span>, then starts the stack. The host's ports have to be free.
      </p>

      <div class="mt-1 flex justify-end gap-2">
        <Button variant="ghost" size="sm" onclick={onclose}>Cancel</Button>
        <Button type="submit" size="sm" disabled={!valid || busy || !password || !!portError}>
          {busy ? "Creating…" : "Create stack"}
        </Button>
      </div>
      </fieldset>
    </form>
  {/if}
</ModalWrapper>
