// Mock state for the UI shell. Every action here will move behind a Tauri
// command later; screens should not know that.

import {
  api,
  inTauri,
  onJob,
  onLog,
  type ApiServer,
  type DeploymentRun,
  type Image,
  type JobEvent,
  type Metrics,
  type LicenseState,
  type ScannedService,
  type ServiceSample,
} from "./api";
import {
  connectTo,
  databaseCompose,
  databaseEnv,
  databaseMarker,
  engineById,
  fromMarker,
  imageFor,
  pgdogToml,
  pgdogUsers,
  type DatabaseConfig,
  type DatabaseMarker,
} from "./database";
import { openUrl } from "@tauri-apps/plugin-opener";
import { toast } from "./utils/toast.svelte";
import { readResources, readRuntime, replaceImage } from "./compose";

export type ServerStatus = "online" | "offline" | "connecting";
export type ServiceKind = "compose" | "application" | "database";
export type ServiceStatus = "running" | "stopped" | "deploying" | "error";
export type DnsState = "ok" | "pending" | "fail";

export interface Domain {
  host: string;
  /** compose service (or the service itself) that receives this hostname */
  target: string;
  /** container port this hostname forwards to */
  port: number;
  dns: DnsState;
  /** the user asked the gateway for a certificate */
  cert: boolean;
  tls: "active" | "pending" | "none";
  /** parked: the row and its certificate stay, but nothing routes to it and its
   * compose service may leave the file */
  enabled: boolean;
  /** the backend speaks h2c, so the gateway forwards HTTP/2 instead of 1.1 */
  grpc: boolean;
}
export type LogLevel = "info" | "warn" | "error" | "debug";

export interface Server {
  id: string;
  name: string;
  host: string;
  user: string;
  port?: number;
  keyPath?: string;
  region: string;
  os: string;
  docker: string;
  compose: string;
  engine: string;
  status: ServerStatus;
  uptime: string;
  cpu: number;
  ram: number;
  disk: number;
  hookHost?: string | null;
}

export interface Deployment {
  id: string;
  sha: string;
  ref: string;
  image: string;
  status: "success" | "failed" | "building";
  started: string;
  duration: string;
  author: string;
}

export interface Container {
  id: string;
  /** docker compose service the container belongs to */
  service?: string;
  name: string;
  image: string;
  state: "running" | "exited" | "restarting";
  cpu: string;
  mem: string;
  uptime: string;
}

export interface EnvVar {
  key: string;
  value: string;
  secret: boolean;
}

export interface Volume {
  name: string;
  size: string;
  mount: string;
  snapshots: number;
  last: string;
}

export interface LogLine {
  at: string;
  level: LogLevel;
  msg: string;
}

export interface Service {
  id: string;
  serverId: string;
  /** slug: docker compose project/file names, systemd unit names */
  name: string;
  /** what the UI shows; falls back to the slug */
  displayName?: string;
  description?: string;
  kind: ServiceKind;
  status: ServiceStatus;
  image: string;
  ports: number[];
  /** running copies per compose service (or per service): target → count */
  scale: Record<string, number>;
  created: string;
  domains: Domain[];
  git?: { repo: string; branch: string; dockerfile: string; autoDeploy: boolean };
  /** source marker for services built from a git repository */
  source?: import("./api").Source;
  database?: DatabaseMarker & {
    /** reported by the host once it can measure the volume; unknown until then */
    size?: string;
  };
  /** pgdog's config files, when the host has them next to the compose file */
  pgdogToml?: string;
  pgdogUsers?: string;
  env: EnvVar[];
  deployments: Deployment[];
  containers: Container[];
  volumes: Volume[];
  logs: LogLine[];
  metrics: { cpu: number; mem: number; net: string; series: number[] };
  compose: string;
}

export const TABS = [
  { id: "general", label: "General" },
  { id: "environment", label: "Environment" },
  { id: "domain", label: "Domain" },
  { id: "deployments", label: "Deployments" },
  { id: "containers", label: "Containers" },
  { id: "volumes", label: "Volumes" },
  { id: "logs", label: "Logs" },
  { id: "monitoring", label: "Monitoring" },
  { id: "advanced", label: "Advanced" },
] as const;

export type TabId = (typeof TABS)[number]["id"];

const SKIP: Partial<Record<ServiceKind, TabId[]>> = {
  database: ["deployments"],
};

export function tabsFor(kind: ServiceKind) {
  return TABS.filter((tab) => !(SKIP[kind] ?? []).includes(tab.id));
}

const series = (base: number, spread: number, seed: number) =>
  Array.from({ length: 32 }, (_, i) =>
    Math.max(
      1,
      Math.min(
        99,
        base +
          Math.sin((i + seed) / 2.4) * spread +
          Math.sin(i * 1.7 + seed * 2) * (spread / 3),
      ),
    ),
  );

const clock = (i: number) =>
  `21:${String(30 + ((i * 3) % 29)).padStart(2, "0")}:${String((7 + i * 11) % 60).padStart(2, "0")}`;

function logsFor(name: string, seed = 0): LogLine[] {
  const lines: [LogLevel, string][] = [
    ["info", "server listening on 0.0.0.0:3000"],
    ["info", "connected to postgres acme-db:5432"],
    ["debug", "GET /health 200 1.2ms"],
    ["info", "GET /v1/projects 200 14ms"],
    ["warn", "slow query 412ms: select * from events where project_id = $1"],
    ["info", "POST /v1/deployments 201 88ms"],
    ["info", "queue worker picked job deploy:7841"],
    ["error", "upstream timeout after 5000ms (retry 1/3)"],
    ["info", "retry succeeded in 220ms"],
    ["debug", "GC pause 3.1ms, heap 128MB/512MB"],
    ["info", "GET /v1/health 200 0.6ms"],
    ["info", "deployment deploy:7841 finished in 41.2s"],
  ];
  return lines.map(([level, msg], i) => ({
    at: clock(i + seed),
    level,
    msg: `${name}: ${msg}`,
  }));
}

const composeYaml = `services:
  web:
    image: nginx:1.27-alpine
    restart: unless-stopped
    ports:
      - "8080:80"
    volumes:
      - ./public:/usr/share/nginx/html:ro
      - web-cache:/var/cache/nginx
    labels:
      - traefik.enable=true
      - traefik.http.routers.acme-web.rule=Host(\`acme.dev\`)
      - traefik.http.services.acme-web.loadbalancer.server.port=80

  cache:
    image: redis:7-alpine
    restart: unless-stopped
    command: redis-server --maxmemory 256mb

volumes:
  web-cache:
`;

const grafanaYaml = `services:
  grafana:
    image: grafana/grafana:11.2.0
    restart: unless-stopped
    ports:
      - "3001:3000"
    environment:
      GF_SERVER_ROOT_URL: https://grafana.acme.dev
    volumes:
      - grafana-data:/var/lib/grafana
    labels:
      - traefik.enable=true
      - traefik.http.routers.grafana.rule=Host(\`grafana.acme.dev\`)
      - traefik.http.services.grafana.loadbalancer.server.port=3000

volumes:
  grafana-data:
`;

export type GatewayState = { installed: boolean; running: boolean };

export const db = $state<{
  servers: Server[];
  services: Service[];
  /** Server id → gateway state, filled by the last scan. */
  gateways: Record<string, GatewayState>;
}>({
  servers: [
    {
      id: "srv-hetzner",
      name: "hetzner-fsn1",
      host: "116.203.44.18",
      user: "root",
      region: "Falkenstein, DE",
      os: "Ubuntu 24.04",
      docker: "27.3.1",
      compose: "2.29.1",
      engine: "0.4.2",
      status: "online",
      uptime: "41 days",
      cpu: 24,
      ram: 61,
      disk: 38,
    },
    {
      id: "srv-contabo",
      name: "contabo-stl",
      host: "144.91.78.203",
      user: "deploy",
      region: "St. Louis, US",
      os: "Ubuntu 22.04",
      docker: "27.2.0",
      compose: "2.29.1",
      engine: "0.4.2",
      status: "online",
      uptime: "9 days",
      cpu: 12,
      ram: 44,
      disk: 71,
    },
    {
      id: "srv-edge",
      name: "edge-sfo",
      host: "198.51.100.7",
      user: "root",
      region: "San Francisco, US",
      os: "Debian 12",
      docker: "26.1.4",
      compose: "2.28.1",
      engine: "0.3.9",
      status: "offline",
      uptime: "—",
      cpu: 0,
      ram: 0,
      disk: 0,
    },
  ],

  services: [
    {
      id: "svc-api",
      serverId: "srv-hetzner",
      name: "api",
      kind: "application",
      status: "running",
      image: "ghcr.io/acme/api:9f2c1ab",
      ports: [3000],
      scale: { api: 3 },
      created: "3 months ago",
      domains: [{ host: "api.acme.dev", target: "api", port: 3000, dns: "ok", cert: true, tls: "active", grpc: false, enabled: true }],
      git: { repo: "github.com/acme/api", branch: "main", dockerfile: "Dockerfile", autoDeploy: true },
      env: [
        { key: "NODE_ENV", value: "production", secret: false },
        { key: "PORT", value: "3000", secret: false },
        { key: "LOG_LEVEL", value: "info", secret: false },
        { key: "DATABASE_URL", value: "postgres://acme:8f3k2m9x@acme-db:5432/app", secret: true },
        { key: "REDIS_URL", value: "redis://acme-redis:6379/0", secret: true },
      ],
      deployments: [
        { id: "d1", sha: "9f2c1ab", ref: "main", image: "ghcr.io/acme/api:9f2c1ab", status: "success", started: "2h ago", duration: "41s", author: "chris" },
        { id: "d2", sha: "1d07e44", ref: "main", image: "ghcr.io/acme/api:1d07e44", status: "success", started: "yesterday", duration: "44s", author: "chris" },
        { id: "d3", sha: "b31f0c9", ref: "main", image: "ghcr.io/acme/api:b31f0c9", status: "failed", started: "yesterday", duration: "12s", author: "ci" },
        { id: "d4", sha: "77aa210", ref: "main", image: "ghcr.io/acme/api:77aa210", status: "success", started: "3d ago", duration: "39s", author: "chris" },
      ],
      containers: [
        { id: "a1", service: "web", name: "acme-api-web-1", image: "ghcr.io/acme/api:9f2c1ab", state: "running", cpu: "4%", mem: "186 MB", uptime: "2h" },
        { id: "a2", service: "web", name: "acme-api-web-2", image: "ghcr.io/acme/api:9f2c1ab", state: "running", cpu: "3%", mem: "181 MB", uptime: "2h" },
        { id: "a3", service: "web", name: "acme-api-web-3", image: "ghcr.io/acme/api:9f2c1ab", state: "running", cpu: "5%", mem: "190 MB", uptime: "2h" },
      ],
      volumes: [{ name: "api-uploads", size: "1.8 GB", mount: "/app/uploads", snapshots: 6, last: "today 02:00" }],
      logs: logsFor("api"),
      metrics: { cpu: 23, mem: 61, net: "1.2 MB/s", series: series(30, 14, 1) },
      compose: "",
    },
    {
      id: "svc-worker",
      serverId: "srv-hetzner",
      name: "worker",
      kind: "application",
      status: "running",
      image: "ghcr.io/acme/api:9f2c1ab",
      ports: [],
      scale: { worker: 2 },
      created: "3 months ago",
      domains: [],
      git: { repo: "github.com/acme/api", branch: "main", dockerfile: "Dockerfile.worker", autoDeploy: true },
      env: [
        { key: "NODE_ENV", value: "production", secret: false },
        { key: "QUEUE", value: "deployments,events", secret: false },
        { key: "DATABASE_URL", value: "postgres://acme:8f3k2m9x@acme-db:5432/app", secret: true },
      ],
      deployments: [
        { id: "w1", sha: "9f2c1ab", ref: "main", image: "ghcr.io/acme/api:9f2c1ab", status: "success", started: "2h ago", duration: "33s", author: "chris" },
        { id: "w2", sha: "1d07e44", ref: "main", image: "ghcr.io/acme/api:1d07e44", status: "success", started: "yesterday", duration: "35s", author: "chris" },
      ],
      containers: [
        { id: "b1", service: "worker", name: "acme-api-worker-1", image: "ghcr.io/acme/api:9f2c1ab", state: "running", cpu: "12%", mem: "212 MB", uptime: "2h" },
        { id: "b2", service: "worker", name: "acme-api-worker-2", image: "ghcr.io/acme/api:9f2c1ab", state: "running", cpu: "9%", mem: "204 MB", uptime: "2h" },
      ],
      volumes: [],
      logs: logsFor("worker", 3),
      metrics: { cpu: 17, mem: 42, net: "0.4 MB/s", series: series(18, 9, 3) },
      compose: "",
    },
    {
      id: "svc-db",
      serverId: "srv-hetzner",
      name: "db",
      kind: "database",
      status: "running",
      image: "postgres:16-alpine",
      ports: [5432],
      scale: { db: 1 },
      created: "3 months ago",
      domains: [],
      database: {
        engineId: "postgres",
        engine: "PostgreSQL",
        version: "16",
        name: "app",
        user: "acme",
        port: 5432,
        exposure: "internal",
        allow: [],
        limits: { cpus: "2", memory: "4g", disk: "10G" },
        pool: { size: 20, mode: "transaction" },
        size: "48 GB",
      },
      env: [
        { key: "POSTGRES_USER", value: "acme", secret: false },
        { key: "POSTGRES_DB", value: "app", secret: false },
        { key: "POSTGRES_PASSWORD", value: "8f3k2m9xQp7Lw2", secret: true },
      ],
      deployments: [],
      containers: [
        { id: "c1", service: "db", name: "acme-db-1", image: "postgres:16-alpine", state: "running", cpu: "2%", mem: "1.4 GB", uptime: "41d" },
      ],
      volumes: [{ name: "pgdata", size: "48 GB", mount: "/var/lib/postgresql/data", snapshots: 14, last: "today 02:00" }],
      logs: logsFor("db", 6),
      metrics: { cpu: 8, mem: 71, net: "22 KB/s", series: series(9, 5, 6) },
      compose: "",
    },
    {
      id: "svc-web",
      serverId: "srv-hetzner",
      name: "web",
      kind: "compose",
      status: "running",
      image: "nginx:1.27-alpine",
      ports: [8080],
      scale: { web: 2, cache: 1 },
      created: "2 months ago",
      domains: [
        { host: "acme.dev", target: "web", port: 8080, dns: "ok", cert: true, tls: "active", grpc: false, enabled: true },
        { host: "www.acme.dev", target: "web", port: 8080, dns: "ok", cert: true, tls: "active", grpc: false, enabled: false },
      ],
      env: [{ key: "SITE_ENV", value: "production", secret: false }],
      deployments: [
        { id: "x1", sha: "—", ref: "compose", image: "nginx:1.27-alpine", status: "success", started: "6d ago", duration: "9s", author: "chris" },
      ],
      containers: [
        { id: "e1", service: "web", name: "acme-web-web-1", image: "nginx:1.27-alpine", state: "running", cpu: "0%", mem: "14 MB", uptime: "6d" },
        { id: "e2", service: "web", name: "acme-web-web-2", image: "nginx:1.27-alpine", state: "running", cpu: "0%", mem: "13 MB", uptime: "6d" },
        { id: "e3", service: "cache", name: "acme-web-cache-1", image: "redis:7-alpine", state: "running", cpu: "0%", mem: "9 MB", uptime: "6d" },
      ],
      volumes: [{ name: "web-cache", size: "220 MB", mount: "/var/cache/nginx", snapshots: 2, last: "4 days ago" }],
      logs: logsFor("web", 2),
      metrics: { cpu: 3, mem: 11, net: "340 KB/s", series: series(4, 3, 2) },
      compose: composeYaml,
    },
    {
      id: "svc-docs",
      serverId: "srv-hetzner",
      name: "docs",
      kind: "compose",
      status: "stopped",
      image: "nginx:1.27-alpine",
      ports: [],
      scale: { docs: 1 },
      created: "2 months ago",
      domains: [{ host: "docs.acme.dev", target: "docs", port: 3001, dns: "ok", cert: true, tls: "pending", grpc: false, enabled: true }],
      env: [],
      deployments: [],
      containers: [],
      volumes: [],
      logs: [],
      metrics: { cpu: 0, mem: 0, net: "0 B/s", series: series(2, 1, 4) },
      compose: composeYaml,
    },
    {
      id: "svc-grafana",
      serverId: "srv-contabo",
      name: "grafana",
      kind: "compose",
      status: "running",
      image: "grafana/grafana:11.2.0",
      ports: [3001],
      scale: { grafana: 1 },
      created: "3 weeks ago",
      domains: [{ host: "grafana.acme.dev", target: "grafana", port: 3000, dns: "ok", cert: true, tls: "active", grpc: false, enabled: true }],
      env: [{ key: "GF_SECURITY_ADMIN_PASSWORD", value: "admVn8k21", secret: true }],
      deployments: [
        { id: "g1", sha: "—", ref: "compose", image: "grafana/grafana:11.2.0", status: "success", started: "3w ago", duration: "18s", author: "chris" },
      ],
      containers: [
        { id: "f1", service: "grafana", name: "tools-grafana-1", image: "grafana/grafana:11.2.0", state: "running", cpu: "1%", mem: "94 MB", uptime: "3w" },
      ],
      volumes: [{ name: "grafana-data", size: "380 MB", mount: "/var/lib/grafana", snapshots: 3, last: "yesterday" }],
      logs: logsFor("grafana", 4),
      metrics: { cpu: 5, mem: 22, net: "60 KB/s", series: series(6, 4, 5) },
      compose: grafanaYaml,
    },
  ],
  gateways: {},
});

export const serverById = (id: string | undefined) => db.servers.find((server) => server.id === id);
export const serviceById = (id: string | undefined) => db.services.find((service) => service.id === id);
/** Live host vitals, refreshed while a server page is open. */
export type LiveMetrics = Metrics & {
  series: { cpu: number[]; mem: number[]; disk: number[]; net: number[] };
};

export let live = $state<Record<string, LiveMetrics>>({});
export const metricsOf = (serverId: string | undefined) =>
  serverId ? live[serverId] : undefined;

const share = (used: number, total: number) => (total > 0 ? Math.round((100 * used) / total) : 0);
const tail = (values: number[], next: number) => [...values, next].slice(-60);

/** Stored stack samples per service id, for the range the tab last asked for. */
export let samplesByService = $state<Record<string, ServiceSample[]>>({});

/** Backend sampler writes once a minute; the tab re-reads the range it shows. */
export async function loadMetrics(service: Service, seconds: number) {
  if (!inTauri) return;
  try {
    samplesByService[service.id] = await api.serviceMetrics(
      service.serverId,
      service.name,
      seconds,
    );
  } catch {
    // Keep the last series: a sleeping VPS should not blank the chart.
  }
}

/** One sample costs a second on the host (two /proc reads), so poll sparingly. */
export async function refreshMetrics(server: Server) {
  if (!inTauri) return;
  try {
    const sample = await api.serverMetrics(server.id);
    const previous = live[server.id]?.series;
    live[server.id] = {
      ...sample,
      series: {
        cpu: tail(previous?.cpu ?? [], Math.round(sample.cpu)),
        mem: tail(previous?.mem ?? [], share(sample.memUsed, sample.memTotal)),
        disk: tail(previous?.disk ?? [], share(sample.diskUsed, sample.diskTotal)),
        net: tail(previous?.net ?? [], sample.netRx + sample.netTx),
      },
    };
  } catch {
    // A sleeping VPS should not wipe the last sample; the page shows it greyed.
  }
}

export const servicesOf = (serverId: string | undefined) =>
  db.services.filter((service) => service.serverId === serverId);

/** Services are keyed by directory name, which is unique per server. */
const serviceNamed = (serverId: string, name: string) =>
  db.services.find((service) => service.serverId === serverId && service.name === name);

/** Keys under `services:` in the pasted YAML. Containers are authoritative once
 * a stack has run; before that this is all the app knows. */
function composeKeys(yaml: string) {
  const lines = yaml.split("\n");
  const start = lines.findIndex((line) => /^services:\s*$/.test(line));
  if (start < 0) return [];
  const keys: string[] = [];
  for (const line of lines.slice(start + 1)) {
    // volumes:, networks: and every other top-level key end the block, and their
    // children sit at the same depth as a service name.
    if (/^\S/.test(line)) break;
    const name = /^ {2}([A-Za-z0-9._-]+):\s*$/.exec(line)?.[1];
    if (name) keys.push(name);
  }
  return keys;
}

/** Named volumes the compose text mounts, by key → path inside the container.
 * Reads only `key:/path` entries; a bind mount or a port is not a named volume. */
function composeMounts(yaml: string): Record<string, string> {
  const mounts: Record<string, string> = {};
  for (const line of yaml.split("\n")) {
    const match = /^\s*-\s+([A-Za-z0-9._-]+):(\/\S*)\s*$/.exec(line);
    if (match && !(match[1] in mounts)) mounts[match[1]] = match[2];
  }
  return mounts;
}

/** Compose services in a stack — what `docker compose config --services` reports. */
export const composeServices = (service: Service) => [
  ...new Set([
    ...service.containers
      .map((container) => container.service)
      .filter((name): name is string => !!name),
    ...composeKeys(service.compose),
  ]),
];

/** Keys that look secret are masked in the Environment tab. */
export const SECRETISH = /SECRET|PASSWORD|PASSWD|TOKEN|_KEY|PRIVATE|CREDENTIAL/i;

/** `.env` text: one `KEY=value` per line, `#` comments and blanks skipped. */
export function parseEnv(text: string, prior: EnvVar[] = []): EnvVar[] {
  const out: EnvVar[] = [];
  for (const line of text.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const at = trimmed.indexOf("=");
    if (at < 1) continue;
    const key = trimmed.slice(0, at).trim();
    out.push({
      key,
      value: trimmed.slice(at + 1).trim(),
      secret: prior.find((row) => row.key === key)?.secret ?? SECRETISH.test(key),
    });
  }
  return out;
}

export const envText = (rows: EnvVar[]) =>
  rows.map((row) => `${row.key}=${row.value}`).join("\n");

const unquote = (value: string) => {
  const trimmed = value.trim();
  const quoted = /^(["'])(.*)\1$/.exec(trimmed);
  return quoted ? quoted[2] : trimmed;
};

/** Pulls literal `environment:` values out of a compose file and rewrites each
 * to `${KEY}` — compose fills it from .env — returning the pairs to store.
 * `environment` must be a block (list or map); inline flow style is left alone. */
export function extractComposeEnv(compose: string): { compose: string; vars: EnvVar[] } {
  const lines = compose.split("\n");
  const vars: EnvVar[] = [];
  let base = -1; // indent of the `environment:` key; -1 = outside a block
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^(\s*)environment:\s*$/.test(line)) {
      base = line.match(/^\s*/)![0].length;
      continue;
    }
    if (base < 0 || !line.trim()) continue;
    if (line.match(/^\s*/)![0].length <= base) {
      base = -1; // block ended; this line is outside it
      continue;
    }
    const list = /^(\s*)-\s*([A-Za-z_][A-Za-z0-9_.]*)=(.*)$/.exec(line);
    if (list) {
      const key = list[2];
      vars.push({ key, value: unquote(list[3]), secret: SECRETISH.test(key) });
      lines[i] = `${list[1]}- ${key}=\${${key}}`;
      continue;
    }
    const map = /^(\s*)([A-Za-z_][A-Za-z0-9_.]*)\s*:\s*(.*)$/.exec(line);
    if (map) {
      const key = map[2];
      const value = unquote(map[3]);
      // `${OTHER}` already reads from the environment; nothing literal to move.
      if (value && !/^\$\{[^}]+\}$/.test(value)) {
        vars.push({ key, value, secret: SECRETISH.test(key) });
      }
      lines[i] = `${map[1]}${key}: \${${key}}`;
    }
  }
  return { compose: lines.join("\n"), vars };
}

/** Moves literal `environment:` values from the compose file into the service
 * env, leaving `${KEY}` behind so compose still feeds the container from .env. */
export function absorbComposeEnv(service: Service, compose: string): string {
  const { compose: rewritten, vars } = extractComposeEnv(compose);
  if (vars.length) {
    const merged = new Map(service.env.map((row) => [row.key, row]));
    for (const row of vars) merged.set(row.key, row);
    service.env = [...merged.values()];
  }
  return rewritten;
}

/** Service root, without a tab: the sidebar highlights on this prefix. */
export const serviceRoot = (service: Service) =>
  `/servers/${service.serverId}/services/${service.id}`;

export const servicePath = (service: Service, tab = "general") =>
  `${serviceRoot(service)}/${tab}`;

let next = 0;
const uid = (prefix: string) => `${prefix}-${++next}`;

/** Maps a backend server row into the UI model. Numbers the probe does not
 * produce (cpu/ram/disk load) stay 0 until a metrics call exists. */
export function fromApi(row: ApiServer): Server {
  const probe = row.probe;
  return {
    id: row.id,
    name: row.name,
    host: row.host,
    user: row.user,
    port: row.port,
    keyPath: row.auth.path ?? "",
    hookHost: row.hook_host ?? null,
    region: "—",
    os: probe?.os ?? "Unknown",
    docker: probe?.docker ?? "—",
    compose: probe?.compose ?? "—",
    engine: probe?.engine ?? "—",
    status: probe ? "online" : "offline",
    uptime: "—",
    cpu: 0,
    ram: 0,
    disk: 0,
  };
}

/** Loads servers from the local database. Services still belong to the mock
 * store, so entries pointing at servers the backend does not have are dropped
 * instead of dangling. */
/** Drops a server and everything scoped to it. */
export function removeServer(id: string) {
  db.servers = db.servers.filter((server) => server.id !== id);
  db.services = db.services.filter((service) => service.serverId !== id);
}

/** The plan in force. Loaded at start and after activation; Rust keeps no
 *  cache, so a re-read is the whole refresh. */
export const license = $state<{ value: LicenseState | null }>({ value: null });

export async function loadLicense() {
  if (!inTauri) return;
  try {
    license.value = await api.licenseState();
  } catch {
    // The Plan section says the state is unknown rather than claiming Free.
    license.value = null;
  }
}

export async function activateLicense(key: string, label?: string) {
  license.value = await api.activateLicense(key, label);
}

export async function deactivateLicense() {
  license.value = await api.deactivateLicense();
}

export async function syncServers() {
  if (!inTauri) return;
  const rows = await api.servers();
  db.servers = rows.map(fromApi);
  const known = new Set(db.servers.map((server) => server.id));
  db.services = db.services.filter((service) => known.has(service.serverId));

  // The stored probe is a snapshot, so refresh it: the dot should say whether
  // the host answers now, not whether it answered when it was added.
  for (const server of db.servers) void refresh(server);
}

async function refresh(server: Server) {
  server.status = "connecting";
  try {
    Object.assign(server, fromApi(await api.probeServer(server.id)));
  } catch {
    server.status = "offline";
    return;
  }
  // A failed scan leaves the old services alone; the dot already said whether
  // the host answers.
  void syncServices(server.id).catch(() => {});
}

export const slugify = (value: string) =>
  value
    .toLowerCase()
    .trim()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");

export const serviceIdFor = (serverId: string, service: string) =>
  `svc-${serverId}-${service}`;

/** Maps one compose file from the host into the UI model. Anything the host
 * does not report stays empty until its tab gets wired. */
function parseSource(text: string | null | undefined): import("./api").Source | undefined {
  if (!text) return undefined;
  try {
    const parsed = JSON.parse(text);
    return parsed && (parsed.kind === "app" || parsed.kind === "compose-git")
      ? (parsed as import("./api").Source)
      : undefined;
  } catch {
    return undefined;
  }
}

function fromScan(serverId: string, row: ScannedService): Service {
  const database = parseDatabase(row.database);
  const source = parseSource(row.source);
  const containers: Container[] = row.containers.map((container) => ({
    id: `${serviceIdFor(serverId, row.service)}-${container.name}`,
    name: container.name,
    service: container.service ?? row.service,
    image: container.image || "—",
    state:
      container.state === "running" || container.state === "restarting"
        ? container.state
        : "exited",
    cpu: "—",
    mem: "—",
    uptime: container.since || "—",
  }));
  return {
    id: serviceIdFor(serverId, row.service),
    serverId,
    name: row.service,
    displayName: row.name?.trim() || source?.name?.trim() || undefined,
    kind: source ? (source.kind === "app" ? "application" : "compose") : database ? "database" : "compose",
    status: containers.some((container) => container.state === "running") ? "running" : "stopped",
    image: database ? imageFor(database.engineId, database.version) : "—",
    ports: [],
    scale: readRuntime(row.compose).scale,
    created: "—",
    domains: row.domains.map((domain) => ({
      host: domain.host,
      target: domain.target,
      port: domain.port,
      dns: "pending",
      cert: domain.cert,
      tls: domain.cert ? (domain.tls ? "active" : "pending") : "none",
      enabled: domain.enabled,
      grpc: domain.grpc,
    })),
    env: parseEnv(row.env),
    deployments: [],
    containers,
    volumes: scannedVolumes(row),
    logs: [],
    metrics: { cpu: 0, mem: 0, net: "—", series: [] },
    compose: row.compose,
    database: database ?? undefined,
    source,
    pgdogToml: row.pgdog_toml || undefined,
    pgdogUsers: row.users_toml || undefined,
  };
}

/** What docker reports, with the mount path the compose file names for it. No
 * snapshots: nothing takes them yet, so the tab says so instead of inventing. */
function scannedVolumes(row: ScannedService): Volume[] {
  const mounts = composeMounts(row.compose);
  return row.volumes.map((volume) => ({
    name: volume.name,
    size: volume.size,
    mount: mounts[volume.name] ?? "",
    snapshots: 0,
    last: "—",
  }));
}

/** The `database` file the app wrote next to a stack's compose file. Absent or
 * unreadable means a plain compose stack, which is the safe way to read it. */
function parseDatabase(text: string | null): DatabaseMarker | null {
  if (!text) return null;
  try {
    const marker = JSON.parse(text) as DatabaseMarker;
    if (typeof marker?.engineId !== "string" || typeof marker?.version !== "string") return null;
    // A marker written before access or disk limits were recorded, or one edited by hand.
    return {
      ...marker,
      limits: {
        cpus: marker.limits?.cpus ?? "1",
        memory: marker.limits?.memory ?? "1g",
        disk: marker.limits?.disk ?? "",
      },
      exposure:
        marker.exposure === "tunnel" || marker.exposure === "published"
          ? marker.exposure
          : "internal",
      allow: Array.isArray(marker.allow)
        ? marker.allow.filter((entry) => typeof entry === "string")
        : [],
    };
  } catch {
    return null;
  }
}

/** Replaces this server's services with what the host reports. */
export async function syncServices(serverId: string) {
  if (!inTauri) return;
  const { gateway, services: rows } = await api.scanServices(serverId);
  db.gateways[serverId] = gateway;
  const known = new Set(rows.map((row) => serviceIdFor(serverId, row.service)));
  const merged = new Map(
    db.services
      .filter((service) => service.serverId !== serverId || known.has(service.id))
      .map((service) => [service.id, service]),
  );
  for (const row of rows) {
    const service = fromScan(serverId, row);
    merged.set(service.id, service);
  }
  db.services = [...merged.values()];
}

export function addServer(name: string, host: string, user: string) {
  const server: Server = {
    id: uid("srv"),
    name,
    host,
    user,
    region: "—",
    os: "Unknown",
    docker: "—",
    compose: "—",
    engine: "—",
    status: "connecting",
    uptime: "—",
    cpu: 0,
    ram: 0,
    disk: 0,
  };
  db.servers.push(server);
  // Mock: the connect probe lands a moment later.
  setTimeout(() => {
    server.status = "online";
    server.os = "Ubuntu 24.04";
    server.docker = "27.3.1";
    server.compose = "2.29.1";
    server.engine = "0.4.2";
    server.uptime = "0 min";
  }, 1400);
  return server;
}

export function addService(
  serverId: string,
  kind: ServiceKind,
  name: string,
  opts: { displayName?: string; description?: string; database?: DatabaseConfig; compose?: string } = {},
) {
  const database = opts.database;
  const service: Service = {
    id: uid("svc"),
    serverId,
    name,
    displayName: opts.displayName?.trim() || name,
    description: opts.description ?? "",
    kind,
    status: "deploying",
    image: database
      ? imageFor(database.engine, database.version)
      : kind === "application"
        ? "—"
        : "nginx:1.27-alpine",
    ports: kind === "application" ? [3000] : [],
    scale: { [name]: 1 },
    created: "just now",
    domains: [],
    database: database ? { ...databaseMarker(database), size: "0 B" } : undefined,
    git:
      kind === "application"
        ? { repo: "", branch: "main", dockerfile: "Dockerfile", autoDeploy: true }
        : undefined,
    env: [],
    deployments: [],
    containers: [],
    volumes: [],
    logs: [],
    metrics: { cpu: 0, mem: 0, net: "0 B/s", series: series(2, 1, 7) },
    compose:
      opts.compose ??
      (kind === "compose"
        ? "services:\n  app:\n    image: nginx:1.27-alpine\n"
        : database
          ? databaseCompose(name, database)
          : ""),
  };
  db.services.push(service);
  setTimeout(() => (service.status = "running"), 1600);
  return service;
}

/** Creates a database: its directory, the generated stack and `.env` on the
 * host, then the marker file a later scan reads to know this is a database and
 * not just another stack of containers. */
export async function createDatabase(
  server: Server,
  appName: string,
  opts: { displayName?: string; description?: string; database: DatabaseConfig },
): Promise<Service> {
  const { database } = opts;
  if (!inTauri) return addService(server.id, "database", appName, opts);

  const progress = toast.show(`Creating ${appName}…`, "info", 0);
  const step = (message: string) => toast.update(progress, message, "info", 0);
  try {
    await api.createService(server.id, appName);
    step(`Writing configuration for ${appName}…`);
    const files: Record<string, string> = {
      database: JSON.stringify(databaseMarker(database), null, 2),
      name: opts.displayName?.trim() || appName,
    };
    if (engineById(database.engine).pool && database.pool.enabled) {
      files["pgdog.toml"] = pgdogToml(appName, database);
      files["users.toml"] = pgdogUsers(database);
    }
    await api.writeFiles(server.id, appName, files);
    // The env file goes down before the stack is applied: compose reads it while
    // starting, and an engine that first boots without its password needs a reset.
    await api.writeEnv(server.id, appName, databaseEnv(database));
    step(
      `Pulling ${imageFor(database.engine, database.version)} and starting the container for ${appName}…`,
    );
    await api.writeCompose(server.id, appName, databaseCompose(appName, database));
    // The database is created either way: rules that could not be added are a
    // warning here, and a firewall that is not running enforces nothing.
    if (database.exposure === "published" && database.allow.length > 0) {
      const { port } = connectTo(appName, databaseMarker(database));
      try {
        const status = await api.allowPort(server.id, port, database.allow);
        if (status !== "active") {
          toast.error(`Port ${port} is not filtered: the host firewall is ${status}.`);
        }
      } catch (error) {
        toast.error(`Could not open port ${port} to those addresses: ${error}`);
      }
    }
    step(`Waiting for ${appName} to report…`);
    await syncServices(server.id);

    const service = db.services.find((entry) => entry.id === serviceIdFor(server.id, appName));
    if (!service) throw new Error(`${appName} was written but the scan did not report it`);
    return service;
  } finally {
    toast.dismiss(progress);
  }
}

/** Lays down a template's whole stack: its compose file, the `.env` it reads
 * and the first deploy, exactly like a database but with no marker file. */
export async function createTemplate(
  server: Server,
  appName: string,
  opts: {
    displayName?: string;
    description?: string;
    compose: string;
    env: string;
    files?: Record<string, string>;
  },
): Promise<Service> {
  if (!inTauri) return addService(server.id, "compose", appName, opts);

  const progress = toast.show(`Creating ${appName}…`, "info", 0);
  const step = (message: string) => toast.update(progress, message, "info", 0);
  try {
    await api.createService(server.id, appName);
    step(`Writing configuration for ${appName}…`);
    // The env file goes down before the stack is applied: compose reads it while
    // starting, and a database that first boots without its password needs a reset.
    await api.writeEnv(server.id, appName, opts.env);
    await api.writeFiles(server.id, appName, {
      ...(opts.files ?? {}),
      name: opts.displayName?.trim() || appName,
    });
    step(`Pulling images and starting containers for ${appName}…`);
    await api.writeCompose(server.id, appName, opts.compose);
    step(`Waiting for ${appName} to report…`);
    await syncServices(server.id);

    const service = db.services.find((entry) => entry.id === serviceIdFor(server.id, appName));
    if (!service) throw new Error(`${appName} was written but the scan did not report it`);
    return service;
  } finally {
    toast.dismiss(progress);
  }
}

/** Runs the stack as it sits on the host; the run lands in the Deployments tab.
 *  The backend streams compose's lines as a job and records the run either way. */
export async function deploy(service: Service) {
  if (busy(service)) return;
  const key = jobKey(service.serverId, service.name);
  jobs[key] = { running: true, lines: [], failed: null, action: "deploy" };
  service.status = "deploying";
  if (!inTauri) {
    setTimeout(() => {
      jobs[key].running = false;
      service.status = "running";
    }, 1600);
    return;
  }
  try {
    await api.deployService(service.serverId, service.name);
  } catch (error) {
    jobs[key].running = false;
    service.status = "error";
    toast.error(String(error));
  }
}

/** Deploy history is ours, not the host's: sqlite keeps the last 20 per service. */
export let runs = $state<Record<string, DeploymentRun[]>>({});

export async function loadRuns(service: Service) {
  if (!inTauri) return;
  try {
    runs[`${service.serverId}/${service.name}`] = await api.deployments(
      service.serverId,
      service.name,
    );
  } catch (error) {
    console.error(error);
  }
}

export const runsOf = (service: Service) => runs[`${service.serverId}/${service.name}`] ?? [];

/** Restarts the containers as they are: no recreate, no rescan, no deploy run.
 *  What changes takes effect on the next deploy, which is what the Runtime card's
 *  Save does. */
export async function restart(service: Service) {
  await composeVerb(
    service,
    () => api.restartService(service.serverId, service.name),
    "running",
    "Containers restarted",
  );
}

export const stop = (service: Service) =>
  composeVerb(service, () => api.stopService(service.serverId, service.name), "stopped", "Containers stopped");

export const start = (service: Service) =>
  composeVerb(service, () => api.startService(service.serverId, service.name), "running", "Containers started");

/** One round trip, one badge: the status changes before the await, so every
 * button on the page goes dead on the click that started it. */
async function composeVerb(
  service: Service,
  call: () => Promise<string>,
  done: ServiceStatus,
  ok: string,
) {
  if (busy(service) || service.status === "deploying") return;
  service.status = "deploying";
  if (!inTauri) {
    await new Promise((resolve) => setTimeout(resolve, 600));
    service.status = done;
    return;
  }
  try {
    await call();
    service.status = done;
    toast.success(ok);
  } catch (error) {
    service.status = "error";
    toast.error(String(error));
  }
}

/** Compose services in the stack, or the service itself when it is a single container. */
export const targetsOf = (service: Service) =>
  service.kind === "compose" ? composeServices(service) : [service.name];


export const gatewayOf = (serverId: string | undefined): GatewayState =>
  (serverId && db.gateways[serverId]) || { installed: false, running: false };

/** Writes the hostname list to the host and recreates the stack, because Traefik
 * reads its labels from the containers. */
export async function saveDomains(service: Service, domains: Domain[]) {
  // Traefik reads its labels from the containers, so this restarts the stack and
  // takes a moment: the job makes the service show as working while it does.
  const key = jobKey(service.serverId, service.name);
  jobs[key] = { running: true, lines: [], failed: null, action: "other" };
  const progress = toast.show(`Writing routes for ${service.name}…`, "info", 0);
  try {
    if (inTauri) {
      await api.saveDomains(
        service.serverId,
        service.name,
        domains.map(({ host, target, port, cert, enabled, grpc }) => ({
          host,
          target,
          port,
          cert,
          enabled,
          grpc,
        })),
      );
      toast.update(progress, `Recreating ${service.name} with the new routes…`, "info", 0);
      await syncServices(service.serverId);
    } else {
      await new Promise((done) => setTimeout(done, 500));
      service.domains = domains;
    }
  } finally {
    toast.dismiss(progress);
    jobs[key] = { running: false, lines: [], failed: null };
  }
}

const levelOf = (msg: string): LogLevel =>
  /\b(error|err|fatal|panic|exception|timeout|refused)\b/i.test(msg)
    ? "error"
    : /\bwarn/i.test(msg)
      ? "warn"
      : /\bdebug|trace\b/i.test(msg)
        ? "debug"
        : "info";

/** `docker compose logs --no-color` lines: "api-1  | 2026-…Z message". */
/** `--no-color` only silences docker, not whatever the app prints itself. */
const ANSI = /\u001b\[[0-9;?]*[A-Za-z]/g;

export function parseLogs(raw: string): LogLine[] {
  return raw
    .replace(ANSI, "")
    .split("\n")
    .map((line) => line.trimEnd())
    .filter(Boolean)
    .map((line) => {
      const msg = line.replace(/^\S+\s+\|\s?/, "").trim();
      const stamp = /^\d{4}-\d\d-\d\dT(\d\d:\d\d:\d\d)/.exec(msg)?.[1];
      return { at: stamp ?? "", level: levelOf(msg), msg };
    });
}

/** Reads the stack's recent log lines and parks them on the service. */
/** Reading logs is a full ssh round trip; the tab must say so while it waits. */
let logBusy = $state<Record<string, boolean>>({});
const logKey = (service: Service) => `${service.serverId}/${service.name}`;
export const logsLoading = (service: Service) => logBusy[logKey(service)] ?? false;

function markLogs(service: Service, busy: boolean) {
  logBusy[logKey(service)] = busy;
}

export async function loadLogs(service: Service, target?: string) {
  markLogs(service, true);
  try {
    if (inTauri) {
      service.logs = parseLogs(await api.serviceLogs(service.serverId, service.name, target));
    } else {
      service.logs = logsFor(service.name);
    }
  } finally {
    markLogs(service, false);
  }
}

/** Live `docker compose logs -f`; lines arrive through `listenLogs`. */
/** Follow stream id per "server/service"; a stop must name the stream it ends. */
export const followToken: Record<string, number> = {};

export async function startFollow(service: Service, target?: string) {
  if (!inTauri) return;
  // Another container's lines are not this container's lines.
  service.logs = [];
  markLogs(service, true);
  const key = logKey(service);
  try {
    const token = await api.startLogs(service.serverId, service.name, target);
    followToken[key] = token;
  } catch (error) {
    toast.error(String(error));
  } finally {
    markLogs(service, false);
  }
}

export function stopFollow(service: Service) {
  if (!inTauri) return;
  const key = logKey(service);
  const token = followToken[key];
  delete followToken[key];
  if (token !== undefined) void api.stopLogs(service.serverId, service.name, token);
}

export async function listenLogs() {
  if (!inTauri) return;
  await onLog((event) => {
    const service = serviceNamed(event.server, event.service);
    if (!service || !event.line) return;
    // A stream from the previous container may still be flushing.
    if (event.token !== undefined && event.token !== followToken[logKey(service)]) return;
    service.logs.push(...parseLogs(event.line));
    if (service.logs.length > 2_000) service.logs.splice(0, service.logs.length - 2_000);
  });
}

/** Writes the service `.env` next to its compose file; compose reads `${VAR}`
 * from it, so the caller reapplies the stack to apply the values. */
export async function writeEnv(service: Service) {
  if (inTauri) {
    await api.writeEnv(service.serverId, service.name, envText(service.env));
  } else {
    await new Promise((done) => setTimeout(done, 400));
  }
}

/** Rewrites the compose file on the host and reconciles the stack. */
export async function saveCompose(service: Service, compose: string) {
  // Rewriting compose runs compose up, so a Deploy click now would race it.
  await working(service, async () => {
    if (inTauri) {
      await api.writeCompose(service.serverId, service.name, compose);
      await syncServices(service.serverId);
    } else {
      service.compose = compose;
      await new Promise((done) => setTimeout(done, 500));
    }
  });
}

/** Marks a service as busy for actions that are not job-streamed (compose save,
 *  env write). Re-entrant so nested calls keep it busy until the outer finishes. */
export let activity = $state<Record<string, number>>({});
export async function working<T>(service: Service, run: () => Promise<T>): Promise<T> {
  const key = jobKey(service.serverId, service.name);
  activity[key] = (activity[key] ?? 0) + 1;
  try {
    return await run();
  } finally {
    const left = (activity[key] ?? 1) - 1;
    if (left > 0) activity[key] = left;
    else delete activity[key];
  }
}

/** The Runtime card's settings live in the stack's own compose file, so saving is
 *  a write followed by the deploy that recreates whatever changed. */
export async function saveRuntime(service: Service, compose: string) {
  await saveCompose(service, compose);
  // saveCompose rescans, so the object the tab holds is replaced: deploy the one
  // the store has now, or the status badge would update a dropped object.
  const fresh = db.services.find((entry) => entry.id === service.id) ?? service;
  await deploy(fresh);
}

/** Rewrites the compose image and deploys the fresh stack: the other half of a
 *  pull, and the one place an image switch happens. */
export async function switchImage(service: Service, from: string, to: string) {
  const compose = replaceImage(service.compose, from, to);
  if (compose === service.compose) {
    throw new Error(`${service.name}'s compose file does not use ${from}`);
  }
  await saveCompose(service, compose);
  const fresh = db.services.find((entry) => entry.id === service.id) ?? service;
  await deploy(fresh);
}

/** Writes pgdog's config beside the stack's compose file, then restarts the
 *  stack: compose does not recreate a container when only a bind-mounted file
 *  changed, and pgdog reads pgdog.toml at startup. */
export async function savePgdogConfig(service: Service, toml: string) {
  if (inTauri) {
    await api.writeFiles(service.serverId, service.name, { "pgdog.toml": toml });
    await restart(service);
  } else {
    service.pgdogToml = toml;
    await new Promise((done) => setTimeout(done, 500));
  }
}

/** Saves per-container CPU, memory and disk limits into compose.yml. A database
 *  also keeps its marker's limits in step, so a later exposure edit does not
 *  rewrite the generated compose with the old values. */
export async function updateResources(service: Service, compose: string) {
  const row = readResources(compose)[service.name];
  if (service.database && row) {
    const next = {
      ...fromMarker(service.database),
      limits: { cpus: row.cpus || "1", memory: row.memory || "1g", disk: row.disk },
    };
    if (inTauri) {
      await api.writeFiles(service.serverId, service.name, {
        database: JSON.stringify(databaseMarker(next), null, 2),
      });
    } else {
      service.database = { ...databaseMarker(next), size: service.database.size };
    }
  }
  await saveRuntime(service, compose);
}

/** Installs the shared Traefik gateway once per server. */
export async function installGateway(serverId: string, email: string) {
  if (inTauri) {
    await api.installGateway(serverId, email);
    await syncServices(serverId);
  } else {
    await new Promise((done) => setTimeout(done, 900));
    db.gateways[serverId] = { installed: true, running: true };
  }
}

/** Runtime pieces the server probe found missing. */
export function missingOnServer(server: Server): string[] {
  const missing: string[] = [];
  if (server.docker === "—") missing.push("Docker Engine and Compose plugin");
  else if (server.compose === "—") missing.push("Docker Compose plugin");
  if (server.engine === "—") missing.push("noah-engine");
  return missing;
}

/** Asks the server what the hostname resolves to and compares it with the server
 * address; the A record is the one thing the app cannot write for the user. */
export async function verifyHost(service: Service, host: string) {
  const domain = service.domains.find((entry) => entry.host === host);
  if (!domain) return;
  domain.dns = "pending";
  if (!inTauri) {
    await new Promise((done) => setTimeout(done, 900));
    domain.dns = "ok";
    return;
  }
  try {
    const ip = await api.verifyDomain(service.serverId, host);
    domain.dns = ip && ip === serverById(service.serverId)?.host ? "ok" : "fail";
  } catch {
    domain.dns = "fail";
  }
}

/** One running operation on a service, line by line, so the UI can follow it. */
export type Job = {
  running: boolean;
  lines: string[];
  failed: string | null;
  /** Which view owns this job's progress; absent event actions mean delete. */
  action?: JobEvent["action"] | "other";
};

export let jobs = $state<Record<string, Job>>({});

function jobKey(serverId: string, service: string) {
  return `${serverId}/${service}`;
}

/** Plain http when the domain has no certificate, else https. */
export function domainUrl(domain: Domain): string {
  return `${domain.cert ? "https" : "http"}://${domain.host}`;
}

/** Opens in the user's browser: a `window.open` inside the webview has nowhere to go. */
export function openDomain(domain: Domain) {
  const url = domainUrl(domain);
  if (inTauri) void openUrl(url);
  else window.open(url, "_blank");
}

export function jobFor(service: Service): Job | undefined {
  return jobs[jobKey(service.serverId, service.name)];
}

/** True while an operation owns this service; its actions stay disabled. */
export function busy(service: Service): boolean {
  return (
    !!jobFor(service)?.running || (activity[jobKey(service.serverId, service.name)] ?? 0) > 0
  );
}

/**
 * Jobs run off-thread in the backend, so they keep going while the user looks at
 * another service. Results arrive here and land as a toast either way.
 */
export async function listenJobs() {
  if (!inTauri) return;
  await onJob((event) => {
    const key = jobKey(event.server, event.service);
    const action = event.action ?? "delete";
    const job = (jobs[key] ??= { running: true, lines: [], failed: null, action });
    job.action = action;
    if (event.line !== undefined) job.lines.push(event.line);
    if (!event.done) return;
    job.running = false;
    job.failed = event.ok ? null : (event.error ?? "failed");
    const isDeploy = event.action === "deploy";
    if (event.run) runs[key] = [event.run, ...(runs[key] ?? [])];
    if (event.ok) {
      toast.success(
        isDeploy
          ? `Deployed ${event.service} in ${event.run?.seconds ?? 0}s`
          : event.action === "remove"
            ? `Removed ${event.target ?? "containers"} from ${event.service}`
            : `${event.service} deleted`,
      );
      void syncServices(event.server);
    } else {
      if (isDeploy) {
        const target = db.services.find(
          (row) => row.serverId === event.server && row.name === event.service,
        );
        if (target) target.status = "error";
      }
      toast.error(`${event.service}: ${job.failed}`);
    }
  });
}

export async function deleteService(
  service: Service,
  opts: { volumes?: boolean; images?: boolean; force?: boolean } = {},
) {
  const key = jobKey(service.serverId, service.name);
  jobs[key] = { running: true, lines: [], failed: null, action: "delete" };

  if (inTauri) {
    try {
      await api.removeService(
        service.serverId,
        service.name,
        !!opts.volumes,
        !!opts.images,
      );
    } catch (failure) {
      jobs[key] = { running: false, lines: [], failed: String(failure) };
      toast.error(String(failure));
    }
    return;
  }

  for (const step of [
    `Container ${service.name}-1 Stopping`,
    `Container ${service.name}-1 Stopped`,
    `Container ${service.name}-1 Removing`,
    `Container ${service.name}-1 Removed`,
    `Removed /opt/noah/${service.name}`,
  ]) {
    await new Promise((done) => setTimeout(done, 350));
    jobs[key].lines.push(step);
  }
  jobs[key].running = false;
  db.services = db.services.filter((entry) => entry.id !== service.id);
}

/** Rewrites the parts of a database the Advanced tab owns: its marker and the
 *  compose file built from it, then re-applies the stack. Engine, version and
 *  pool ride along untouched, and the password stays in the `.env`. */
export async function updateDatabase(service: Service, next: DatabaseConfig) {
  if (!inTauri) return;
  // Keep fields owned by extensions intact.
  const { size: _size, ...existing } = service.database ?? {};
  await api.writeFiles(service.serverId, service.name, {
    database: JSON.stringify({ ...existing, ...databaseMarker(next) }, null, 2),
  });
  await api.writeCompose(service.serverId, service.name, databaseCompose(service.name, next));
  // A port opened for an address that is no longer listed stays open: nothing
  // here closes one, so the hint says so.
  if (next.exposure === "published" && next.allow.length > 0) {
    try {
      const status = await api.allowPort(service.serverId, next.port, next.allow);
      if (status !== "active") {
        toast.error(`Port ${next.port} is not filtered: the host firewall is ${status}.`);
      }
    } catch (error) {
      toast.error(`Could not open port ${next.port} to those addresses: ${error}`);
    }
  }
  await syncServices(service.serverId);
}

/** Every image on the server. The mock has none: images only exist on a host. */
export async function serverImages(server: Server): Promise<Image[]> {
  if (!inTauri) return [];
  return api.listImages(server.id);
}

/** Pulls one image; the containers keep the image they started with until the
 *  stack is deployed again. */
export async function pullImage(server: Server, reference: string) {
  if (!inTauri) return "";
  return api.pullImage(server.id, reference);
}

/** Deletes images by id. The host refuses one a container still runs from. */
export async function removeImages(server: Server, ids: string[]) {
  if (!inTauri) return;
  await api.removeImages(server.id, ids);
}

/** Stops and removes every container of one compose service, without touching
 * the compose file: the next `up` (or Deploy) brings the containers back. */
export async function removeContainers(
  service: Service,
  target: string,
  opts: { images?: boolean; volumes?: boolean } = {},
) {
  const key = jobKey(service.serverId, service.name);
  jobs[key] = { running: true, lines: [], failed: null, action: "remove" };

  if (inTauri) {
    try {
      await api.removeContainers(
        service.serverId,
        service.name,
        target,
        !!opts.images,
        !!opts.volumes,
      );
    } catch (failure) {
      jobs[key] = { running: false, lines: [], failed: String(failure) };
      toast.error(String(failure));
    }
    return;
  }

  const gone = service.containers.filter((container) => container.service === target);
  for (const container of gone) {
    for (const step of [
      `Container ${container.name} Stopping`,
      `Container ${container.name} Stopped`,
      `Container ${container.name} Removing`,
      `Container ${container.name} Removed`,
    ]) {
      await new Promise((done) => setTimeout(done, 250));
      jobs[key].lines.push(step);
    }
  }
  if (opts.images) {
    for (const image of new Set(gone.map((container) => container.image))) {
      jobs[key].lines.push(`Untagged: ${image}`);
    }
  }
  service.containers = service.containers.filter((container) => container.service !== target);
  if (!service.containers.some((container) => container.state === "running")) {
    service.status = "stopped";
  }
  jobs[key].running = false;
}

/** Compose's own validation, run on the server before the file is saved. */
export async function checkCompose(service: Service, compose: string): Promise<string[]> {
  if (inTauri) return api.checkCompose(service.serverId, service.name, compose);
  await new Promise((done) => setTimeout(done, 300));
  if (!compose.includes("services:")) throw new Error("compose.yml needs a services: block");
  return composeKeys(compose);
}
