<script lang="ts">
  import Button from "$lib/components/ui/Button.svelte";
  import CodeEditor from "$lib/components/CodeEditor.svelte";
  import { busy, deploy, envText, parseEnv, working, writeEnv } from "$lib/store.svelte";
  import type { Service } from "$lib/store.svelte";
  import { toast } from "$lib/utils/toast.svelte";
  import { CARD, CARD_HEAD, HINT } from "$lib/ui";

  let { service }: { service: Service } = $props();

  let bulk = $state(envText(service.env));
  let saving = $state(false);

  async function save() {
    const rows = parseEnv(bulk, service.env);
    const seen = new Set<string>();
    const duplicate = rows.find((row) => (seen.has(row.key) ? true : (seen.add(row.key), false)));
    if (duplicate) {
      toast.error(`Duplicate key ${duplicate.key}`);
      return;
    }
    service.env = rows;
    bulk = envText(rows);
    saving = true;
    try {
      await working(service, () => writeEnv(service));
      await deploy(service);
      toast.success("Environment saved — .env written (0600), containers recreated");
    } catch (error) {
      toast.error(String(error));
    } finally {
      saving = false;
    }
  }
</script>

<div class={CARD}>
  <div class={CARD_HEAD}>
    <div class="flex items-center gap-2">
      <p class="text-[12px] font-medium">Environment</p>
      <span class={HINT}>.env (0600) at /opt/noah/{service.name}/.env — only this stack reads it</span>
    </div>
  </div>

  <div class="h-[360px] {saving ? 'pointer-events-none opacity-60' : ''}">
    <CodeEditor bind:value={bulk} readOnly={saving || busy(service)} language="env" />
  </div>

  <p class="border-t px-4 py-2.5 text-[11px] leading-4 text-muted">
    One <span class="font-mono">KEY=value</span> per line, <span class="font-mono">#</span> comments
    ignored. Values written inline in the compose file show up here after you save it. Each
    stack has its own <span class="font-mono">.env</span>, so containers of another stack never
    see these.
  </p>

  <div class="flex items-center justify-between gap-3 border-t px-4 py-2.5">
    <p class="text-[11px] text-muted">Saving recreates the container so the new values apply.</p>
    <Button size="sm" disabled={saving || busy(service)} onclick={save}>
      {saving ? "Saving…" : "Save environment"}
    </Button>
  </div>
</div>
