import type { Component } from "svelte";
import { api, inTauri } from "$lib/api";

export type ExtensionSlot = "plan" | "settings" | "tab" | "runtime" | "boot";

export type Extension = {
  slot: ExtensionSlot;
  component: Component;
  /** Optional feature id from `get_edition().features`. */
  feature?: string;
};

export type EditionInfo = {
  name: string;
  features: string[];
  canActivate: boolean;
};

export type MachineInfo = { id: string; weak: boolean };

export const edition = $state<{ value: EditionInfo | null }>({ value: null });
export const machine = $state<{ value: MachineInfo | null }>({ value: null });

const registry = $state<Extension[]>([]);

export function registerExtension(extension: Extension) {
  registry.push(extension);
}

export function extensionsFor(slot: ExtensionSlot): Extension[] {
  const features = edition.value?.features ?? [];
  return registry.filter(
    (entry) => entry.slot === slot && (!entry.feature || features.includes(entry.feature)),
  );
}

/** Loads every Pro module present at build time. Empty in the public build. */
export async function loadExtensions() {
  const modules = import.meta.glob("../pro/**/index.ts", { eager: false });
  await Promise.all(Object.values(modules).map((load) => load()));
}

export async function loadEdition() {
  if (!inTauri) {
    edition.value = { name: "community", features: [], canActivate: false };
    return;
  }
  try {
    edition.value = await api.getEdition();
    machine.value = await api.getMachineId();
  } catch {
    edition.value = null;
    machine.value = null;
  }
}
