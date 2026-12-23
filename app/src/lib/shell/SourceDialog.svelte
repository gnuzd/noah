<script lang="ts">
  import { GitBranch, RefreshCw, Rocket, Save, Unlink, Webhook } from "@lucide/svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Dropdown, { type Option } from "$lib/components/ui/Dropdown.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import Switch from "$lib/components/ui/Switch.svelte";
  import { api, inTauri, type GithubRepo, type GithubStatus, type Source } from "$lib/api";
  import { db, license, slugify, syncServices } from "$lib/store.svelte";
  import { toast } from "$lib/utils/toast.svelte";
  import { LABEL } from "$lib/ui";

  const RUN_AS: Option<"app" | "compose-git">[] = [
    { value: "app", label: "Build & run as an application" },
    { value: "compose-git", label: "Run via Docker Compose" },
  ];

  const BUILD_MODES: Option<Source["build"]>[] = [
    { value: "auto", label: "Static site (auto-detect)" },
    { value: "static", label: "Static site" },
    { value: "node", label: "Node server (SSR)" },
    { value: "dockerfile", label: "My Dockerfile" },
  ];

  type Props = {
    open: boolean;
    serverId: string;
    /** existing service being edited; empty for a new one */
    service?: string;
    /** initial run mode for a new service */
    kind?: "app" | "compose-git";
    hookHost?: string | null;
    onclose: () => void;
    ondeploy?: (service: string, preview?: { branch: string }) => void;
  };

  let { open, serverId, service = "", kind, hookHost, onclose, ondeploy }: Props = $props();

  let name = $state("");
  let displayName = $state("");
  let linked = $state(true);
  let mode = $state<"app" | "compose-git">("app");
  let repo = $state("");
  let branch = $state("main");
  let manual = $state(false);
  let compose = $state("");
  let build = $state<Source["build"]>("auto");
  let dockerfile = $state("Dockerfile");
  let buildCmd = $state("");
  let startCmd = $state("");
  let outputDir = $state("dist");
  let port = $state("3000");
  let autoDeploy = $state(true);
  let previews = $state(false);
  let room = $state<number | null>(null);
  let saving = $state(false);
  let hooksHost = $state("hooks.example.com");
  let webhookBusy = $state(false);

  let github = $state<GithubStatus | null>(null);
  let repos = $state<GithubRepo[]>([]);
  let branches = $state<string[]>([]);
  let githubBusy = $state(false);
  let reposBusy = $state(false);

  const existing = $derived(Boolean(service));
  const slug = $derived((service || name).trim());
  const valid = $derived(
    /^[a-z0-9][a-z0-9-]*$/.test(slug) &&
      repo.trim().length > 0 &&
      branch.trim().length > 0 &&
      Number(port) >= 1 &&
      Number(port) <= 65535,
  );
  /** Why the previews switch cannot be turned on, empty when it can. A preview
   *  service counts against the Free plan's service limit, like any other. */
  const previewBlock = $derived.by(() => {
    const limit = license.value?.limits.services ?? null;
    if (limit == null || room == null) return "";
    const current = service
      ? db.services.find((entry) => entry.serverId === serverId && entry.name === service)?.source
      : undefined;
    const alreadyOn = Boolean(current?.previews);
    if (alreadyOn) return "";
    const occupied = room + (existing ? 0 : 1);
    return occupied + 1 > limit
      ? `Reached the Free plan limit of ${limit} services — upgrade to enable branch previews.`
      : "";
  });
  const repoOptions: Option<string>[] = $derived(
    repos.map((item) => ({
      value: item.fullName,
      label: item.fullName,
      description: `${item.private ? "private" : "public"} · ${item.defaultBranch}`,
    })),
  );

  $effect(() => {
    if (!open) return;
    hooksHost = hookHost ?? "hooks.example.com";
    room = null;
    if (inTauri) {
      void api.serviceRoom(serverId).then((value) => (room = value)).catch(() => (room = null));
    }
    repos = [];
    branches = [];
    github = null;
    const currentService = service
      ? db.services.find((entry) => entry.serverId === serverId && entry.name === service)
      : undefined;
    const current = currentService?.source;
    name = service;
    displayName = current?.name?.trim() || currentService?.displayName || service;
    linked = !service;
    mode = current?.kind ?? kind ?? "app";
    repo = current?.repo ?? "";
    branch = current?.branch ?? "main";
    manual = Boolean(current?.repo && !/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(current.repo));
    compose = current?.compose ?? "";
    build = current?.build ?? "auto";
    dockerfile = current?.dockerfile ?? "Dockerfile";
    buildCmd = current?.buildCmd ?? "";
    startCmd = current?.startCmd ?? "";
    outputDir = current?.outputDir ?? "dist";
    port = String(current?.port ?? 3000);
    autoDeploy = current?.autoDeploy ?? true;
    previews = current?.previews ?? false;
    void loadGithub(current?.repo ?? "");
  });

  async function loadGithub(existingRepo: string) {
    if (!inTauri) return;
    try {
      github = await api.githubStatus();
      if (github.installed) await loadRepos(existingRepo);
    } catch {
      github = null;
    }
  }

  async function loadRepos(existingRepo = repo) {
    if (!inTauri) return;
    reposBusy = true;
    try {
      repos = await api.githubRepos();
      if (existingRepo) {
        const slugName = existingRepo.replace(/^.*github\.com[:/]/, "").replace(/\.git$/, "");
        const match = repos.find((item) => item.fullName === slugName || item.fullName === existingRepo);
        if (match) {
          repo = match.fullName;
          if (!branches.length) branch = match.defaultBranch;
          manual = false;
        }
      }
      if (repo.trim() && !manual) await loadBranches(repo);
    } catch (error) {
      toast.error(String(error));
      if (existingRepo) manual = true;
    } finally {
      reposBusy = false;
    }
  }

  async function loadBranches(target: string) {
    if (!inTauri || !target.trim()) return;
    try {
      branches = await api.githubBranches(target);
      if (!branches.includes(branch) && branches.length > 0) branch = branches[0];
    } catch {
      branches = [];
    }
  }

  async function connectGithub() {
    if (!inTauri || githubBusy) return;
    githubBusy = true;
    try {
      github = await api.githubConnect();
      if (github.installed) {
        await loadRepos(repo);
        toast.success(github.account ? `GitHub connected as ${github.account}` : "GitHub connected");
      } else {
        toast.show("Finish installing the app on GitHub, then click Connect again");
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      githubBusy = false;
    }
  }

  async function refreshGithub() {
    if (!inTauri || githubBusy) return;
    githubBusy = true;
    try {
      github = await api.githubRefresh();
      if (github.installed) await loadRepos(repo);
    } catch (error) {
      toast.error(String(error));
    } finally {
      githubBusy = false;
    }
  }

  async function disconnectGithub() {
    if (!inTauri || githubBusy) return;
    if (
      !window.confirm(
        "Disconnect GitHub? The Noah GitHub App is removed; private repos and auto-deploy webhooks stop working until you reconnect.",
      )
    )
      return;
    githubBusy = true;
    try {
      const match = repos.find((item) => item.fullName === repo.trim());
      if (match) repo = match.cloneUrl;
      github = await api.githubDisconnect();
      repos = [];
      branches = [];
      toast.success("GitHub disconnected");
    } catch (error) {
      toast.error(String(error));
    } finally {
      githubBusy = false;
    }
  }

  function pickRepo() {
    const match = repos.find((item) => item.fullName === repo);
    if (match) branch = match.defaultBranch;
    void loadBranches(repo);
  }

  function toggleManual() {
    if (!manual) {
      manual = true;
      const match = repos.find((item) => item.fullName === repo.trim());
      if (match) repo = match.cloneUrl;
      return;
    }
    const cleaned = repo.trim().replace(/^.*github\.com[:/]/, "").replace(/\.git$/, "");
    const match = repos.find((item) => item.fullName === cleaned || item.fullName === repo.trim());
    manual = false;
    if (match) {
      repo = match.fullName;
      pickRepo();
    }
  }

  function source(): Source {
    const picked = repos.find((item) => item.fullName === repo.trim());
    return {
      kind: mode,
      name: displayName.trim() || slug,
      repo: manual ? repo.trim() : (picked?.cloneUrl ?? repo.trim()),
      branch: branch.trim(),
      compose: compose.trim(),
      build,
      dockerfile: dockerfile.trim() || "Dockerfile",
      buildCmd: buildCmd.trim(),
      startCmd: startCmd.trim(),
      outputDir: outputDir.trim() || "dist",
      port: Number(port),
      autoDeploy,
      previews,
    };
  }

  async function save(deploy: boolean) {
    if (!inTauri || saving || !valid) return;
    saving = true;
    try {
      await api.saveSource(serverId, slug, source(), undefined);
      await syncServices(serverId);
      toast.success(deploy ? "Source saved — deploying" : "Source saved");
      if (deploy) ondeploy?.(slug);
      onclose();
    } catch (error) {
      toast.error(String(error));
    } finally {
      saving = false;
    }
  }

  async function connectWebhook() {
    if (!inTauri || webhookBusy || !hooksHost.trim() || !existing) return;
    if (!github?.installed) {
      toast.error("Connect GitHub first");
      return;
    }
    webhookBusy = true;
    try {
      await api.installHooks(serverId, hooksHost.trim());
      await api.enableGithubDeploy(serverId, slug, hooksHost.trim());
      toast.success("Auto-deploy connected on GitHub");
    } catch (error) {
      toast.error(String(error));
    } finally {
      webhookBusy = false;
    }
  }
</script>

{#snippet dialogFooter()}
  <p class="truncate text-[11px] text-muted">
    Config saved to <span class="font-mono">/opt/noah/{slug || "…"}</span>
  </p>
  <div class="flex shrink-0 items-center gap-2">
    <Button type="button" size="sm" onclick={() => save(false)} disabled={!valid || saving}>
      <Save size={13} /> Save
    </Button>
    <Button type="button" size="sm" variant="primary" onclick={() => save(true)} disabled={!valid || saving}>
      <Rocket size={13} /> Save & deploy
    </Button>
  </div>
{/snippet}

<ModalWrapper
  {open}
  title={existing ? `Source · ${service}` : "Add from Git"}
  description={existing
    ? "Deploy on push or on demand from this repository."
    : "Deploy a repository to this server without installing an agent."}
  size="xl"
  footer={dialogFooter}
  {onclose}
>
  <form
    class="flex flex-col gap-4"
    onsubmit={(event) => {
      event.preventDefault();
      void save(true);
    }}
  >
    <fieldset class="contents" disabled={saving}>
      {#if !existing}
        <div class="grid grid-cols-2 gap-3">
          <label class="flex flex-col gap-1.5">
            <span class={LABEL}>Name</span>
            <Input
              bind:value={displayName}
              placeholder="Noah Server"
              oninput={() => {
                if (linked) name = slugify(displayName);
              }}
            />
            <span class="text-[11px] text-muted">Shown in this app.</span>
          </label>
          <label class="flex flex-col gap-1.5">
            <span class={LABEL}>App name</span>
            <Input bind:value={name} mono placeholder="noah-server" oninput={() => (linked = false)} />
            <span class="text-[11px] text-muted">
              {#if name && !/^[a-z0-9][a-z0-9-]*$/.test(name)}
                <span class="text-error">Lowercase letters, digits and dashes only.</span>
              {:else}
                Directory, compose project and systemd units use this.
              {/if}
            </span>
          </label>
        </div>
      {:else}
        <label class="flex flex-col gap-1.5">
          <span class={LABEL}>Name</span>
          <Input bind:value={displayName} placeholder={service} />
        </label>
      {/if}

      <div class="rounded-field border p-3.5">
        <div class="flex items-start justify-between gap-3">
          <div class="min-w-0">
            <p class="text-[13px] font-medium">GitHub repository</p>
            <p class="mt-0.5 text-[11px] leading-4 text-muted">
              {#if github?.installed}
                Connected as {github.account ?? github.slug ?? "GitHub"}
              {:else if github?.connected}
                GitHub app created — install it to choose repositories.
              {:else}
                Connect to pick a repo and enable auto-deploy webhooks.
              {/if}
            </p>
          </div>
          <div class="flex shrink-0 items-center gap-1">
            {#if github?.installed}
              <Button type="button" size="sm" variant="ghost" onclick={refreshGithub} disabled={githubBusy}>
                <RefreshCw size={13} /> Refresh
              </Button>
            {:else if github?.connected}
              <Button type="button" size="sm" onclick={connectGithub} disabled={githubBusy}>
                <GitBranch size={13} /> {githubBusy ? "Opening…" : "Finish install"}
              </Button>
            {:else}
              <Button type="button" size="sm" variant="primary" onclick={connectGithub} disabled={githubBusy}>
                <GitBranch size={13} /> {githubBusy ? "Opening GitHub…" : "Connect GitHub"}
              </Button>
            {/if}
            {#if github?.connected}
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onclick={disconnectGithub}
                disabled={githubBusy}
              >
                <Unlink size={13} /> Disconnect
              </Button>
            {/if}
          </div>
        </div>

        {#if github?.installed && !manual}
          <div class="mt-3">
            <p class={LABEL}>Repository</p>
            <Dropdown
              class="mt-1"
              searchable
              clearable={false}
              options={repoOptions}
              value={repo}
              placeholder={reposBusy ? "Loading repositories…" : "Search repositories…"}
              emptyText={reposBusy ? "Loading…" : "No repositories found"}
              disabled={saving || reposBusy}
              onchange={(value) => {
                repo = typeof value === "string" ? value : "";
                pickRepo();
              }}
            />
          </div>
        {:else}
          <div class="mt-3 flex items-center gap-3">
            <span class="h-px flex-1 bg-base-content/10"></span>
            <span class="text-[10px] font-medium tracking-wide text-muted">OR PASTE GIT URL</span>
            <span class="h-px flex-1 bg-base-content/10"></span>
          </div>
          <Input class="mt-3" bind:value={repo} placeholder="https://github.com/acme/web.git" />
        {/if}

        {#if github?.installed}
          <button
            type="button"
            class="mt-2 text-[11px] text-muted underline-offset-2 hover:text-base-content hover:underline"
            onclick={toggleManual}
          >
            {manual ? "Choose from my GitHub repositories" : "Enter a Git URL manually"}
          </button>
        {/if}
      </div>

      <div class="grid grid-cols-2 gap-3">
        <label class="flex flex-col gap-1.5">
          <span class={LABEL}>Branch</span>
          <Input bind:value={branch} list="source-branches" placeholder="main" />
          <datalist id="source-branches">
            {#each branches as item (item)}
              <option value={item}></option>
            {/each}
          </datalist>
        </label>
        <div class="flex flex-col gap-1.5">
          <span class={LABEL}>Run as</span>
          <Dropdown options={RUN_AS} bind:value={mode} clearable={false} disabled={saving} />
        </div>
      </div>

      {#if mode === "compose-git"}
        <label class="flex flex-col gap-1.5">
          <span class={LABEL}>Compose file</span>
          <Input bind:value={compose} placeholder="compose.yml" />
          <span class="text-[11px] text-muted">Path in the repository. Empty uses compose.yml.</span>
        </label>
      {:else}
        <div class="flex flex-col gap-1.5">
          <span class={LABEL}>Build mode</span>
          <Dropdown options={BUILD_MODES} bind:value={build} clearable={false} disabled={saving} />
        </div>
        <div class="grid grid-cols-2 gap-3">
          {#if build === "dockerfile"}
            <label class="flex flex-col gap-1.5">
              <span class={LABEL}>Dockerfile path</span>
              <Input bind:value={dockerfile} placeholder="Dockerfile" />
            </label>
          {:else}
            <label class="flex flex-col gap-1.5">
              <span class={LABEL}>Output directory</span>
              <Input bind:value={outputDir} placeholder="dist" />
            </label>
          {/if}
          <label class="flex flex-col gap-1.5">
            <span class={LABEL}>Container port</span>
            <Input type="number" bind:value={port} />
          </label>
        </div>
        <div class="grid grid-cols-2 gap-3">
          <label class="flex flex-col gap-1.5">
            <span class={LABEL}>Build command</span>
            <Input bind:value={buildCmd} placeholder="npm run build" />
          </label>
          {#if build === "node"}
            <label class="flex flex-col gap-1.5">
              <span class={LABEL}>Start command</span>
              <Input bind:value={startCmd} placeholder="npm run start" />
            </label>
          {/if}
        </div>
      {/if}

      <div class="flex flex-wrap items-center gap-x-5 gap-y-2 border-t pt-3.5">
        <label class="flex items-center gap-2 text-[12px]">
          <Switch bind:checked={autoDeploy} /> Deploy on push
        </label>
        <span class="inline-flex" title={previewBlock || undefined}>
          <label class="flex items-center gap-2 text-[12px]">
            <Switch bind:checked={previews} disabled={Boolean(previewBlock)} /> Branch previews (one, from PRs)
          </label>
        </span>
      </div>
    </fieldset>
  </form>

  {#if existing}
    <div class="mt-4 flex flex-col gap-3 rounded-field border p-3.5">
      <p class="flex items-center gap-1.5 text-[12px] font-medium">
        <Webhook size={13} /> Auto-deploy & branch previews
      </p>
      <p class="text-[11px] text-muted">
        Receiver hostname (DNS + gateway HTTPS): <span class="font-mono">{hooksHost}/hook/{slug || "service"}</span>
      </p>
      <div class="flex flex-wrap items-end gap-2">
        <label class="flex flex-1 flex-col gap-1.5">
          <span class={LABEL}>Hooks hostname</span>
          <Input bind:value={hooksHost} placeholder="hooks.example.com" />
        </label>
        <Button
          type="button"
          size="sm"
          onclick={connectWebhook}
          disabled={webhookBusy || !hooksHost.trim() || !github?.installed}
        >
          <Webhook size={13} /> {webhookBusy ? "Connecting…" : "Install receiver & connect GitHub"}
        </Button>
      </div>
    </div>
  {/if}
</ModalWrapper>
