/** Databases the add-service menu can put on a host. The modal generates a
 * compose file from this catalogue; nothing else in the app needs to know an
 * engine's image or port. */
export type EngineId = "postgres" | "mysql" | "mariadb" | "mongodb" | "redis";

export type Engine = {
  id: EngineId;
  label: string;
  hint: string;
  /** port the engine listens on inside its container */
  port: number;
  /** where the engine keeps its data in the container */
  data: string;
  versions: { version: string; image: string }[];
  /** pgdog speaks the postgres wire protocol, so only this engine can take a pool */
  pool: boolean;
};

export const ENGINES: Engine[] = [
  {
    id: "postgres",
    label: "PostgreSQL",
    hint: "SQL · pool",
    port: 5432,
    data: "/var/lib/postgresql/data",
    pool: true,
    versions: [
      { version: "17", image: "postgres:17-alpine" },
      { version: "16", image: "postgres:16-alpine" },
      { version: "15", image: "postgres:15-alpine" },
    ],
  },
  {
    id: "mysql",
    label: "MySQL",
    hint: "SQL",
    port: 3306,
    data: "/var/lib/mysql",
    pool: false,
    versions: [
      { version: "8.4", image: "mysql:8.4" },
      { version: "8.0", image: "mysql:8.0" },
    ],
  },
  {
    id: "mariadb",
    label: "MariaDB",
    hint: "SQL",
    port: 3306,
    data: "/var/lib/mysql",
    pool: false,
    versions: [
      { version: "11", image: "mariadb:11" },
      { version: "10.11", image: "mariadb:10.11" },
    ],
  },
  {
    id: "mongodb",
    label: "MongoDB",
    hint: "documents · mongodump",
    port: 27017,
    data: "/data/db",
    pool: false,
    versions: [
      { version: "8", image: "mongo:8" },
      { version: "7", image: "mongo:7" },
    ],
  },
  {
    id: "redis",
    label: "Redis",
    hint: "cache · RDB snapshot",
    port: 6379,
    data: "/data",
    pool: false,
    versions: [
      { version: "8", image: "redis:8-alpine" },
      { version: "7", image: "redis:7-alpine" },
    ],
  },
];

export const engineById = (id: EngineId) => ENGINES.find((engine) => engine.id === id) ?? ENGINES[0];

export const imageFor = (id: EngineId, version: string) => {
  const engine = engineById(id);
  return engine.versions.find((entry) => entry.version === version)?.image ?? engine.versions[0].image;
};

/** The one network every stack joins, so a stack can dial another by name. The
 * first stack to come up creates it; the gateway declares the same name. */
export const NETWORK = "noah";

/** internal: on the noah network only. tunnel: bound to loopback, reach it the
 * way into the server. published: on every interface, filtered by `allow`. */
export type Exposure = "internal" | "tunnel" | "published";

export type DatabaseConfig = {
  engine: EngineId;
  version: string;
  /** database the engine creates on first start */
  name: string;
  user: string;
  password: string;
  port: number;
  exposure: Exposure;
  /** source addresses the published port accepts. Empty means anything. */
  allow: string[];
  limits: { cpus: string; memory: string; disk: string };
  pool: { enabled: boolean; size: number; mode: "transaction" | "session" };
};

export const MEMORY_LIMITS = ["256m", "512m", "1g", "2g", "4g", "8g"];
export const CPU_LIMITS = ["0.25", "0.5", "1", "2", "4"];
/** Docker's storage_opt.size, for the container writable layer. */
export const DISK_LIMITS = ["1G", "2G", "5G", "10G", "20G", "50G"];
export const POOL_SIZES = [10, 20, 50, 100];
export const POOL_PORT = 6432;

/** How far outside its own stack a database is reachable. */
export const EXPOSURE: { value: Exposure; label: string }[] = [
  { value: "internal", label: "internal · other stacks, nothing on the host" },
  { value: "tunnel", label: "tunnel · loopback only, reach it over SSH" },
  { value: "published", label: "published · the port is open on the host" },
];

/** Addresses typed into one field, one per line or comma separated. Whether an
 * entry is usable is the host's call — this only tidies the text. */
export function parseAllow(text: string): string[] {
  return [...new Set(text.split(/[\s,]+/).filter(Boolean))];
}

/** The pool is a service of its own, named beside the database it fronts. */
export const poolName = (name: string) => `${name}-pool`;

/** The host and port another stack dials: the pool when there is one, because a
 * second way in would bypass the connection cap the pool exists for. */
export function connectTo(
  name: string,
  marker: Pick<DatabaseMarker, "engineId" | "port" | "pool">,
): { host: string; port: number } {
  return marker.pool
    ? { host: poolName(name), port: POOL_PORT }
    : { host: name, port: marker.port };
}

/** Where the engine keeps the password, so a form can read it out of the `.env`
 * the host reports. */
export function passwordKey(engine: EngineId): string {
  switch (engine) {
    case "redis":
      return "REDIS_PASSWORD";
    case "mongodb":
      return "MONGO_INITDB_ROOT_PASSWORD";
    case "mysql":
    case "mariadb":
      return "MYSQL_PASSWORD";
    default:
      return "POSTGRES_PASSWORD";
  }
}

/** A client URL for the host `connectTo` names. The database name and user are
 * quoted: a password with an `@` in it would otherwise move the host. */
export function connectionString(
  name: string,
  marker: Pick<DatabaseMarker, "engineId" | "name" | "user" | "port" | "pool">,
  password: string,
  /** Overrides where the client dials: a tunnel is reached on loopback, a
   * published port on the server's own address. */
  host?: string,
): string {
  const target = connectTo(name, marker);
  const at = host ?? target.host;
  const port = target.port;
  const auth = `${encodeURIComponent(marker.user)}:${encodeURIComponent(password)}`;
  switch (marker.engineId) {
    case "redis":
      return `redis://:${encodeURIComponent(password)}@${at}:${port}/0`;
    case "mongodb":
      return `mongodb://${auth}@${at}:${port}/${marker.name}?authSource=admin`;
    case "mysql":
    case "mariadb":
      return `mysql://${auth}@${at}:${port}/${marker.name}`;
    default:
      return `postgres://${auth}@${at}:${port}/${marker.name}`;
  }
}

/** What the `database` marker file holds: what the modal decided, and what a
 * later scan reads back. */
export type DatabaseMarker = {
  engineId: EngineId;
  engine: string;
  version: string;
  name: string;
  user: string;
  port: number;
  exposure: Exposure;
  /** kept so a later edit can re-apply the firewall without guessing */
  allow: string[];
  limits: { cpus: string; memory: string; disk: string };
  pool: { size: number; mode: "transaction" | "session" } | null;
};

/** No 0/O/1/l/I: these passwords get read off a screen and typed by hand. */
export function generatePassword(length = 24) {
  const alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
  const bytes = crypto.getRandomValues(new Uint8Array(length));
  return [...bytes].map((byte) => alphabet[byte % alphabet.length]).join("");
}

/** The engine's own first-start variables, read from `.env` next to the compose
 * file so the password never sits in a world-readable file. */
function envKeys(config: DatabaseConfig): string[] {
  switch (config.engine) {
    case "mysql":
    case "mariadb":
      return ["MYSQL_DATABASE", "MYSQL_USER", "MYSQL_PASSWORD", "MYSQL_ROOT_PASSWORD"];
    case "mongodb":
      return ["MONGO_INITDB_DATABASE", "MONGO_INITDB_ROOT_USERNAME", "MONGO_INITDB_ROOT_PASSWORD"];
    case "redis":
      return ["REDIS_PASSWORD"];
    default:
      return ["POSTGRES_DB", "POSTGRES_USER", "POSTGRES_PASSWORD"];
  }
}

export function databaseEnv(config: DatabaseConfig): string {
  const { password } = config;
  switch (config.engine) {
    case "mysql":
    case "mariadb":
      return [
        `MYSQL_DATABASE=${config.name}`,
        `MYSQL_USER=${config.user}`,
        `MYSQL_PASSWORD=${password}`,
        // The root password is the same one: two secrets in one place is one more
        // place to lose one, and root is only reachable from inside the container.
        `MYSQL_ROOT_PASSWORD=${password}`,
        "",
      ].join("\n");
    case "mongodb":
      return [
        `MONGO_INITDB_DATABASE=${config.name}`,
        `MONGO_INITDB_ROOT_USERNAME=${config.user}`,
        `MONGO_INITDB_ROOT_PASSWORD=${password}`,
        "",
      ].join("\n");
    case "redis":
      return `REDIS_PASSWORD=${password}\n`;
    default:
      return [
        `POSTGRES_DB=${config.name}`,
        `POSTGRES_USER=${config.user}`,
        `POSTGRES_PASSWORD=${password}`,
        "",
      ].join("\n");
  }
}

/** The engine's own word that it takes connections, with `$$` so compose hands
 * the `$` to the container's shell and the value comes from the container's env.
 * Cheap insurance: without it the pool spends its first seconds logging
 * `connection refused`, which reads like a broken database. */
const HEALTHCHECK: Record<EngineId, string> = {
  postgres: `pg_isready -U '$$POSTGRES_USER'`,
  mysql: `mysqladmin ping -h 127.0.0.1 -u root -p'$$MYSQL_ROOT_PASSWORD'`,
  mariadb: `mysqladmin ping -h 127.0.0.1 -u root -p'$$MYSQL_ROOT_PASSWORD'`,
  mongodb: `mongosh --quiet --eval 'db.adminCommand({ping: 1})' -u '$$MONGO_INITDB_ROOT_USERNAME' -p '$$MONGO_INITDB_ROOT_PASSWORD' --authenticationDatabase admin`,
  redis: `redis-cli --no-auth-warning -a '$$REDIS_PASSWORD' ping | grep -q PONG`,
};

export function databaseCompose(name: string, config: DatabaseConfig): string {
  const engine = engineById(config.engine);
  // The service is named after the app, not the engine: every stack joins the one
  // `noah` network, where a service's name is the hostname another stack dials, and
  // two databases both called `postgres` would answer for each other.
  const pool = `${name}-pool`;
  const pooled = engine.pool && config.pool.enabled;

  const database = [
    `  ${name}:`,
    `    image: ${imageFor(config.engine, config.version)}`,
    "    restart: unless-stopped",
    "    environment:",
    ...envKeys(config).map((key) => `      ${key}: "\${${key}}"`),
    "    volumes:",
    `      - ${name}-data:${engine.data}`,
    "    deploy:",
    "      resources:",
    "        limits:",
    `          cpus: "${config.limits.cpus}"`,
    `          memory: ${config.limits.memory}`,
    // shortcut: storage_opt caps the container writable layer, not a named volume;
    // per-volume quotas need host filesystem support (e.g. XFS pquota).
    ...(config.limits.disk ? ["    storage_opt:", `      size: ${config.limits.disk}`] : []),
    "    networks:",
    `      - ${NETWORK}`,
    "    healthcheck:",
    `      test: ["CMD-SHELL", "${HEALTHCHECK[config.engine]}"]`,
    "      interval: 5s",
    "      timeout: 3s",
    "      retries: 24",
    "      start_period: 10s",
  ];

  if (config.engine === "redis") {
    // Redis ignores the container's memory limit, so it gets the same cap as its
    // own eviction ceiling. noeviction: a cache that silently drops keys hides bugs.
    database.push(
      `    command: ["redis-server", "--requirepass", "\${REDIS_PASSWORD}", "--maxmemory", "${config.limits.memory}", "--maxmemory-policy", "noeviction"]`,
    );
  }

  // pgdog sits in front of postgres and reuses connections between clients.
  const pooler = pooled
    ? [
        `  ${pool}:`,
        // pinned: a pool that silently changes behaviour under a fresh pull is worse
        // than a stale one. Bump this tag on purpose.
        "    image: ghcr.io/pgdogdev/pgdog:v0.1.69",
        "    restart: unless-stopped",
        "    depends_on:",
        `      ${name}:`,
        "        condition: service_healthy",
        "    volumes:",
        "      - ./pgdog.toml:/pgdog/pgdog.toml:ro",
        "      - ./users.toml:/pgdog/users.toml:ro",
        "    networks:",
        `      - ${NETWORK}`,
      ]
    : [];

  // Only one port ever faces the host: with a pool that is the pool's, because a
  // second way in would bypass the connection cap the pool exists for.
  const port = pooled ? POOL_PORT : config.port;
  if (config.exposure === "published") {
    (pooled ? pooler : database).push("    ports:", `      - "${port}:${port}"`);
  } else if (config.exposure === "tunnel") {
    // Loopback only, so `ssh -L` is the only way in and nothing else on the
    // internet can knock. The host still needs no firewall rule for this.
    (pooled ? pooler : database).push("    ports:", `      - "127.0.0.1:${port}:${port}"`);
  }

  return [
    "# Written by Noah when this database was created.",
    "services:",
    ...database,
    ...pooler,
    "volumes:",
    `  ${name}-data:`,
    // Not external: the first stack to come up creates it, the rest join by name.
    "networks:",
    `  ${NETWORK}:`,
    `    name: ${NETWORK}`,
    "",
  ].join("\n");
}

export function pgdogToml(name: string, config: DatabaseConfig): string {
  return [
    "# Written by Noah. Clients connect here instead of the database itself.",
    "[general]",
    'host = "0.0.0.0"',
    `port = ${POOL_PORT}`,
    `pooler_mode = "${config.pool.mode}"`,
    `default_pool_size = ${config.pool.size}`,
    // PgDog disables its pub/sub listener at 0, which drops LISTEN/NOTIFY.
    "pub_sub_channel_size = 100",
    "",
    "[[databases]]",
    `name = "${config.name}"`,
    `host = "${name}"`,
    `port = ${config.port}`,
    "",
  ].join("\n");
}

export function pgdogUsers(config: DatabaseConfig): string {
  // pgdog reads users only from disk, so the password has to be in this file:
  // no `${VAR}` interpolation, unlike .env. Keeping /opt/noah/<name>/ readable
  // only by the deploy account is what keeps it private.
  return [
    "# Written by Noah. The password is the database user's, and pgdog only reads",
    "# users from a file — so this file is as secret as .env and must stay unshared.",
    "[[users]]",
    `name = "${config.user}"`,
    `password = "${config.password}"`,
    `database = "${config.name}"`,
    "",
  ].join("\n");
}

/** What the host remembers about a database. It sits next to the compose file
 * (no secret in it — the password is in `.env`), so a rescan still knows this is
 * a database and not just another stack of containers. */
/** The marker as a config again. The password lives in the `.env`, never here. */
export function fromMarker(marker: DatabaseMarker, password = ""): DatabaseConfig {
  return {
    engine: marker.engineId,
    version: marker.version,
    name: marker.name,
    user: marker.user,
    password,
    port: marker.port,
    exposure: marker.exposure,
    allow: [...marker.allow],
    limits: { cpus: marker.limits.cpus, memory: marker.limits.memory, disk: marker.limits.disk ?? "" },
    pool: marker.pool ? { enabled: true, ...marker.pool } : { enabled: false, size: 20, mode: "transaction" },
  };
}

export function databaseMarker(config: DatabaseConfig): DatabaseMarker {
  return {
    engineId: config.engine,
    engine: engineById(config.engine).label,
    version: config.version,
    name: config.name,
    user: config.user,
    port: config.port,
    exposure: config.exposure,
    allow: [...config.allow],
    limits: { cpus: config.limits.cpus, memory: config.limits.memory, disk: config.limits.disk ?? "" },
    pool: engineById(config.engine).pool && config.pool.enabled ? config.pool : null,
  };
}
