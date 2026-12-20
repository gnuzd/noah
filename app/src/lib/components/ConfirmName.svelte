<script lang="ts">
  import ModalWrapper from "$lib/components/ui/ModalWrapper.svelte";
  import Button from "$lib/components/ui/Button.svelte";
  import Input from "$lib/components/ui/Input.svelte";
  import type { Snippet } from "svelte";

  let {
    open = $bindable(false),
    title,
    body,
    word,
    action = "Delete",
    onconfirm,
    onclose,
    children,
  }: {
    open: boolean;
    title: string;
    body: string;
    word: string;
    action?: string;
    onconfirm: () => void;
    onclose: () => void;
    children?: Snippet;
  } = $props();

  let typed = $state("");

  $effect(() => {
    if (open) typed = "";
  });
</script>

<ModalWrapper {open} {title} size="sm" onclose={onclose}>
  <p class="text-[12.5px] leading-5 text-muted">{body}</p>
  {#if children}<div class="mt-3">{@render children()}</div>{/if}
  <label class="mt-3 block text-[11px]" for="confirm-name">
    Type <span class="font-mono font-medium text-base-content">{word}</span> to confirm
  </label>
  <Input id="confirm-name" class="mt-1.5" bind:value={typed} mono placeholder={word} />
  <div class="mt-4 flex justify-end gap-2">
    <Button variant="ghost" size="sm" onclick={onclose}>Cancel</Button>
    <Button
      variant="danger"
      size="sm"
      disabled={typed !== word}
      onclick={() => {
        onconfirm();
        open = false;
      }}
    >
      {action}
    </Button>
  </div>
</ModalWrapper>
