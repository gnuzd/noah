/** Templates the add-service menu can lay down as a complete stack: a compose
 *  file plus the `.env` it reads. Nothing runs on the server by itself. */

export type TemplateId = "lazypock";

export type TemplateOptions = {
  /** host port the REST API is published on */
  httpPort: number;
  /** host port the Studio's gRPC listener is published on */
  grpcPort: number;
  /** written to `.env`, never into the compose file */
  password: string;
};

export type Template = {
  id: TemplateId;
  label: string;
  hint: string;
  docs: string;
  defaultName: string;
  appName: string;
  compose: (appName: string, options: TemplateOptions) => string;
  env: (options: TemplateOptions) => string;
  /** config files the stack mounts, keyed by file name */
  files?: (options: TemplateOptions) => Record<string, string>;
};

export const TEMPLATES: Template[] = [
  {
    id: "lazypock",
    label: "lazypock",
    hint: "backend · Postgres, REST, files, auth",
    docs: "lazypock.gnuzd.dev/getting-started",
    defaultName: "Lazypock",
    appName: "lazypock",
    // The repo's compose.yml plus pgdog in front of Postgres, a restart policy,
    // and volumes named after the app so two lazypocks can share a host.
    compose: (appName, options) =>
      [
        "# Written by Noah from the lazypock template.",
        "services:",
        "  db:",
        "    image: postgres:16",
        "    restart: unless-stopped",
        "    environment:",
        '      POSTGRES_PASSWORD: "${POSTGRES_PASSWORD}"',
        "      POSTGRES_DB: lazypock",
        "    volumes:",
        `      - ${appName}-db:/var/lib/postgresql/data`,
        "    deploy:",
        "      resources:",
        "        limits:",
        '          cpus: "1"',
        "          memory: 1g",
        "    healthcheck:",
        '      test: ["CMD-SHELL", "pg_isready -U postgres -d lazypock"]',
        "      interval: 5s",
        "      timeout: 5s",
        "      retries: 10",
        "  db-pool:",
        "    image: ghcr.io/pgdogdev/pgdog:v0.1.69",
        "    restart: unless-stopped",
        "    depends_on:",
        "      db:",
        "        condition: service_healthy",
        "    volumes:",
        "      - ./pgdog.toml:/pgdog/pgdog.toml:ro",
        "      - ./users.toml:/pgdog/users.toml:ro",
        "  lazypock:",
        "    image: ghcr.io/gnuzd/lazypock:latest",
        "    restart: unless-stopped",
        "    depends_on:",
        "      db-pool:",
        "        condition: service_started",
        "    environment:",
        '      LAZYPOCK_DATABASE_URL: "postgresql://postgres:${POSTGRES_PASSWORD}@db-pool:6432/lazypock"',
        "    ports:",
        `      - "${options.httpPort}:8000"`,
        `      - "${options.grpcPort}:7700"`,
        "    volumes:",
        `      - ${appName}-data:/data`,
        "volumes:",
        `  ${appName}-db:`,
        `  ${appName}-data:`,
        "",
      ].join("\n"),
    env: (options) => `POSTGRES_PASSWORD=${options.password}\n`,
    // pgdog reads users from a file and wants the password in clear there.
    files: (options) => ({
      "pgdog.toml": `[general]
host = "0.0.0.0"
port = 6432
# Realtime uses LISTEN/NOTIFY. PgDog's pub/sub listener is off at 0 (the default),
# and transaction pooling needs it to carry notifications.
pooler_mode = "transaction"
pub_sub_channel_size = 100
default_pool_size = 20

[[databases]]
name = "lazypock"
host = "db"
port = 5432
`,
      "users.toml": `[[users]]
name = "postgres"
password = "${options.password}"
database = "lazypock"
`,
    }),
  },
];
