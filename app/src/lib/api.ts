import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** True inside the Tauri webview; the browser dev server keeps the mock data. */
export const inTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export type Probe = {
  os: string;
  kernel: string;
  arch: string;
  docker: string | null;
  compose: string | null;
  ports: { http: boolean; https: boolean };
  disk_free: string;
  mem_total: string;
  engine: string | null;
};

export type ApiServer = {
  id: string;
  name: string;
  host: string;
  port: number;
  user: string;
  /** key auth only: a path, or `null` for the user's ssh agent */
  auth: { kind: "key"; path?: string | null };
  probe: Probe | null;
  hook_host?: string | null;
};

/** A git-compose or branch-built application service, stored on the host. */
export type Source = {
  kind: "compose-git" | "app";
  /** Display name shown in the app; absent falls back to the service slug. */
  name?: string;
  repo: string;
  branch: string;
  compose: string;
  build: "auto" | "static" | "node" | "dockerfile";
  dockerfile: string;
  buildCmd: string;
  startCmd: string;
  outputDir: string;
  port: number;
  autoDeploy: boolean;
  previews: boolean;
};

/** Local GitHub App connection managed by the backend. */
export type GithubStatus = {
  connected: boolean;
  installed: boolean;
  slug: string | null;
  account: string | null;
};

export type GithubRepo = {
  fullName: string;
  defaultBranch: string;
  private: boolean;
  cloneUrl: string;
};

export type NewServer = {
  name: string;
  host: string;
  port: number;
  user: string;
  /** path to a private key; empty means the user's ssh agent */
  secret?: string | null;
};

export type HostKey = { fingerprint: string | null; key_type: string | null; known: boolean };

export type Domain = {
  host: string;
  target: string;
  port: number;
  cert: boolean;
  enabled: boolean;
  /** the backend speaks h2c (gRPC / HTTP/2 over cleartext) */
  grpc: boolean;
};

/** One hostname a service answers for, plus whether a certificate exists yet. */
export type ScannedDomain = Domain & { tls: boolean };

/** What the host reports: one row per compose file, plus its containers. */
export type ScannedService = {
  service: string;
  compose: string;
  env: string;
  /** JSON source marker when the service is built from a git repository */
  source: string | null;
  /** persisted display name */
  name: string | null;
  /** the `database` marker file the app wrote when it created this service */
  database: string | null;
  /** pgdog's config files when the stack carries a pool */
  pgdog_toml: string | null;
  users_toml: string | null;
  domains: ScannedDomain[];
  containers: { name: string; state: string; service: string | null; image: string; since: string }[];
  /** named volumes of the stack and the size docker reports for them */
  volumes: { name: string; size: string }[];
};

export type Scan = {
  gateway: { installed: boolean; running: boolean };
  services: ScannedService[];
};

/** One line of a running job, then a final event with `done`. */
export type JobEvent = {
  server: string;
  service: string;
  /** which command owns these lines; absent means delete */
  action?: "deploy" | "delete" | "remove";
  /** compose service a `remove` acted on */
  target?: string;
  line?: string;
  done?: boolean;
  ok?: boolean;
  error?: string | null;
  /** the recorded run, deploy only */
  run?: DeploymentRun;
};

/** Progress from a job the backend runs off-thread (delete, for now). */
export const onJob = (handler: (event: JobEvent) => void) =>
  listen<JobEvent>("service-job", (event) => handler(event.payload));

/** `docker compose logs -f` tick, or `done` when the stream ended. */
/** One `compose up` the app ran; the host keeps no such history. */
export type DeploymentRun = {
  id: string;
  /** unix seconds */
  started: number;
  seconds: number;
  status: "success" | "failed";
  image: string;
};

/** One sample of a host's vitals; sizes are bytes, uptime seconds. */
export type Metrics = {
  cpu: number;
  memUsed: number;
  memTotal: number;
  diskUsed: number;
  diskTotal: number;
  load: number;
  uptime: number;
  cores: number;
  /** Bytes per second over the probe's one-second window. */
  netRx: number;
  netTx: number;
};

/** One image on the host, as the Images card lists it. */
export type Plan = "free" | "pro" | "team";

export type LicenseStatus =
  | { kind: "none" }
  | { kind: "active" }
  | { kind: "grace"; days_left: number }
  | { kind: "expired" }
  | { kind: "wrong_machine" }
  | { kind: "invalid"; reason: string };

/** `null` limits mean the plan does not limit that resource. */
export type LicenseState = {
  plan: Plan;
  status: LicenseStatus;
  limits: { servers: number | null; services: number | null };
  licensee: string | null;
  seats: number | null;
  /** Unix seconds; `null` is a perpetual licence. */
  expires_at: number | null;
};

export type ImageUse = {
  container: string;
  state: string;
  /** stack directory name under /opt/noah, empty outside a stack */
  stack: string;
  /** compose service name, empty when not started by compose */
  service: string;
};

export type Image = {
  /** `sha256:…` */
  id: string;
  repo: string;
  tag: string;
  size: string;
  /** no container, running or stopped, is built from it */
  unused: boolean;
  /** the gateway runs from it: deleting it would stop every hostname */
  gateway: boolean;
  /** containers built from this image and the stacks they belong to */
  usedBy: ImageUse[];
};

/** One stored `docker stats` sample, summed over a stack's containers. */
export type ServiceSample = {
  /** unix seconds */
  at: number;
  /** percent of all cores */
  cpu: number;
  /** percent of host memory */
  mem: number;
  /** bytes since each container started; two samples make a rate */
  netRx: number;
  netTx: number;
};

export type LogEvent = {
  server: string;
  service: string;
  line?: string;
  done?: boolean;
  /** follow stream the line came from; a stale stream must not paint */
  token?: number;
};

export const onLog = (handler: (event: LogEvent) => void) =>
  listen<LogEvent>("service-log", (event) => handler(event.payload));

export const api = {
  servers: () => invoke<ApiServer[]>("servers"),
  licenseState: () => invoke<LicenseState>("license_state"),
  getEdition: () =>
    invoke<{ name: string; features: string[]; canActivate: boolean }>("get_edition"),
  getMachineId: () => invoke<{ id: string; weak: boolean }>("get_machine_id"),
  activateLicense: (key: string, label?: string) =>
    invoke<LicenseState>("activate_license", { key, label: label?.trim() || null }),
  deactivateLicense: () => invoke<LicenseState>("deactivate_license"),
  hostKey: (input: NewServer) => invoke<HostKey>("host_key", { input }),
  /** `fingerprint` is the one `hostKey()` showed: a different key is refused. */
  trustHostKey: (input: NewServer, fingerprint: string) =>
    invoke<void>("trust_host_key", { input, fingerprint }),
  addServer: (input: NewServer) => invoke<ApiServer>("add_server", { input }),
  updateServer: (id: string, input: NewServer) => invoke<ApiServer>("update_server", { id, input }),
  probeServer: (id: string) => invoke<ApiServer>("probe_server", { id }),
  scanServices: (id: string) => invoke<Scan>("scan_services", { id }),
  createService: (id: string, service: string) => invoke<void>("create_service", { id, service }),
  checkCompose: (id: string, service: string, compose: string) =>
    invoke<string[]>("check_compose", { id, service, compose }),
  writeCompose: (id: string, service: string, compose: string) =>
    invoke<void>("write_compose", { id, service, compose }),
  saveSource: (id: string, service: string, source: Source, token?: string) =>
    invoke<void>("save_source", { id, service, source, token: token || null }),
  /** `null` on paid plans; otherwise the server's service count (Free limit). */
  serviceRoom: (id: string) => invoke<number | null>("service_room", { id }),
  installHooks: (id: string, host: string) =>
    invoke<void>("install_hooks", { id, host }),
  githubStatus: () => invoke<GithubStatus>("github_status"),
  /** Opens GitHub to create/install the app; resolves once installed. */
  githubConnect: () => invoke<GithubStatus>("github_connect"),
  githubDisconnect: () => invoke<GithubStatus>("github_disconnect"),
  githubRefresh: () => invoke<GithubStatus>("github_refresh"),
  githubRepos: () => invoke<GithubRepo[]>("github_repos"),
  githubBranches: (repo: string) => invoke<string[]>("github_branches", { repo }),
  /** Creates the repo webhook with the connected app; no token prompt. */
  enableGithubDeploy: (id: string, service: string, host: string) =>
    invoke<void>("enable_github_deploy", { id, service, host }),
  writeEnv: (id: string, service: string, env: string) =>
    invoke<void>("write_env", { id, service, env }),
  /** Files that belong to a service the app generated itself (its `database`
   * marker, the pool's config). Only names the app writes are accepted. */
  writeFiles: (id: string, service: string, files: Record<string, string>) =>
    invoke<void>("write_files", { id, service, files }),
  /** Adds firewall rules for a published port, returning the firewall's own word
   * on whether they are in force: "active", "inactive" or "absent". */
  allowPort: (id: string, port: number, allow: string[]) =>
    invoke<string>("allow_port", { id, port, allow }),
  deployService: (id: string, service: string) =>
    invoke<void>("deploy_service", { id, service }),
  /** Restarts what already runs, without recreating it or touching its files. */
  restartService: (id: string, service: string) =>
    invoke<string>("restart_service", { id, service }),
  stopService: (id: string, service: string) =>
    invoke<string>("stop_service", { id, service }),
  startService: (id: string, service: string) =>
    invoke<string>("start_service", { id, service }),
  deployments: (id: string, service: string) =>
    invoke<DeploymentRun[]>("deployments", { id, service }),
  serverMetrics: (id: string) => invoke<Metrics>("server_metrics", { id }),
  serviceMetrics: (id: string, service: string, seconds: number) =>
    invoke<ServiceSample[]>("service_metrics", { id, service, seconds }),
  serviceLogs: (id: string, service: string, target?: string) =>
    invoke<string>("service_logs", { id, service, tail: 200, target: target ?? null }),
  startLogs: (id: string, service: string, target?: string) =>
    invoke<number>("start_logs", { id, service, target: target ?? null }),
  stopLogs: (id: string, service: string, token: number) =>
    invoke<void>("stop_logs", { id, service, token }),
  saveDomains: (id: string, service: string, domains: Domain[]) =>
    invoke<void>("save_domains", { id, service, domains }),
  installGateway: (id: string, email: string) => invoke<void>("install_gateway", { id, email }),
  /** `force` deletes the files without running `down`: only for a stack compose
   * cannot stop. */
  removeService: (
    id: string,
    service: string,
    volumes: boolean,
    images: boolean,
    force = false,
  ) => invoke<void>("remove_service", { id, service, volumes, images, force }),
  removeContainers: (
    id: string,
    service: string,
    target: string,
    images: boolean,
    volumes: boolean,
  ) => invoke<void>("remove_containers", { id, service, target, images, volumes }),
  listImages: (id: string) => invoke<Image[]>("list_images", { id }),
  removeImages: (id: string, images: string[]) => invoke<void>("remove_images", { id, images }),
  pullImage: (id: string, reference: string) => invoke<string>("pull_image", { id, reference }),
  verifyDomain: (id: string, host: string) => invoke<string | null>("verify_domain", { id, host }),
  removeServer: (id: string) => invoke<void>("remove_server", { id }),
};
