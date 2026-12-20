import type { Component } from "svelte";
import type { Service, TabId } from "$lib/store.svelte";
import Advanced from "./Advanced.svelte";
import Containers from "./Containers.svelte";
import Deployments from "./Deployments.svelte";
import Domain from "./Domain.svelte";
import Environment from "./Environment.svelte";
import General from "./General.svelte";
import Logs from "./Logs.svelte";
import Monitoring from "./Monitoring.svelte";
import Volumes from "./Volumes.svelte";

export const TAB_COMPONENTS: Record<TabId, Component<{ service: Service }>> = {
  general: General,
  environment: Environment,
  domain: Domain,
  deployments: Deployments,
  containers: Containers,
  volumes: Volumes,
  logs: Logs,
  monitoring: Monitoring,
  advanced: Advanced,
};
